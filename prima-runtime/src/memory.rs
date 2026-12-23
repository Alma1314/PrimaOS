//! 用户地址空间与 MemorySegment 操作。

use crate::{Capability, Error, Result, Rights, SyscallTransport, syscall, transport::Runtime};

impl<T: SyscallTransport> Runtime<T> {
    /// 创建 Segment，返回其根 Capability。
    pub fn memseg_create(&self, pages: u64, allowed_access: Rights) -> Result<Capability> {
        let raw = self.call(
            syscall::MEMSEG_CREATE,
            [pages, allowed_access.bits(), 0, 0, 0, 0],
        )?;
        Capability::from_raw(raw)
    }

    /// 将 Segment 的一段映射到目标 Task 的地址空间。
    pub fn memseg_map(
        &self,
        segment: Capability,
        task: Capability,
        segment_offset: u64,
        target_address: u64,
        pages: u64,
        access: Rights,
    ) -> Result<()> {
        self.call_unit(
            syscall::MEMSEG_MAP,
            [
                segment.as_raw(),
                task.as_raw(),
                segment_offset,
                target_address,
                pages,
                access.bits(),
            ],
        )
    }

    /// 解除目标 Task 地址空间中的映射。
    pub fn memseg_unmap(&self, task: Capability, target_address: u64, pages: u64) -> Result<()> {
        self.call_unit(
            syscall::MEMSEG_UNMAP,
            [task.as_raw(), target_address, pages, 0, 0, 0],
        )
    }

    /// Change existing mappings after the kernel's ownership and rights checks.
    pub fn memseg_protect(
        &self,
        task: Capability,
        address: u64,
        pages: u64,
        access: Rights,
    ) -> Result<()> {
        self.call_unit(
            prima_abi::syscall::SYS_MEMSEG_PROTECT,
            [task.as_raw(), address, pages, access.bits(), 0, 0],
        )
    }

    /// 销毁 Segment 对象。
    pub fn memseg_destroy(&self, segment: Capability) -> Result<()> {
        self.call_unit(syscall::MEMSEG_DESTROY, [segment.as_raw(), 0, 0, 0, 0, 0])
    }

    /// Disable or restore hardware user access while retaining mappings and COW.
    pub fn vspace_access_enable(
        &self,
        task: Capability,
        address: u64,
        pages: u64,
        enabled: bool,
    ) -> Result<()> {
        self.call_unit(
            prima_abi::syscall::SYS_VSPACE_ACCESS_ENABLE,
            [task.as_raw(), address, pages, u64::from(enabled), 0, 0],
        )
    }

    /// 将字节写入当前 Task 已映射且可写的用户地址区间。
    ///
    /// 调用方必须先通过 `memseg_map` 建立覆盖整个区间的可写映射；无效或只读地址仍由
    /// CPU 页表权限保护并可能触发用户态 Page Fault。地址加法溢出会在触碰内存前拒绝。
    pub fn write_user_bytes(&self, address: u64, bytes: &[u8]) -> Result<()> {
        address
            .checked_add(bytes.len() as u64)
            .ok_or(Error::InvalidInput)?;
        for (index, byte) in bytes.iter().copied().enumerate() {
            prima_mapped_access::write_u8_at(address, index as u64, byte);
        }
        Ok(())
    }

    /// 从当前 Task 已映射且可读的用户地址区间读回字节。
    ///
    /// SPEC-088：服务端解析对端写入共享 Segment 的 wire 消息时需要读回。调用方必须先通过
    /// `memseg_map` 建立覆盖整个区间的可读映射；地址加法溢出会在触碰内存前拒绝。
    pub fn read_user_bytes(&self, address: u64, out: &mut [u8]) -> Result<()> {
        address
            .checked_add(out.len() as u64)
            .ok_or(Error::InvalidInput)?;
        for (index, byte) in out.iter_mut().enumerate() {
            *byte = prima_mapped_access::read_u8_at(address, index as u64);
        }
        Ok(())
    }

    /// 以 4 字节访问读回一个以 little-endian 编码的 u32。
    ///
    /// DG-7-1c：MMIO 寄存器必须按自然宽度访问——QEMU 的 virtio common 处理按寄存器
    /// 返回整字，1 字节读会被内存核心截成低字节。调用方须先通过 `dev_mmio_map`
    /// 建立可读映射；未对齐或地址溢出会在触碰内存前拒绝。
    pub fn read_user_u32(&self, address: u64) -> Result<u32> {
        if !address.is_multiple_of(4) || address.checked_add(4).is_none() {
            return Err(Error::InvalidInput);
        }
        Ok(prima_mapped_access::read_u32(address))
    }

    /// 以 1 字节访问读回一个 u8（设备状态等按字节定义的寄存器）。
    pub fn read_user_u8(&self, address: u64) -> Result<u8> {
        if address.checked_add(1).is_none() {
            return Err(Error::InvalidInput);
        }
        Ok(prima_mapped_access::read_u8(address))
    }

    /// 以 2 字节访问读回一个 little-endian u16。
    pub fn read_user_u16(&self, address: u64) -> Result<u16> {
        if !address.is_multiple_of(2) || address.checked_add(2).is_none() {
            return Err(Error::InvalidInput);
        }
        Ok(prima_mapped_access::read_u16(address))
    }

    /// 以 1 字节访问写一个 u8。
    pub fn write_user_u8(&self, address: u64, value: u8) -> Result<()> {
        if address.checked_add(1).is_none() {
            return Err(Error::InvalidInput);
        }
        prima_mapped_access::write_u8(address, value);
        Ok(())
    }

    /// 以 2 字节访问写一个 little-endian u16。
    pub fn write_user_u16(&self, address: u64, value: u16) -> Result<()> {
        if !address.is_multiple_of(2) || address.checked_add(2).is_none() {
            return Err(Error::InvalidInput);
        }
        prima_mapped_access::write_u16(address, value);
        Ok(())
    }

    /// 以 4 字节访问写一个 little-endian u32。
    pub fn write_user_u32(&self, address: u64, value: u32) -> Result<()> {
        if !address.is_multiple_of(4) || address.checked_add(4).is_none() {
            return Err(Error::InvalidInput);
        }
        prima_mapped_access::write_u32(address, value);
        Ok(())
    }

    /// 读回一个以 little-endian 编码的 u64。
    pub fn read_user_u64(&self, address: u64) -> Result<u64> {
        let mut bytes = [0u8; 8];
        self.read_user_bytes(address, &mut bytes)?;
        Ok(u64::from_le_bytes(bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Runtime, SyscallTransport, TransportError};

    struct Never;
    impl SyscallTransport for Never {
        fn invoke(&self, _: u64, _: [u64; 6]) -> core::result::Result<u64, TransportError> {
            unreachable!("read_user_u32 rejects before touching memory")
        }
    }

    #[test]
    fn mmio_width_accessors_reject_unaligned_and_overflowing_addresses() {
        let runtime = Runtime::new(Never);
        assert_eq!(runtime.read_user_u32(0x1001), Err(Error::InvalidInput));
        assert_eq!(runtime.read_user_u16(0x1001), Err(Error::InvalidInput));
        assert_eq!(runtime.write_user_u32(0x1002, 0), Err(Error::InvalidInput));
        assert_eq!(runtime.write_user_u16(0x1001, 0), Err(Error::InvalidInput));
        // 对齐但 +宽度 溢出。
        assert_eq!(
            runtime.read_user_u32(u64::MAX - 3),
            Err(Error::InvalidInput)
        );
        assert_eq!(
            runtime.read_user_u16(u64::MAX - 1),
            Err(Error::InvalidInput)
        );
    }
}
