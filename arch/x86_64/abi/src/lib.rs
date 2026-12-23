#![no_std]
#![forbid(unsafe_code)]

//! x86_64 异常返回与系统调用现场的机器布局。原生调用号由 prima-abi 定义。

/// `SretFrame` 的字节长度（20 × u64）。
pub const SRET_FRAME_LEN: usize = 0xA0;

/// `SretFrame` 的对齐要求。
pub const SRET_FRAME_ALIGN: usize = 16;

/// x86_64 异常返回帧：20 个 u64，字段顺序与 `cosir::state::SretFrame` 一致。
///
/// 字节布局（little-endian，8 字节槽）：
/// `0x00 rax, 0x08 rbx, 0x10 rcx, 0x18 rdx, 0x20 rsi, 0x28 rdi, 0x30 rbp,
/// 0x38 rsp, 0x40 r8, 0x48 r9, 0x50 r10, 0x58 r11, 0x60 r12, 0x68 r13,
/// 0x70 r14, 0x78 r15, 0x80 rflags, 0x88 rip, 0x90 cs, 0x98 ss`。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SretFrame {
    pub rax: u64,
    pub rbx: u64,
    pub rcx: u64,
    pub rdx: u64,
    pub rsi: u64,
    pub rdi: u64,
    pub rbp: u64,
    pub rsp: u64,
    pub r8: u64,
    pub r9: u64,
    pub r10: u64,
    pub r11: u64,
    pub r12: u64,
    pub r13: u64,
    pub r14: u64,
    pub r15: u64,
    pub rflags: u64,
    pub rip: u64,
    pub cs: u64,
    pub ss: u64,
}

const _: () = assert!(size_of::<SretFrame>() == SRET_FRAME_LEN);

impl SretFrame {
    /// 全零帧（供静态初始化与默认值）。
    pub const ZERO: Self = Self {
        rax: 0,
        rbx: 0,
        rcx: 0,
        rdx: 0,
        rsi: 0,
        rdi: 0,
        rbp: 0,
        rsp: 0,
        r8: 0,
        r9: 0,
        r10: 0,
        r11: 0,
        r12: 0,
        r13: 0,
        r14: 0,
        r15: 0,
        rflags: 0,
        rip: 0,
        cs: 0,
        ss: 0,
    };

    /// 从固定长度字节流解码（little-endian）。
    pub fn decode(bytes: &[u8; SRET_FRAME_LEN]) -> Self {
        let word = |offset: usize| {
            let mut raw = [0u8; 8];
            raw.copy_from_slice(&bytes[offset..offset + 8]);
            u64::from_le_bytes(raw)
        };
        Self {
            rax: word(0x00),
            rbx: word(0x08),
            rcx: word(0x10),
            rdx: word(0x18),
            rsi: word(0x20),
            rdi: word(0x28),
            rbp: word(0x30),
            rsp: word(0x38),
            r8: word(0x40),
            r9: word(0x48),
            r10: word(0x50),
            r11: word(0x58),
            r12: word(0x60),
            r13: word(0x68),
            r14: word(0x70),
            r15: word(0x78),
            rflags: word(0x80),
            rip: word(0x88),
            cs: word(0x90),
            ss: word(0x98),
        }
    }

    /// 编码为固定长度字节流（little-endian）。
    pub fn encode(&self) -> [u8; SRET_FRAME_LEN] {
        let mut bytes = [0u8; SRET_FRAME_LEN];
        let mut put = |offset: usize, value: u64| {
            bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
        };
        put(0x00, self.rax);
        put(0x08, self.rbx);
        put(0x10, self.rcx);
        put(0x18, self.rdx);
        put(0x20, self.rsi);
        put(0x28, self.rdi);
        put(0x30, self.rbp);
        put(0x38, self.rsp);
        put(0x40, self.r8);
        put(0x48, self.r9);
        put(0x50, self.r10);
        put(0x58, self.r11);
        put(0x60, self.r12);
        put(0x68, self.r13);
        put(0x70, self.r14);
        put(0x78, self.r15);
        put(0x80, self.rflags);
        put(0x88, self.rip);
        put(0x90, self.cs);
        put(0x98, self.ss);
        bytes
    }
}

/// ABI 现场帧的长度（qword）：`[num, arg0..arg5, cs]`。
pub const ABI_FRAME_QWORDS: usize = 8;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn return_frame_keeps_register_offsets() {
        assert_eq!(core::mem::offset_of!(SretFrame, rsp), 0x38);
        assert_eq!(core::mem::offset_of!(SretFrame, rip), 0x88);
        assert_eq!(core::mem::offset_of!(SretFrame, ss), 0x98);
        let bytes = core::array::from_fn(|i| i as u8);
        let frame = SretFrame::decode(&bytes);
        assert_eq!(frame.rip, 0x8f8e8d8c8b8a8988);
        assert_eq!(frame.encode(), bytes);
    }
}

pub mod init;
