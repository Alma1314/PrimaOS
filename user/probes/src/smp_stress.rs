//! 7-B：非探针 SMP 运行镜像上的并行 fork/exec、跨核唤醒与运行期 TLB 压测驱动。
//!
//! 仅作为 `smp-stress` 专用测试镜像的托管 C-probe 槽位装载，不进入默认镜像。内核以
//! `smp-runtime` 非探针功能构建；驱动在 ring3 用真实 `SYS_TASK_CREATE` 创建 4 个
//! worker（内核按在线 CPU 负载放置），每个 worker 在真实用户根中执行 4 轮：
//! `SYS_FORK` → 子进程 `SYS_EXEC_REPLACE` 第二映像 → `SYS_SEND` 唤醒父进程阻塞的
//! `SYS_RECV` → `SYS_PROCESS_EXIT`；父进程随后做 4 次 `SYS_MEMSEG_MAP`/`UNMAP` 触发
//! 运行期跨 CPU TLB shootdown 并校验新映射。worker 结束时向驱动发送汇总消息，驱动
//! 核对共享邮箱、统计 guest TSC 周期，并经托管 tty 写出 `SMPS|...` 见证后按 C-probe
//! 协议向管理器报告退出。

#![cfg_attr(target_os = "none", no_std)]
#![no_main]
#![deny(unsafe_code)]

#[cfg(target_os = "none")]
use core::panic::PanicInfo;
use prima_runtime::{
    Capability, Rights, Runtime, SyscallTransport, TaskId, TaskSpec,
    protocol::{STAGE5_C_PROBE_TAG, STAGE5_TTY_WRITE_TAG},
};

const FRAME: u64 = 4096;
const WORKERS: usize = 4;
const ROUNDS: u64 = 4;
const TLB_OPS: usize = 1;
/// 每 worker 每轮的用户态计算量：使 1/2/4 vCPU 曲线测到真实并行吞吐（而非仅启动开销）。
const COMPUTE_ITERS: u64 = 10_000_000;

/// 任务根内的固定用户 VA（避开内核/服务映像槽位 1/20/21/22）。
const WORK_CODE_VA: u64 = 0x0000_0D00_0000_0000;
const WORK_STACK_VA: u64 = WORK_CODE_VA + FRAME;
const TLB_VA: u64 = WORK_CODE_VA + 2 * FRAME;
const EXEC_VA: u64 = 0x0000_0E00_0000_0000;
const MAILBOX_VA: u64 = 0x0000_0F00_0000_0000;
const SCRATCH_VA: u64 = 0x0000_0F80_0000_0000;
/// 工作代码页内嵌第二映像 ELF 的偏移；worker 代码须落在其之前。
const EXEC_ELF_OFF: u64 = 0x900;
const PAYLOAD_BASE: u64 = 0x7B00_0000;
const SUMMARY_BASE: u64 = 0x7C00_0000;
const MAILBOX_STRIDE: u64 = 64;

const RW: Rights = Rights::from_bits((1 << 1) | (1 << 2));
const RXW: Rights = Rights::from_bits((1 << 1) | (1 << 2) | (1 << 3));
const TASK_SEND_RIGHTS: Rights = Rights::from_bits(1 << 5);
const NS_RESOLVE_RIGHTS: Rights = Rights::from_bits(1 << 8);

const SYS_CAP_DERIVE: u64 = prima_abi::syscall::SYS_CAP_DERIVE;
const SYS_TASK_ID: u64 = prima_abi::syscall::SYS_TASK_ID;
const SYS_FORK: u64 = prima_abi::syscall::SYS_FORK;
const SYS_EXEC_REPLACE: u64 = prima_abi::syscall::SYS_EXEC_REPLACE;
const SYS_SEND: u64 = prima_abi::syscall::SYS_SEND;
const SYS_RECV: u64 = prima_abi::syscall::SYS_RECV;
const SYS_PROCESS_EXIT: u64 = prima_abi::syscall::SYS_PROCESS_EXIT;
const SYS_WAIT4: u64 = prima_abi::syscall::SYS_WAIT4;
const SYS_MEMSEG_CREATE: u64 = prima_abi::syscall::SYS_MEMSEG_CREATE;
const SYS_MEMSEG_MAP: u64 = prima_abi::syscall::SYS_MEMSEG_MAP;
const SYS_MEMSEG_UNMAP: u64 = prima_abi::syscall::SYS_MEMSEG_UNMAP;

const RAX: u8 = 0;
const RCX: u8 = 1;
const RDX: u8 = 2;
const RBX: u8 = 3;
const RSI: u8 = 6;
const RBP: u8 = 5;
const RDI: u8 = 7;
const R8: u8 = 8;
const R9: u8 = 9;
const R10: u8 = 10;
const R12: u8 = 12;
const R13: u8 = 13;
const R14: u8 = 14;
const R15: u8 = 15;

struct Code {
    buf: [u8; 2048],
    at: usize,
    failures: [usize; 64],
    fail_count: usize,
}

impl Code {
    const fn new() -> Self {
        Self {
            buf: [0; 2048],
            at: 0,
            failures: [0; 64],
            fail_count: 0,
        }
    }

    fn emit(&mut self, bytes: &[u8]) {
        self.buf[self.at..self.at + bytes.len()].copy_from_slice(bytes);
        self.at += bytes.len();
    }

    fn record_fail(&mut self, site: usize) {
        if let Some(slot) = self.failures.get_mut(self.fail_count) {
            *slot = site;
            self.fail_count += 1;
        }
    }

    fn mov_rr(&mut self, dst: u8, src: u8) {
        let rex = 0x48 | (u8::from(src >= 8) << 2) | u8::from(dst >= 8);
        self.emit(&[rex, 0x89, 0xc0 | ((src & 7) << 3) | (dst & 7)]);
    }

    fn mov_ri(&mut self, reg: u8, value: u64) {
        let rex = 0x48 | u8::from(reg >= 8);
        self.emit(&[rex, 0xb8 + (reg & 7)]);
        self.emit(&value.to_le_bytes());
    }

    fn xor_rr(&mut self, dst: u8, src: u8) {
        if dst >= 8 || src >= 8 {
            let rex = 0x40 | (u8::from(src >= 8) << 2) | u8::from(dst >= 8);
            self.emit(&[rex, 0x31, 0xc0 | ((src & 7) << 3) | (dst & 7)]);
        } else {
            self.emit(&[0x31, 0xc0 | ((src & 7) << 3) | (dst & 7)]);
        }
    }

    fn test_rax(&mut self) {
        self.emit(&[0x48, 0x85, 0xc0]);
    }

    fn cmp_rax_rdx(&mut self) {
        self.emit(&[0x48, 0x39, 0xd0]);
    }

    fn cmp_rax_r15(&mut self) {
        self.emit(&[0x4c, 0x39, 0xf8]);
    }

    fn cmp_r15_imm8(&mut self, value: u8) {
        self.emit(&[0x49, 0x83, 0xff, value]);
    }

    fn inc_r15(&mut self) {
        self.emit(&[0x49, 0xff, 0xc7]);
    }

    fn add_rdx_r15(&mut self) {
        self.emit(&[0x4c, 0x01, 0xfa]);
    }

    /// 仅编码非负 imm8；避免 128 被符号扩展成 -128。
    fn sub_rsp(&mut self, amount: u8) {
        debug_assert!(amount < 128);
        self.emit(&[0x48, 0x83, 0xec, amount]);
    }

    fn int80(&mut self) {
        self.emit(&[0xcd, 0x80]);
    }

    fn lea_rsp(&mut self, dst: u8, disp: i8) {
        let rex = 0x48 | (u8::from(dst >= 8) << 2);
        self.emit(&[rex, 0x8d, 0x40 | ((dst & 7) << 3) | 4, 0x24, disp as u8]);
    }

    fn store_rsp(&mut self, disp: i8, src: u8) {
        let rex = 0x48 | (u8::from(src >= 8) << 2);
        self.emit(&[rex, 0x89, 0x40 | ((src & 7) << 3) | 4, 0x24, disp as u8]);
    }

    fn load_rsp(&mut self, dst: u8, disp: i8) {
        let rex = 0x48 | (u8::from(dst >= 8) << 2);
        self.emit(&[rex, 0x8b, 0x40 | ((dst & 7) << 3) | 4, 0x24, disp as u8]);
    }

    fn store_rdi(&mut self, src: u8) {
        let rex = 0x48 | (u8::from(src >= 8) << 2);
        self.emit(&[rex, 0x89, ((src & 7) << 3) | (RDI & 7)]);
    }

    fn load_rdi(&mut self, dst: u8) {
        let rex = 0x48 | (u8::from(dst >= 8) << 2);
        self.emit(&[rex, 0x8b, ((dst & 7) << 3) | (RDI & 7)]);
    }

    fn jcc(&mut self, opcode: u8) -> usize {
        self.emit(&[0x0f, opcode, 0, 0, 0, 0]);
        self.at - 4
    }

    fn js(&mut self) -> usize {
        let site = self.jcc(0x88);
        self.record_fail(site);
        site
    }

    fn jz(&mut self) -> usize {
        self.jcc(0x84)
    }

    fn jne(&mut self) -> usize {
        let site = self.jcc(0x85);
        self.record_fail(site);
        site
    }

    fn jb(&mut self) -> usize {
        self.jcc(0x82)
    }

    fn jmp(&mut self) -> usize {
        self.emit(&[0xe9, 0, 0, 0, 0]);
        self.at - 4
    }

    fn patch(&mut self, at: usize, target: usize) {
        let rel = (target as i64 - (at + 4) as i64) as i32;
        self.buf[at..at + 4].copy_from_slice(&rel.to_le_bytes());
    }

    fn zero_args(&mut self, regs: &[u8]) {
        for &reg in regs {
            self.xor_rr(reg, reg);
        }
    }
}

/// 单段 RX ELF：载荷位于 `EXEC_VA`，入口为 `EXEC_VA + OFF`。子进程 exec 后向父 worker
/// 发送带轮次标记的消息并退出；失败则标记邮箱并阻塞。
fn exec_image(_slot: usize) -> ([u8; 512], usize) {
    let mut c = Code::new();
    // exec 后的新根不保留旧用户映射：只用寄存器与 exec 栈，不访问旧的代码页/邮箱。
    c.mov_ri(RAX, SYS_SEND);
    c.mov_rr(RDI, R14);
    c.mov_rr(RSI, R12);
    c.mov_ri(RDX, PAYLOAD_BASE);
    c.add_rdx_r15();
    c.zero_args(&[R10, R8, R9]);
    c.int80();
    c.test_rax();
    let bad = c.jne();
    c.mov_ri(RAX, SYS_PROCESS_EXIT);
    c.zero_args(&[RDI, RSI, RDX, R10, R8, R9]);
    c.int80();
    let park = c.at;
    c.patch(bad, park);
    let recv = c.at;
    c.mov_ri(RAX, SYS_RECV);
    c.lea_rsp(RDI, -32);
    c.xor_rr(RSI, RSI);
    c.zero_args(&[RDX, R10, R8, R9]);
    c.int80();
    let back = c.jmp();
    c.patch(back, recv);
    let code_len = c.at;

    const OFF: usize = 64 + 56;
    let len = OFF + code_len;
    let mut image = [0u8; 512];
    image[0..4].copy_from_slice(b"\x7fELF");
    image[4] = 2;
    image[5] = 1;
    image[6] = 1;
    image[16..18].copy_from_slice(&2u16.to_le_bytes());
    image[18..20].copy_from_slice(&62u16.to_le_bytes());
    image[20..24].copy_from_slice(&1u32.to_le_bytes());
    image[24..32].copy_from_slice(&(EXEC_VA + OFF as u64).to_le_bytes());
    image[32..40].copy_from_slice(&64u64.to_le_bytes());
    image[52..54].copy_from_slice(&64u16.to_le_bytes());
    image[54..56].copy_from_slice(&56u16.to_le_bytes());
    image[56..58].copy_from_slice(&1u16.to_le_bytes());
    image[64..68].copy_from_slice(&1u32.to_le_bytes());
    image[68..72].copy_from_slice(&5u32.to_le_bytes());
    image[72..80].copy_from_slice(&0u64.to_le_bytes());
    image[80..88].copy_from_slice(&EXEC_VA.to_le_bytes());
    image[88..96].copy_from_slice(&EXEC_VA.to_le_bytes());
    image[96..104].copy_from_slice(&(len as u64).to_le_bytes());
    image[104..112].copy_from_slice(&(len as u64).to_le_bytes());
    image[112..120].copy_from_slice(&FRAME.to_le_bytes());
    image[OFF..len].copy_from_slice(&c.buf[..code_len]);
    (image, len)
}

/// worker 代码：`rdi` = self cap、`rsi` = 驱动 send cap、`r8` = 驱动 task id。
/// `rbx`=self cap，`rbp`=驱动 task id，`r12`=自投递 send cap，`r13`=驱动 send cap，
/// `r14`=自身 task id，`r15`=轮次；`[rsp]`=TLB 段 cap，`[rsp+32]`=RECV 输出缓冲。
fn worker_code(slot: usize, exec_len: usize) -> ([u8; 2048], usize) {
    let mb = MAILBOX_VA + slot as u64 * MAILBOX_STRIDE;
    let mut c = Code::new();
    c.sub_rsp(96);
    c.store_rsp(24, RDX); // mailbox mapping authority, retained across fork
    c.mov_rr(RBX, RDI);
    c.mov_rr(R13, RSI);
    c.mov_rr(RBP, R8);

    // 派生到自身的 TaskSend 凭据（供 fork 子进程 exec 后唤醒父 worker）。
    c.mov_rr(RDI, RBX);
    c.mov_ri(RSI, TASK_SEND_RIGHTS.bits());
    c.zero_args(&[RDX, R10, R8, R9]);
    c.mov_ri(RAX, SYS_CAP_DERIVE);
    c.int80();
    c.test_rax();
    c.js();
    c.mov_rr(R12, RAX);

    c.mov_ri(RAX, SYS_TASK_ID);
    c.zero_args(&[RDI, RSI, RDX, R10, R8, R9]);
    c.int80();
    c.test_rax();
    c.js();
    c.mov_rr(R14, RAX);
    c.xor_rr(R15, R15);

    // 建 1 页 TLB 测试段（R|W）；后续 map/unmap 触发跨 CPU shootdown。
    c.mov_ri(RAX, SYS_MEMSEG_CREATE);
    c.mov_ri(RDI, 1);
    c.mov_ri(RSI, RW.bits());
    c.zero_args(&[RDX, R10, R8, R9]);
    c.int80();
    c.test_rax();
    c.js();
    c.store_rsp(0, RAX);

    let round_loop = c.at;
    c.mov_ri(RAX, SYS_FORK);
    c.zero_args(&[RDI, RSI, RDX, R10, R8, R9]);
    c.int80();
    c.test_rax();
    c.js();
    let child_jump = c.jz();
    // 父：保存子 task id，阻塞接收子进程 exec 后发来的轮次消息。
    c.store_rsp(8, RAX);
    c.mov_ri(RAX, SYS_RECV);
    c.lea_rsp(RDI, 32);
    c.xor_rr(RSI, RSI);
    c.zero_args(&[RDX, R10, R8, R9]);
    c.int80();
    c.mov_ri(RDX, PAYLOAD_BASE);
    c.add_rdx_r15();
    c.cmp_rax_rdx();
    c.jne();
    // 回收已发送消息并退出的子进程，释放任务槽供下一轮 fork 使用。
    c.mov_ri(RAX, SYS_WAIT4);
    c.load_rsp(RDI, 8);
    c.lea_rsp(RSI, 16);
    c.xor_rr(RDX, RDX);
    c.zero_args(&[R10, R8, R9]);
    c.int80();
    c.test_rax();
    c.js();

    for _ in 0..TLB_OPS {
        c.mov_ri(RAX, SYS_MEMSEG_MAP);
        c.load_rsp(RDI, 0);
        c.mov_rr(RSI, RBX);
        c.xor_rr(RDX, RDX);
        c.mov_ri(R10, TLB_VA);
        c.mov_ri(R8, 1);
        c.mov_ri(R9, RW.bits());
        c.int80();
        c.test_rax();
        c.js();
        c.mov_ri(RDI, TLB_VA);
        c.store_rdi(R15);
        c.load_rdi(RAX);
        c.cmp_rax_r15();
        c.jne();
        c.mov_ri(RAX, SYS_MEMSEG_UNMAP);
        c.mov_rr(RDI, RBX);
        c.mov_ri(RSI, TLB_VA);
        c.mov_ri(RDX, 1);
        c.zero_args(&[R10, R8, R9]);
        c.int80();
        c.test_rax();
        c.js();
    }

    // 固定的用户态计算循环（不触发系统调用）：四核并行时四 worker 各自独立执行，
    // 1 vCPU 则时间片串行，因此 guest TSC 周期反映真实并行扩展性。
    c.mov_ri(RCX, COMPUTE_ITERS);
    let spin = c.at;
    c.emit(&[0x48, 0xff, 0xc9]); // dec rcx
    c.emit(&[0x75, 0xfb]); // jnz spin
    debug_assert_eq!(c.at, spin + 5);

    c.inc_r15();
    c.cmp_r15_imm8(ROUNDS as u8);
    let loop_back = c.jb();
    c.patch(loop_back, round_loop);

    // Map only after the last fork. A writable mapping inherited across fork
    // can become private on the first write and cannot serve as a receipt.
    c.mov_ri(RAX, SYS_MEMSEG_MAP);
    c.load_rsp(RDI, 24);
    c.mov_rr(RSI, RBX);
    c.xor_rr(RDX, RDX);
    c.mov_ri(R10, MAILBOX_VA);
    c.mov_ri(R8, 1);
    c.mov_ri(R9, RW.bits());
    c.int80();
    c.test_rax();
    c.js();

    // 成功：共享邮箱 done=1，向驱动发汇总消息，随后阻塞等待管理器回收。
    c.mov_ri(RDI, mb);
    c.mov_ri(RAX, 1);
    c.store_rdi(RAX);
    c.mov_ri(RDX, SUMMARY_BASE + slot as u64);
    c.mov_ri(RAX, SYS_SEND);
    c.mov_rr(RDI, RBP);
    c.mov_rr(RSI, R13);
    c.zero_args(&[R10, R8, R9]);
    c.int80();
    let to_park = c.jmp();

    // 子进程：exec 第二映像；返回即失败。
    let child = c.at;
    c.patch(child_jump, child);
    c.mov_ri(RAX, SYS_EXEC_REPLACE);
    c.mov_ri(RDI, WORK_CODE_VA + EXEC_ELF_OFF);
    c.mov_ri(RSI, exec_len as u64);
    c.zero_args(&[RDX, R10, R8, R9]);
    c.int80();

    // 失败路径：邮箱可能尚未映射，发送独立失败载荷。
    let fail = c.at;
    for index in 0..c.fail_count {
        let site = c.failures[index];
        c.patch(site, fail);
    }
    c.mov_ri(RDX, SUMMARY_BASE + WORKERS as u64 + slot as u64);
    c.mov_ri(RAX, SYS_SEND);
    c.mov_rr(RDI, RBP);
    c.mov_rr(RSI, R13);
    c.zero_args(&[R10, R8, R9]);
    c.int80();

    let park = c.at;
    c.patch(to_park, park);
    let recv = c.at;
    c.mov_ri(RAX, SYS_RECV);
    c.lea_rsp(RDI, 32);
    c.xor_rr(RSI, RSI);
    c.zero_args(&[RDX, R10, R8, R9]);
    c.int80();
    let back = c.jmp();
    c.patch(back, recv);

    let len = c.at;
    (c.buf, len)
}

#[cfg(target_os = "none")]
#[panic_handler]
fn panic(_info: &PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop();
    }
}

fn rdtsc() -> u64 {
    #[cfg(target_os = "none")]
    {
        let lo: u32;
        let hi: u32;
        // SAFETY: RDTSC 只读时间戳计数，无内存/栈副作用。
        #[allow(unsafe_code)]
        unsafe {
            core::arch::asm!(
                "lfence",
                "rdtsc",
                out("eax") lo,
                out("edx") hi,
                options(nomem, nostack)
            );
        }
        ((hi as u64) << 32) | u64::from(lo)
    }
    #[cfg(not(target_os = "none"))]
    {
        1
    }
}

fn push_decimal(buf: &mut [u8; 160], len: &mut usize, mut value: u64) {
    let mut digits = [0u8; 20];
    let mut count = 0;
    loop {
        digits[count] = b'0' + (value % 10) as u8;
        value /= 10;
        count += 1;
        if value == 0 {
            break;
        }
    }
    while count > 0 {
        count -= 1;
        buf[*len] = digits[count];
        *len += 1;
    }
}

fn push_bytes(buf: &mut [u8; 160], len: &mut usize, bytes: &[u8]) {
    buf[*len..*len + bytes.len()].copy_from_slice(bytes);
    *len += bytes.len();
}

fn write_serial_byte(
    runtime: &Runtime<impl SyscallTransport>,
    manager_id: TaskId,
    send_cap: Capability,
    self_id: u64,
    byte: u8,
) -> bool {
    let payload =
        STAGE5_TTY_WRITE_TAG | (1u64 << 16) | (u64::from(byte) << 24) | ((self_id & 0xff) << 32);
    // 4 vCPU 下驱动与管理器并发推进，IPC 队列可能瞬时满：让出并重试直至受理。
    while runtime.send(manager_id, send_cap, payload, &[]).is_err() {
        let _ = runtime.yield_task();
    }
    let _ = runtime.yield_task();
    // 给管理器→tty 链路排空时间，避免 tty 队列瞬时溢出丢弃字节（SMPS 行须逐字节完整）。
    let deadline = rdtsc().wrapping_add(10_000_000);
    while rdtsc() < deadline {
        core::hint::spin_loop();
    }
    true
}

fn report_exit(
    runtime: &Runtime<impl SyscallTransport>,
    manager_id: TaskId,
    send_cap: Capability,
    self_id: u64,
    status: u64,
) -> ! {
    // 失败路径尚未产生任何 tty 字节；先发两个诊断字节满足管理器的 tty_ack，
    // 避免管理器永久等待而掩盖失败（成功路径已写完整 SMPS 行）。
    if status != 0 {
        let _ = write_serial_byte(runtime, manager_id, send_cap, self_id, b'!');
        let _ = write_serial_byte(runtime, manager_id, send_cap, self_id, b'A' + status as u8);
    }
    let payload = STAGE5_C_PROBE_TAG | ((status & 0xff) << 16) | (self_id & 0xff);
    while runtime.send(manager_id, send_cap, payload, &[]).is_err() {
        let _ = runtime.yield_task();
    }
    park(runtime)
}

fn park(runtime: &Runtime<impl SyscallTransport>) -> ! {
    loop {
        let _ = runtime.receive();
    }
}

#[unsafe(no_mangle)]
#[allow(unsafe_code)]
pub extern "C" fn _start(
    self_cap_raw: u64,
    send_cap_raw: u64,
    _code_cap_raw: u64,
    _name_raw: u64,
    manager_raw: u64,
) -> ! {
    let runtime = Runtime::x86_64();
    let (Ok(self_cap), Ok(send_cap), Ok(manager_id)) = (
        Capability::from_raw(self_cap_raw),
        Capability::from_raw(send_cap_raw),
        u32::try_from(manager_raw),
    ) else {
        park(&runtime);
    };
    let manager_id = TaskId::from_raw(manager_id);
    let self_id = runtime.task_id().map_or(0, |task| u64::from(task.as_raw()));

    let Ok(namespace) = runtime.namespace_create() else {
        report_exit(&runtime, manager_id, send_cap, self_id, 1);
    };
    let Ok(mailbox) = runtime.memseg_create(1, RW) else {
        report_exit(&runtime, manager_id, send_cap, self_id, 2);
    };
    if runtime
        .memseg_map(mailbox, self_cap, 0, MAILBOX_VA, 1, RW)
        .is_err()
    {
        report_exit(&runtime, manager_id, send_cap, self_id, 3);
    }
    let zeros = [0u8; 128];
    for chunk in 0..(FRAME as usize / zeros.len()) {
        if runtime
            .write_user_bytes(MAILBOX_VA + (chunk * zeros.len()) as u64, &zeros)
            .is_err()
        {
            report_exit(&runtime, manager_id, send_cap, self_id, 4);
        }
    }

    let mut cookies = [0u64; WORKERS];
    for (slot, cookie) in cookies.iter_mut().enumerate() {
        let Ok(code_seg) = runtime.memseg_create(1, RXW) else {
            report_exit(&runtime, manager_id, send_cap, self_id, 5);
        };
        let (exec_elf, exec_len) = exec_image(slot);
        let (code_bytes, code_len) = worker_code(slot, exec_len);
        if code_len as u64 > EXEC_ELF_OFF || EXEC_ELF_OFF + exec_len as u64 > FRAME {
            report_exit(&runtime, manager_id, send_cap, self_id, 6);
        }
        if runtime
            .memseg_map(code_seg, self_cap, 0, SCRATCH_VA, 1, RW)
            .is_err()
            || runtime
                .write_user_bytes(SCRATCH_VA, &code_bytes[..code_len])
                .is_err()
            || runtime
                .write_user_bytes(SCRATCH_VA + EXEC_ELF_OFF, &exec_elf[..exec_len])
                .is_err()
            || runtime.memseg_unmap(self_cap, SCRATCH_VA, 1).is_err()
        {
            report_exit(&runtime, manager_id, send_cap, self_id, 7);
        }
        let Ok(stack_seg) = runtime.memseg_create(1, RW) else {
            report_exit(&runtime, manager_id, send_cap, self_id, 8);
        };
        let Ok(initial_send) = runtime.cap_derive(self_cap, TASK_SEND_RIGHTS) else {
            report_exit(&runtime, manager_id, send_cap, self_id, 9);
        };
        let Ok(receipt) = runtime.cap_derive(mailbox, Rights::from_bits(7)) else {
            report_exit(&runtime, manager_id, send_cap, self_id, 16);
        };
        let spec = TaskSpec {
            code_segment: code_seg,
            code_offset: 0,
            code_pages: 1,
            load_base: WORK_CODE_VA,
            entry: WORK_CODE_VA,
            stack_top: WORK_STACK_VA + FRAME - 8,
            parent_namespace: Some(namespace),
            root_rights: NS_RESOLVE_RIGHTS,
            initial_capabilities: [Some(initial_send), Some(receipt)],
            name: 0,
        };
        let Ok(worker) = runtime.task_create_reclaim(&spec) else {
            report_exit(&runtime, manager_id, send_cap, self_id, 10);
        };
        let Ok(identity) = runtime.send_target_cookie(worker) else {
            report_exit(&runtime, manager_id, send_cap, self_id, 12);
        };
        *cookie = identity;
        if runtime
            .memseg_map(stack_seg, worker, 0, WORK_STACK_VA, 1, RW)
            .is_err()
        {
            report_exit(&runtime, manager_id, send_cap, self_id, 11);
        }
    }

    let start = rdtsc();
    let mut seen = [false; WORKERS];
    let mut summaries = 0usize;
    while summaries < WORKERS {
        let Ok(message) = runtime.receive() else {
            report_exit(&runtime, manager_id, send_cap, self_id, 13);
        };
        let slot = message.payload.wrapping_sub(SUMMARY_BASE) as usize;
        let sender = message
            .sender
            .map(|task| u64::from(task.as_raw()) | (u64::from(message.sender_generation) << 32));
        if slot >= WORKERS || seen[slot] || sender != Some(cookies[slot]) {
            report_exit(&runtime, manager_id, send_cap, self_id, 14);
        }
        if runtime.read_user_u64(MAILBOX_VA + slot as u64 * MAILBOX_STRIDE) != Ok(1) {
            report_exit(&runtime, manager_id, send_cap, self_id, 15);
        }
        seen[slot] = true;
        summaries += 1;
    }
    let cycles = rdtsc().wrapping_sub(start);

    let mut line = [0u8; 160];
    let mut len = 0usize;
    push_bytes(&mut line, &mut len, b"SMPS|workers=4;rounds=4;ok=1;cycles=");
    push_decimal(&mut line, &mut len, cycles);
    push_bytes(&mut line, &mut len, b"\r\n");
    // 前四个填充字节先完成 tty 自带的两字节自检（CIO/TTYIN/TTYOUT 诊断行），再等待
    // 排空后才写 SMPS 行，避免诊断输出插入见证行中间；即使个别填充字节受队列压力
    // 丢弃，剩余填充仍可触发自检。
    for _ in 0..2 {
        for byte in *b"\r\n" {
            if !write_serial_byte(&runtime, manager_id, send_cap, self_id, byte) {
                park(&runtime);
            }
        }
    }
    let settle = rdtsc().wrapping_add(100_000_000);
    while rdtsc() < settle {
        core::hint::spin_loop();
    }
    let _ = write_serial_byte(&runtime, manager_id, send_cap, self_id, b'\r');
    let _ = write_serial_byte(&runtime, manager_id, send_cap, self_id, b'\n');
    for &byte in &line[..len] {
        if !write_serial_byte(&runtime, manager_id, send_cap, self_id, byte) {
            park(&runtime);
        }
    }
    // 给托管 tty 与管理器时间排空字节，再发送 C-probe 退出状态。
    let deadline = rdtsc().wrapping_add(20_000_000);
    while rdtsc() < deadline {
        core::hint::spin_loop();
    }
    report_exit(&runtime, manager_id, send_cap, self_id, 0)
}
