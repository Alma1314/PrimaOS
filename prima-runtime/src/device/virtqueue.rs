//! DG-7-3：virtio 分裂队列的受限提交（单描述符与 NEXT 链）与完成校验。
//!
//! 支持指定队列索引与最多 [`MAX_TRACKED_DESCRIPTORS`] 个描述符的队列。驱动侧负责：
//!
//! - 描述符槽在其 used 完成被消费前不得复用（队列满返回 [`crate::Error::Again`]）；
//! - 链由头描述符的 `next` 逐级连接，环回按 `% size`；完成只认头下标并释放整条链，
//!   中间槽或非法链返回 [`crate::Error::InvalidResponse`]；
//! - 描述符可设备只读或可写；used `len` 只对可写段计数，不得超过可写容量；
//! - 发布 avail idx 前 release fence，读取 completed 后 acquire fence。

use crate::{Error, Result, SyscallTransport, transport::Runtime};
use core::sync::atomic::{Ordering, fence};

const COMMON_QUEUE_SELECT: u64 = 0x16;
const COMMON_QUEUE_SIZE: u64 = 0x18;
const COMMON_QUEUE_ENABLE: u64 = 0x1c;
const COMMON_QUEUE_DESC: u64 = 0x20;
const COMMON_QUEUE_AVAIL: u64 = 0x28;
const COMMON_QUEUE_USED: u64 = 0x30;
const COMMON_QUEUE_NOTIFY_OFF: u64 = 0x1e;
const DESC_NEXT: u16 = 1;
const DESC_WRITE: u16 = 2;

/// 本实现跟踪的最大描述符数；覆盖 DRV-0 的 virtio-net 队列深度 256（blk 为 128）。
pub const MAX_TRACKED_DESCRIPTORS: usize = 256;

/// 一次完成：`id` 是描述符槽位，`len` 是设备写回的长度。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Completion {
    pub id: u16,
    pub len: u32,
}

fn write_u64<T: SyscallTransport>(runtime: &Runtime<T>, address: u64, value: u64) -> Result<()> {
    runtime.write_user_u32(address, value as u32)?;
    runtime.write_user_u32(address + 4, (value >> 32) as u32)
}

/// 一个已编程的 virtio 队列 0。
pub struct VirtQueue {
    notify_va: u64,
    notify_offset: u64,
    queue_index: u16,
    size: u16,
    common_va: u64,
    desc_va: u64,
    desc_phys: u64,
    avail_va: u64,
    avail_phys: u64,
    used_va: u64,
    used_phys: u64,
    avail_idx: u16,
    used_seen: u16,
    /// 下一次链分配的描述符游标（按 `% size` 前进）。
    next_desc: u16,
    generation: u32,
    in_use: [bool; MAX_TRACKED_DESCRIPTORS],
    /// 头描述符 → 链长度；中间描述符为 0。完成只认非零项。
    chain_len: [u8; MAX_TRACKED_DESCRIPTORS],
}

impl VirtQueue {
    /// 选择队列 0、读取 `queue_size`、写入三个环的 guest physical 地址并启用。
    ///
    /// `desc/avail/used` 的 VA 与 physical 由调用者通过 DMA 登记获得；三页须已映射且
    /// 清零。`notify_va` 对应队列 0 的通知偏移（0）。
    #[allow(clippy::too_many_arguments)]
    pub fn new<T: SyscallTransport>(
        runtime: &Runtime<T>,
        common_va: u64,
        notify_va: u64,
        desc_va: u64,
        desc_phys: u64,
        avail_va: u64,
        avail_phys: u64,
        used_va: u64,
        used_phys: u64,
    ) -> Result<Self> {
        Self::new_indexed(
            runtime, common_va, notify_va, 1, 0, desc_va, desc_phys, avail_va, avail_phys, used_va,
            used_phys,
        )
    }

    /// 选择指定队列索引（如 virtio-net 的队列 0/1）并启用。
    ///
    /// `notify_multiplier` 来自现代 virtio-pci 的 notify capability；通知地址为
    /// `notify_va + queue_notify_off * notify_multiplier`。队列 0 的旧调用
    /// [`Self::new`] 保持偏移 0 不变。
    #[allow(clippy::too_many_arguments)]
    pub fn new_indexed<T: SyscallTransport>(
        runtime: &Runtime<T>,
        common_va: u64,
        notify_va: u64,
        notify_multiplier: u32,
        queue_index: u16,
        desc_va: u64,
        desc_phys: u64,
        avail_va: u64,
        avail_phys: u64,
        used_va: u64,
        used_phys: u64,
    ) -> Result<Self> {
        runtime.write_user_u16(common_va + COMMON_QUEUE_SELECT, queue_index)?;
        let size = runtime.read_user_u16(common_va + COMMON_QUEUE_SIZE)?;
        if size == 0 || usize::from(size) > MAX_TRACKED_DESCRIPTORS {
            return Err(Error::InvalidInput);
        }
        write_u64(runtime, common_va + COMMON_QUEUE_DESC, desc_phys)?;
        write_u64(runtime, common_va + COMMON_QUEUE_AVAIL, avail_phys)?;
        write_u64(runtime, common_va + COMMON_QUEUE_USED, used_phys)?;
        runtime.write_user_u16(common_va + COMMON_QUEUE_ENABLE, 1)?;
        let notify_off = runtime.read_user_u16(common_va + COMMON_QUEUE_NOTIFY_OFF)?;
        Ok(Self {
            notify_va,
            notify_offset: u64::from(notify_off) * u64::from(notify_multiplier),
            queue_index,
            size,
            common_va,
            desc_va,
            desc_phys,
            avail_va,
            avail_phys,
            used_va,
            used_phys,
            avail_idx: 0,
            used_seen: 0,
            next_desc: 0,
            generation: 1,
            in_use: [false; MAX_TRACKED_DESCRIPTORS],
            chain_len: [0; MAX_TRACKED_DESCRIPTORS],
        })
    }

    pub fn size(&self) -> u16 {
        self.size
    }

    /// 当前队列代次；每次 [`Self::reset`] 递增，供驱动日志/审计区分轮次。
    pub fn generation(&self) -> u32 {
        self.generation
    }

    /// 设备复位后的队列复位：丢弃全部在途描述符，清零 avail/used idx 并递增代次。
    ///
    /// 调用前设备必须已停止（`device_status = 0`）；复位后须 [`Self::reprogram`]。
    pub fn reset<T: SyscallTransport>(&mut self, runtime: &Runtime<T>) -> Result<()> {
        self.in_use = [false; MAX_TRACKED_DESCRIPTORS];
        self.chain_len = [0; MAX_TRACKED_DESCRIPTORS];
        self.avail_idx = 0;
        self.used_seen = 0;
        self.next_desc = 0;
        self.generation = self.generation.wrapping_add(1).max(1);
        runtime.write_user_u16(self.avail_va + 2, 0)?;
        runtime.write_user_u16(self.used_va + 2, 0)?;
        Ok(())
    }

    /// 重新写队列地址并启用（设备复位后调用）；队列大小变化即拒绝。
    pub fn reprogram<T: SyscallTransport>(&mut self, runtime: &Runtime<T>) -> Result<()> {
        runtime.write_user_u16(self.common_va + COMMON_QUEUE_SELECT, self.queue_index)?;
        let size = runtime.read_user_u16(self.common_va + COMMON_QUEUE_SIZE)?;
        if size != self.size {
            return Err(Error::InvalidResponse);
        }
        write_u64(runtime, self.common_va + COMMON_QUEUE_DESC, self.desc_phys)?;
        write_u64(
            runtime,
            self.common_va + COMMON_QUEUE_AVAIL,
            self.avail_phys,
        )?;
        write_u64(runtime, self.common_va + COMMON_QUEUE_USED, self.used_phys)?;
        runtime.write_user_u16(self.common_va + COMMON_QUEUE_ENABLE, 1)
    }

    /// 下一次 `submit`/`submit_chain` 将使用的描述符槽位。
    pub fn next_slot(&self) -> u16 {
        self.next_desc
    }

    /// 从当前游标起最长的连续空闲描述符数（单次可提交的最大链长）。
    pub fn available(&self) -> u16 {
        let mut count = 0u16;
        while count < self.size {
            let slot = (self.next_desc + count) % self.size;
            if self.in_use[usize::from(slot)] {
                break;
            }
            count += 1;
        }
        count
    }

    /// 通知设备处理本队列。
    pub fn notify<T: SyscallTransport>(&self, runtime: &Runtime<T>) -> Result<()> {
        runtime.write_user_u16(self.notify_va + self.notify_offset, 0)
    }

    /// 提交一个设备可写（`WRITE`）的单描述符请求；队列满返回 [`Error::Again`]。
    ///
    /// 返回分配到的描述符槽位；调用者应在该槽的缓冲被完成消费前不要复用。
    pub fn submit<T: SyscallTransport>(
        &mut self,
        runtime: &Runtime<T>,
        device_addr: u64,
        len: u32,
    ) -> Result<u16> {
        self.submit_chain(runtime, &[(device_addr, len)])
    }

    /// 提交一条由 `WRITE`（设备可写）描述符组成的链（`next` 按 `% size` 环回）。
    ///
    /// 整条链要么整体分配、要么返回 [`Error::Again`]（不部分写入）。返回头描述符；
    /// used 完成只认头下标，并释放整条链。
    pub fn submit_chain<T: SyscallTransport>(
        &mut self,
        runtime: &Runtime<T>,
        segments: &[(u64, u32)],
    ) -> Result<u16> {
        self.submit_segments(
            runtime,
            segments.iter().map(|&(address, len)| (address, len, true)),
        )
    }

    /// 提交混合方向的链：`(address, len, writable)`，设备只写 `writable` 段。
    ///
    /// used `len` 只计设备可写段的写入总量（virtio 语义），见 [`Self::submit_chain`]。
    pub fn submit_chain_mixed<T: SyscallTransport>(
        &mut self,
        runtime: &Runtime<T>,
        segments: &[(u64, u32, bool)],
    ) -> Result<u16> {
        self.submit_segments(runtime, segments.iter().copied())
    }

    fn submit_segments<T: SyscallTransport>(
        &mut self,
        runtime: &Runtime<T>,
        segments: impl Iterator<Item = (u64, u32, bool)> + Clone,
    ) -> Result<u16> {
        let count = segments.clone().count();
        if count == 0
            || count > usize::from(self.size)
            || segments.clone().any(|(_, len, _)| len == 0)
        {
            return Err(Error::InvalidInput);
        }
        let head = self.next_desc;
        for offset in 0..count {
            let slot = (head + offset as u16) % self.size;
            if self.in_use[usize::from(slot)] {
                return Err(Error::Again);
            }
        }
        // 先写描述符，再标记占用；分配成功后发布 avail 项。
        for (index, (address, len, writable)) in segments.clone().enumerate() {
            let slot = (head + index as u16) % self.size;
            let mut descriptor = [0u8; 16];
            descriptor[0..8].copy_from_slice(&address.to_le_bytes());
            descriptor[8..12].copy_from_slice(&len.to_le_bytes());
            let last = index + 1 == count;
            let mut flags = if writable { DESC_WRITE } else { 0 };
            if !last {
                flags |= DESC_NEXT;
            }
            descriptor[12..14].copy_from_slice(&flags.to_le_bytes());
            if !last {
                descriptor[14..16].copy_from_slice(&((slot + 1) % self.size).to_le_bytes());
            }
            runtime.write_user_bytes(self.desc_va + u64::from(slot) * 16, &descriptor)?;
        }
        for offset in 0..count {
            let slot = (head + offset as u16) % self.size;
            self.in_use[usize::from(slot)] = true;
        }
        self.chain_len[usize::from(head)] = count as u8;
        let ring = self.avail_idx % self.size;
        runtime.write_user_bytes(self.avail_va + 4 + u64::from(ring) * 2, &head.to_le_bytes())?;
        let next = self.avail_idx.wrapping_add(1);
        fence(Ordering::Release);
        runtime.write_user_u16(self.avail_va + 2, next)?;
        self.avail_idx = next;
        self.next_desc = (head + count as u16) % self.size;
        Ok(head)
    }

    /// 读取一条完成；无新完成返回 `Ok(None)`。
    ///
    /// `id` 超出队列、不是链头、链内连接非法/环回、重复完成或 `len` 超过整条链
    /// 容量都返回 [`Error::InvalidResponse`]，且不推进已消费计数。
    pub fn poll<T: SyscallTransport>(
        &mut self,
        runtime: &Runtime<T>,
    ) -> Result<Option<Completion>> {
        let used_idx = runtime.read_user_u16(self.used_va + 2)?;
        let delta = used_idx.wrapping_sub(self.used_seen);
        if delta == 0 {
            return Ok(None);
        }
        if delta > self.size {
            return Err(Error::InvalidResponse);
        }
        fence(Ordering::Acquire);
        let slot = self.used_seen % self.size;
        let element = self.used_va + 4 + u64::from(slot) * 8;
        let id = runtime.read_user_u32(element)?;
        let len = runtime.read_user_u32(element + 4)?;
        if id >= u32::from(self.size) {
            return Err(Error::InvalidResponse);
        }
        let id = id as u16;
        let chain = usize::from(self.chain_len[usize::from(id)]);
        if chain == 0 || !self.in_use[usize::from(id)] {
            return Err(Error::InvalidResponse);
        }
        let mut slots = [0u16; MAX_TRACKED_DESCRIPTORS];
        let mut seen = [false; MAX_TRACKED_DESCRIPTORS];
        let mut cursor = id;
        let mut total = 0u64;
        for (step, slots_at) in slots.iter_mut().take(chain).enumerate() {
            if !self.in_use[usize::from(cursor)] || seen[usize::from(cursor)] {
                return Err(Error::InvalidResponse);
            }
            seen[usize::from(cursor)] = true;
            *slots_at = cursor;
            let len = runtime.read_user_u32(self.desc_va + u64::from(cursor) * 16 + 8)?;
            let flags_next = runtime.read_user_u32(self.desc_va + u64::from(cursor) * 16 + 12)?;
            let flags = flags_next as u16;
            let next = (flags_next >> 16) as u16;
            // used.len 只计设备可写段的写入量（设备可读段不产生写回字节）。
            if flags & DESC_WRITE != 0 {
                total += u64::from(len);
            }
            let last = step + 1 == chain;
            if (flags & DESC_NEXT != 0) == last || next >= self.size {
                return Err(Error::InvalidResponse);
            }
            if !last {
                cursor = next;
            }
        }
        if u64::from(len) > total {
            return Err(Error::InvalidResponse);
        }
        for &slot in &slots[..chain] {
            self.in_use[usize::from(slot)] = false;
        }
        self.chain_len[usize::from(id)] = 0;
        self.used_seen = self.used_seen.wrapping_add(1);
        Ok(Some(Completion { id, len }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TransportError;

    struct Never;
    impl SyscallTransport for Never {
        fn invoke(&self, _: u64, _: [u64; 6]) -> core::result::Result<u64, TransportError> {
            unreachable!("the queue only performs user-memory accesses")
        }
    }

    #[repr(align(4096))]
    struct Page([u8; 4096]);

    #[test]
    fn submit_validates_completions_and_refuses_slot_reuse_while_in_flight() {
        let runtime = Runtime::new(Never);
        let mut page = Page([0u8; 4096]);
        let base = page.0.as_mut_ptr() as u64;
        let (desc, avail, used, common, notify) =
            (base, base + 0x400, base + 0x800, base + 0xc00, base + 0xd00);
        // common config 的 queue_size = 2（其余字段由队列写入）。
        runtime
            .write_user_u16(common + COMMON_QUEUE_SIZE, 2)
            .unwrap();
        let mut queue = VirtQueue::new(
            &runtime, common, notify, desc, 0x1000, avail, 0x2000, used, 0x3000,
        )
        .unwrap();
        assert_eq!(queue.size(), 2);
        assert_eq!(queue.submit(&runtime, 0x5000, 16).unwrap(), 0);
        assert_eq!(queue.next_slot(), 1);
        assert_eq!(queue.submit(&runtime, 0x6000, 16).unwrap(), 1);
        assert_eq!(queue.available(), 0);
        assert_eq!(queue.submit(&runtime, 0x7000, 16), Err(Error::Again));

        // 模拟设备完成描述符 0（len 8），used idx = 1。
        runtime.write_user_u32(used + 4, 0).unwrap();
        runtime.write_user_u32(used + 8, 8).unwrap();
        runtime.write_user_u16(used + 2, 1).unwrap();
        let completion = queue.poll(&runtime).unwrap().unwrap();
        assert_eq!(completion, Completion { id: 0, len: 8 });

        // 槽 0 已消费，下一次提交复用槽 0。
        assert_eq!(queue.submit(&runtime, 0x8000, 16).unwrap(), 0);

        // 非法 id 必须被拒绝。
        runtime.write_user_u32(used + 12, 9).unwrap();
        runtime.write_user_u32(used + 16, 16).unwrap();
        runtime.write_user_u16(used + 2, 2).unwrap();
        assert_eq!(queue.poll(&runtime), Err(Error::InvalidResponse));
    }

    #[test]
    fn reset_discards_stale_completions_and_rearms_the_queue() {
        let runtime = Runtime::new(Never);
        let mut page = Page([0u8; 4096]);
        let base = page.0.as_mut_ptr() as u64;
        let (desc, avail, used, common, notify) =
            (base, base + 0x400, base + 0x800, base + 0xc00, base + 0xd00);
        runtime
            .write_user_u16(common + COMMON_QUEUE_SIZE, 2)
            .unwrap();
        let mut queue = VirtQueue::new(
            &runtime, common, notify, desc, 0x1000, avail, 0x2000, used, 0x3000,
        )
        .unwrap();
        assert_eq!(queue.submit(&runtime, 0x5000, 16).unwrap(), 0);
        runtime.write_user_u32(used + 4, 0).unwrap();
        runtime.write_user_u32(used + 8, 8).unwrap();
        runtime.write_user_u16(used + 2, 1).unwrap();
        assert!(queue.poll(&runtime).unwrap().is_some());

        // 第二个请求在途；此时旧代次的完成（id 0，槽已消费）必须被拒绝。
        assert_eq!(queue.submit(&runtime, 0x6000, 16).unwrap(), 1);
        runtime.write_user_u32(used + 12, 0).unwrap();
        runtime.write_user_u32(used + 16, 8).unwrap();
        runtime.write_user_u16(used + 2, 2).unwrap();
        assert_eq!(queue.poll(&runtime), Err(Error::InvalidResponse));

        // 复位丢弃在途项并清零 idx；重新提交得到新代次完成。
        queue.reset(&runtime).unwrap();
        assert_eq!(queue.generation(), 2);
        assert_eq!(queue.available(), 2);
        assert_eq!(queue.submit(&runtime, 0x7000, 16).unwrap(), 0);
        runtime.write_user_u32(used + 4, 0).unwrap();
        runtime.write_user_u32(used + 8, 16).unwrap();
        runtime.write_user_u16(used + 2, 1).unwrap();
        assert_eq!(
            queue.poll(&runtime).unwrap(),
            Some(Completion { id: 0, len: 16 })
        );
    }

    #[test]
    fn descriptor_chain_completes_as_one_request_and_releases_every_slot() {
        let runtime = Runtime::new(Never);
        let mut page = Page([0u8; 4096]);
        let base = page.0.as_mut_ptr() as u64;
        let (desc, avail, used, common, notify) =
            (base, base + 0x400, base + 0x800, base + 0xc00, base + 0xd00);
        runtime
            .write_user_u16(common + COMMON_QUEUE_SIZE, 4)
            .unwrap();
        let mut queue = VirtQueue::new(
            &runtime, common, notify, desc, 0x1000, avail, 0x2000, used, 0x3000,
        )
        .unwrap();
        let head = queue
            .submit_chain(&runtime, &[(0x5000, 8), (0x6000, 8)])
            .unwrap();
        assert_eq!(head, 0);
        assert_eq!(queue.next_slot(), 2);
        assert_eq!(queue.available(), 2);

        // 完成一条链：len 是整条链写入总量，一次释放头与后续槽。
        runtime.write_user_u32(used + 4, 0).unwrap();
        runtime.write_user_u32(used + 8, 16).unwrap();
        runtime.write_user_u16(used + 2, 1).unwrap();
        assert_eq!(
            queue.poll(&runtime).unwrap(),
            Some(Completion { id: 0, len: 16 })
        );
        // 游标在 2；4 个槽全部空闲时环回后仍连续可分配。
        assert_eq!(queue.available(), 4);

        // 中间描述符作为完成 id 必须被拒绝，且不消费。
        let head = queue
            .submit_chain(&runtime, &[(0x7000, 8), (0x8000, 8)])
            .unwrap();
        assert_eq!(head, 2);
        runtime.write_user_u32(used + 12, 3).unwrap();
        runtime.write_user_u32(used + 16, 8).unwrap();
        runtime.write_user_u16(used + 2, 2).unwrap();
        assert_eq!(queue.poll(&runtime), Err(Error::InvalidResponse));
        // 头描述符完成后整条链释放。
        runtime.write_user_u32(used + 12, 2).unwrap();
        runtime.write_user_u32(used + 16, 16).unwrap();
        assert_eq!(
            queue.poll(&runtime).unwrap(),
            Some(Completion { id: 2, len: 16 })
        );
        assert_eq!(queue.available(), 4);
    }

    #[test]
    fn mixed_chain_counts_only_device_writable_bytes() {
        let runtime = Runtime::new(Never);
        let mut page = Page([0u8; 4096]);
        let base = page.0.as_mut_ptr() as u64;
        let (desc, avail, used, common, notify) =
            (base, base + 0x400, base + 0x800, base + 0xc00, base + 0xd00);
        runtime
            .write_user_u16(common + COMMON_QUEUE_SIZE, 2)
            .unwrap();
        let mut queue = VirtQueue::new(
            &runtime, common, notify, desc, 0x1000, avail, 0x2000, used, 0x3000,
        )
        .unwrap();
        let head = queue
            .submit_chain_mixed(&runtime, &[(0x5000, 8, false), (0x6000, 8, true)])
            .unwrap();
        assert_eq!(head, 0);
        let first = runtime.read_user_u32(desc + 12).unwrap();
        let second = runtime.read_user_u32(desc + 16 + 12).unwrap();
        assert_eq!(first as u16, DESC_NEXT, "设备只读段不得置 WRITE");
        assert_eq!(second as u16, DESC_WRITE, "末段可写且无 NEXT");

        // 设备只写回可写段的 8 字节。
        runtime.write_user_u32(used + 4, 0).unwrap();
        runtime.write_user_u32(used + 8, 8).unwrap();
        runtime.write_user_u16(used + 2, 1).unwrap();
        assert_eq!(
            queue.poll(&runtime).unwrap(),
            Some(Completion { id: 0, len: 8 })
        );

        // 超过可写容量的 len 被拒绝（只读段的 8 字节不计入）。
        queue
            .submit_chain_mixed(&runtime, &[(0x7000, 8, false), (0x8000, 8, true)])
            .unwrap();
        runtime.write_user_u32(used + 12, 0).unwrap();
        runtime.write_user_u32(used + 16, 9).unwrap();
        runtime.write_user_u16(used + 2, 2).unwrap();
        assert_eq!(queue.poll(&runtime), Err(Error::InvalidResponse));
    }

    #[test]
    fn descriptor_chains_wrap_reject_bad_links_and_never_partially_allocate() {
        let runtime = Runtime::new(Never);
        let mut page = Page([0u8; 4096]);
        let base = page.0.as_mut_ptr() as u64;
        let (desc, avail, used, common, notify) =
            (base, base + 0x400, base + 0x800, base + 0xc00, base + 0xd00);
        runtime
            .write_user_u16(common + COMMON_QUEUE_SIZE, 4)
            .unwrap();
        let mut queue = VirtQueue::new(
            &runtime, common, notify, desc, 0x1000, avail, 0x2000, used, 0x3000,
        )
        .unwrap();
        // 单请求推进游标到 3，链跨过环尾（3 → 0）。
        for index in 0..3u32 {
            assert_eq!(
                queue
                    .submit(&runtime, 0x5000 + u64::from(index), 8)
                    .unwrap(),
                index as u16
            );
            let ring = index as u16;
            runtime
                .write_user_u32(used + 4 + u64::from(ring) * 8, index)
                .unwrap();
            runtime
                .write_user_u32(used + 8 + u64::from(ring) * 8, 8)
                .unwrap();
            runtime.write_user_u16(used + 2, ring + 1).unwrap();
            assert!(queue.poll(&runtime).unwrap().is_some());
        }
        assert_eq!(queue.next_slot(), 3);
        let head = queue
            .submit_chain(&runtime, &[(0x9000, 8), (0xa000, 8)])
            .unwrap();
        assert_eq!(head, 3);
        runtime.write_user_u32(used + 28, 3).unwrap();
        runtime.write_user_u32(used + 32, 16).unwrap();
        runtime.write_user_u16(used + 2, 4).unwrap();
        assert_eq!(
            queue.poll(&runtime).unwrap(),
            Some(Completion { id: 3, len: 16 })
        );

        // 环回后的链：游标 1，占 1,2；坏连接（next 指向自身）必须拒绝。
        let head = queue
            .submit_chain(&runtime, &[(0xb000, 8), (0xc000, 8)])
            .unwrap();
        assert_eq!(head, 1);
        runtime.write_user_u16(desc + 16 + 14, head).unwrap();
        // used_seen = 4 → 环形位置 0。
        runtime.write_user_u32(used + 4, u32::from(head)).unwrap();
        runtime.write_user_u32(used + 8, 16).unwrap();
        runtime.write_user_u16(used + 2, 5).unwrap();
        assert_eq!(queue.poll(&runtime), Err(Error::InvalidResponse));

        // 修复连接后，超容量 len 被拒绝；随后合法完成可释放链。
        runtime.write_user_u16(desc + 16 + 14, 2).unwrap();
        runtime.write_user_u32(used + 8, 17).unwrap();
        assert_eq!(queue.poll(&runtime), Err(Error::InvalidResponse));
        runtime.write_user_u32(used + 8, 16).unwrap();
        assert_eq!(
            queue.poll(&runtime).unwrap(),
            Some(Completion { id: 1, len: 16 })
        );

        // 部分冲突的链必须整体返回 Again，不改游标、不写描述符。
        let head = queue
            .submit_chain(&runtime, &[(0xd000, 8), (0xe000, 8), (0xf000, 8)])
            .unwrap();
        assert_eq!(head, 3);
        assert_eq!(queue.next_slot(), 2);
        let slot_two = runtime.read_user_u32(desc + 2 * 16).unwrap();
        // 游标 2；下一个两槽链是 2,3，而槽 3 在途。
        assert_eq!(
            queue.submit_chain(&runtime, &[(0x1000, 8), (0x2000, 8)]),
            Err(Error::Again)
        );
        assert_eq!(queue.next_slot(), 2);
        assert_eq!(runtime.read_user_u32(desc + 2 * 16).unwrap(), slot_two);
    }

    #[test]
    fn completion_longer_than_the_descriptor_is_rejected() {
        let runtime = Runtime::new(Never);
        let mut page = Page([0u8; 4096]);
        let base = page.0.as_mut_ptr() as u64;
        let (desc, avail, used, common, notify) =
            (base, base + 0x400, base + 0x800, base + 0xc00, base + 0xd00);
        runtime
            .write_user_u16(common + COMMON_QUEUE_SIZE, 2)
            .unwrap();
        let mut queue = VirtQueue::new(
            &runtime, common, notify, desc, 0x1000, avail, 0x2000, used, 0x3000,
        )
        .unwrap();
        assert_eq!(queue.submit(&runtime, 0x5000, 8).unwrap(), 0);
        runtime.write_user_u32(used + 4, 0).unwrap();
        runtime.write_user_u32(used + 8, 9).unwrap();
        runtime.write_user_u16(used + 2, 1).unwrap();
        assert_eq!(queue.poll(&runtime), Err(Error::InvalidResponse));
    }
}
