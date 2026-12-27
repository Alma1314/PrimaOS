//! 用户态 syscall 传输抽象与首批 Runtime 调用。

use crate::{Error, Result, TransportError, capability::Capability, syscall};

/// 将 Runtime 调用递送到当前任务内核入口的适配器。
///
/// 实现负责遵循目标平台调用约定，并返回原始 `rax` 位模式。它不能授予 Capability；
/// 权限检查由内核完成。调用必须同步完成，不能在 `invoke` 返回后继续使用 syscall 参数中
/// 的用户缓冲区指针。该 trait 保持公开，便于目标平台适配和 host 侧协议模拟。
pub trait SyscallTransport {
    /// 以调用号和最多六个机器字参数发起一次内核调用。
    fn invoke(&self, number: u64, args: [u64; 6]) -> core::result::Result<u64, TransportError>;
}

/// 通过显式传入的传输适配器调用 Prima 内核服务。
pub struct Runtime<T> {
    transport: T,
}

impl<T: SyscallTransport> Runtime<T> {
    /// 创建 Runtime。此操作不取得或创建任何 Capability。
    pub const fn new(transport: T) -> Self {
        Self { transport }
    }

    /// 拿回底层传输适配器。
    pub fn into_transport(self) -> T {
        self.transport
    }

    pub(crate) fn call(&self, number: u64, args: [u64; 6]) -> Result<u64> {
        let raw = self
            .transport
            .invoke(number, args)
            .map_err(Error::Transport)?;
        syscall::decode(raw)
    }

    pub(crate) fn call_unit(&self, number: u64, args: [u64; 6]) -> Result<()> {
        match self.call(number, args)? {
            0 => Ok(()),
            _ => Err(Error::InvalidResponse),
        }
    }

    /// 返回当前内核单调时间值。单位由平台实现定义；当前 QEMU 原型使用 PIT tick。
    /// Feature-only R1 P6 diagnostic control (0x1F00); default builds omit.
    #[cfg(feature = "r1-p6-probe")]
    pub fn r1_p6_ctl(&self, command: u64, a0: u64, a1: u64, a2: u64, a3: u64) -> Result<u64> {
        self.call(0x1F00, [command, a0, a1, a2, a3, 0])
    }

    pub fn time_now(&self) -> Result<u64> {
        self.call(syscall::TIME_NOW, [0; 6])
    }

    /// 启用单 CPU 校准物理时钟及期限唤醒；不推进抽象 Timer。
    pub fn physical_time_enable(&self) -> Result<()> {
        self.call_unit(prima_abi::syscall::SYS_TIME_ENABLE, [0; 6])
    }

    /// 返回物理单调时钟的 100 Hz tick；先调用 `physical_time_enable`。
    pub fn physical_ticks(&self) -> Result<u64> {
        self.call(prima_abi::syscall::SYS_TIME_TICKS, [0; 6])
    }

    /// 等待物理绝对期限。信号中断返回 Interrupted，调用者决定是否续等。
    pub fn wait_physical_deadline(&self, deadline: u64) -> Result<()> {
        match self.call(
            prima_abi::syscall::SYS_TASK_WAIT_DEADLINE,
            [deadline, 0, 0, 0, 0, 0],
        )? {
            1 => Ok(()),
            _ => Err(Error::InvalidResponse),
        }
    }

    /// 创建一个 Timer，并返回调用者持有的 Timer Capability。
    pub fn timer_set(&self, deadline: u64) -> Result<Capability> {
        let raw = self.call(syscall::TIMER_SET, [deadline, 0, 0, 0, 0, 0])?;
        Capability::from_raw(raw)
    }

    /// 取消 Timer。`0` 表示已取消，`1` 表示已触发，`2` 表示此前已取消。
    pub fn timer_cancel(&self, timer: Capability) -> Result<TimerCancelOutcome> {
        match self.call(syscall::TIMER_CANCEL, [timer.as_raw(), 0, 0, 0, 0, 0])? {
            0 => Ok(TimerCancelOutcome::Cancelled),
            1 => Ok(TimerCancelOutcome::AlreadyFired),
            2 => Ok(TimerCancelOutcome::AlreadyCancelled),
            _ => Err(Error::InvalidResponse),
        }
    }

    /// 销毁 Timer 对象。成功后，该 Timer Capability 不再授权 Timer 操作。
    pub fn timer_destroy(&self, timer: Capability) -> Result<()> {
        self.call_unit(syscall::TIMER_DESTROY, [timer.as_raw(), 0, 0, 0, 0, 0])
    }

    /// 创建 Namespace，并返回新根 Capability。
    pub fn namespace_create(&self) -> Result<Capability> {
        let raw = self.call(syscall::NAMESPACE_CREATE, [0; 6])?;
        Capability::from_raw(raw)
    }

    /// 显式丢弃当前持有位置中的 Capability。
    ///
    /// Runtime 不实现 `Drop` 自动释放，因为 token 可能已移动到消息或 Namespace 中；
    /// 调用方必须按当前 Authority 位置显式决定何时释放。
    pub fn cap_drop(&self, capability: Capability) -> Result<()> {
        self.call_unit(syscall::CAP_DROP, [capability.as_raw(), 0, 0, 0, 0, 0])
    }

    /// 让出当前 Task。函数只在该 Task 再次运行并从调用点恢复后返回。
    pub fn yield_task(&self) -> Result<()> {
        self.call_unit(syscall::YIELD, [0; 6])
    }

    /// Hand the current CPU to a Ready peer authorized by a held TaskSend cap.
    /// Returns Again for a peer that cannot run here; legacy yield is unchanged.
    pub fn yield_to(&self, peer: Capability) -> Result<()> {
        self.call_unit(
            syscall::YIELD,
            [peer.as_raw(), prima_abi::syscall::YIELD_TO_MODE, 0, 0, 0, 0],
        )
    }

    /// 设置当前 Task 的 `%fs` 基址（M2/T-MUSL-02）。
    ///
    /// 基址必须是用户态低半区规范地址；切换任务时调度器恢复各任务自己的值。
    pub fn task_set_fs_base(&self, base: u64) -> Result<()> {
        self.call_unit(syscall::TASK_SET_FS_BASE, [base, 0, 0, 0, 0, 0])
    }

    /// 将不透明记录追加到已映射的共享页；计数最后写入，供读者判定完整前缀。
    pub fn trace_append_shared(&self, base: u64, words: [u64; 6]) -> Result<()> {
        let count = self.read_user_u64(base)? as usize;
        if count >= prima_abi::trace::SHARED_RECORDS {
            return Err(Error::InvalidInput);
        }
        let mut bytes = [0u8; prima_abi::trace::RECORD_BYTES];
        for (chunk, word) in bytes.as_chunks_mut::<8>().0.iter_mut().zip(words) {
            chunk.copy_from_slice(&word.to_le_bytes());
        }
        let address = base
            .checked_add(8 + (count * bytes.len()) as u64)
            .ok_or(Error::InvalidInput)?;
        self.write_user_bytes(address, &bytes)?;
        self.write_user_bytes(base, &((count + 1) as u64).to_le_bytes())
    }
}

/// `timer_cancel` 的状态结果；`AlreadyFired` 和 `AlreadyCancelled` 不是错误。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimerCancelOutcome {
    Cancelled,
    AlreadyFired,
    AlreadyCancelled,
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;
    struct YieldTransport(Cell<u8>);
    impl SyscallTransport for YieldTransport {
        fn invoke(&self, number: u64, args: [u64; 6]) -> core::result::Result<u64, TransportError> {
            assert_eq!(number, syscall::YIELD);
            let n = self.0.get();
            assert_eq!(
                args,
                if n == 0 {
                    [0; 6]
                } else {
                    [0x1_0000_0042, prima_abi::syscall::YIELD_TO_MODE, 0, 0, 0, 0]
                }
            );
            self.0.set(n + 1);
            Ok(0)
        }
    }
    #[test]
    fn directed_yield_is_opt_in_and_legacy_register_arguments_stay_zero() {
        let rt = Runtime::new(YieldTransport(Cell::new(0)));
        rt.yield_task().unwrap();
        rt.yield_to(Capability::from_raw(0x1_0000_0042).unwrap())
            .unwrap();
        assert_eq!(rt.into_transport().0.get(), 2);
    }
}
