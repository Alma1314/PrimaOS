//! DG-7-3：virtio 分裂队列的受限单缓冲提交与完成校验。
//!
//! 只支持队列 0、单描述符请求（无 NEXT 链）与最多 [`MAX_TRACKED_DESCRIPTORS`]
//! 个描述符的队列。驱动侧负责：
//!
//! - 描述符槽在其 used 完成被消费前不得复用（队列满返回 [`crate::Error::Again`]）；
//! - used 环的 id/len 必须落在已提交描述符范围内，否则 [`crate::Error::InvalidResponse`]；
//! - 发布 avail idx 前 release fence，读取 completed 后 acquire fence。

use crate::{Error, Result, SyscallTransport, transport::Runtime};
use core::sync::atomic::{Ordering, fence};

const COMMON_QUEUE_SELECT: u64 = 0x16;
const COMMON_QUEUE_SIZE: u64 = 0x18;
const COMMON_QUEUE_ENABLE: u64 = 0x1c;
const COMMON_QUEUE_DESC: u64 = 0x20;
const COMMON_QUEUE_AVAIL: u64 = 0x28;
const COMMON_QUEUE_USED: u64 = 0x30;
const DESC_WRITE: u16 = 2;

/// 本实现跟踪的最大描述符数（含空闲槽位检查）。
pub const MAX_TRACKED_DESCRIPTORS: usize = 64;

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
    generation: u32,
    in_use: [bool; MAX_TRACKED_DESCRIPTORS],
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
        runtime.write_user_u16(common_va + COMMON_QUEUE_SELECT, 0)?;
        let size = runtime.read_user_u16(common_va + COMMON_QUEUE_SIZE)?;
        if size == 0 || usize::from(size) > MAX_TRACKED_DESCRIPTORS {
            return Err(Error::InvalidInput);
        }
        write_u64(runtime, common_va + COMMON_QUEUE_DESC, desc_phys)?;
        write_u64(runtime, common_va + COMMON_QUEUE_AVAIL, avail_phys)?;
        write_u64(runtime, common_va + COMMON_QUEUE_USED, used_phys)?;
        runtime.write_user_u16(common_va + COMMON_QUEUE_ENABLE, 1)?;
        Ok(Self {
            notify_va,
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
            generation: 1,
            in_use: [false; MAX_TRACKED_DESCRIPTORS],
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
        self.avail_idx = 0;
        self.used_seen = 0;
        self.generation = self.generation.wrapping_add(1).max(1);
        runtime.write_user_u16(self.avail_va + 2, 0)?;
        runtime.write_user_u16(self.used_va + 2, 0)?;
        Ok(())
    }

    /// 重新写队列地址并启用（设备复位后调用）；队列大小变化即拒绝。
    pub fn reprogram<T: SyscallTransport>(&mut self, runtime: &Runtime<T>) -> Result<()> {
        runtime.write_user_u16(self.common_va + COMMON_QUEUE_SELECT, 0)?;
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

    /// 下一次 `submit` 将使用的描述符槽位（供调用者准备该槽的数据地址）。
    pub fn next_slot(&self) -> u16 {
        self.avail_idx % self.size
    }

    /// 队列可再接受的请求数。
    pub fn available(&self) -> u16 {
        u16::try_from(
            self.in_use[..usize::from(self.size)]
                .iter()
                .filter(|in_use| !**in_use)
                .count(),
        )
        .unwrap_or(0)
    }

    /// 通知设备处理队列 0。
    pub fn notify<T: SyscallTransport>(&self, runtime: &Runtime<T>) -> Result<()> {
        runtime.write_user_u16(self.notify_va, 0)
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
        if len == 0 {
            return Err(Error::InvalidInput);
        }
        let slot = self.next_slot();
        if self.in_use[usize::from(slot)] {
            return Err(Error::Again);
        }
        let mut descriptor = [0u8; 16];
        descriptor[0..8].copy_from_slice(&device_addr.to_le_bytes());
        descriptor[8..12].copy_from_slice(&len.to_le_bytes());
        descriptor[12..14].copy_from_slice(&DESC_WRITE.to_le_bytes());
        runtime.write_user_bytes(self.desc_va + u64::from(slot) * 16, &descriptor)?;
        runtime.write_user_bytes(self.avail_va + 4 + u64::from(slot) * 2, &slot.to_le_bytes())?;
        self.in_use[usize::from(slot)] = true;
        let next = self.avail_idx.wrapping_add(1);
        fence(Ordering::Release);
        runtime.write_user_u16(self.avail_va + 2, next)?;
        self.avail_idx = next;
        Ok(slot)
    }

    /// 读取一条完成；无新完成返回 `Ok(None)`。
    ///
    /// `id` 超出队列、描述符未提交、重复完成或 `len` 超过描述符长度都返回
    /// [`Error::InvalidResponse`]，且不推进已消费计数。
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
        if !self.in_use[usize::from(id)] {
            return Err(Error::InvalidResponse);
        }
        let descriptor_len = runtime.read_user_u32(self.desc_va + u64::from(id) * 16 + 8)?;
        if len > descriptor_len {
            return Err(Error::InvalidResponse);
        }
        self.in_use[usize::from(id)] = false;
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
