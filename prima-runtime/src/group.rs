//! DG-5-4b-3d：受管服务组的用户态调用。
//!
//! 组 Capability 的权利位由内核 `rights.rs` 定义；本模块只转发调用，不自行
//! 扩大权限。管理器创建组、把服务 Task Capability 加入组，并在监督者存在时
//! 把 `GroupDestroy` 派生副本交给它（G1-e）。

use crate::{Capability, Result, SyscallTransport, syscall, transport::Runtime};

impl<T: SyscallTransport> Runtime<T> {
    /// 创建受管组并返回调用者持有的根 Capability（`Derive|GroupJoin|GroupDestroy`）。
    pub fn group_create(&self) -> Result<Capability> {
        let raw = self.call(syscall::GROUP_CREATE, [0; 6])?;
        Capability::from_raw(raw)
    }

    /// 把 Task 加入组；内核同时要求组 `GroupJoin` 与成员 Task 的 `TaskDestroy`。
    pub fn group_join(&self, group: Capability, task: Capability) -> Result<()> {
        self.call_unit(
            syscall::GROUP_JOIN,
            [group.as_raw(), task.as_raw(), 0, 0, 0, 0],
        )
    }

    /// 销毁组并终止全部成员；预检失败时内核不终止任何成员。
    pub fn group_destroy(&self, group: Capability) -> Result<()> {
        self.call_unit(syscall::GROUP_DESTROY, [group.as_raw(), 0, 0, 0, 0, 0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Error, TransportError};
    use core::cell::Cell;

    struct Mock {
        number: Cell<u64>,
        args: Cell<[u64; 6]>,
        reply: u64,
    }

    impl SyscallTransport for Mock {
        fn invoke(&self, number: u64, args: [u64; 6]) -> core::result::Result<u64, TransportError> {
            self.number.set(number);
            self.args.set(args);
            Ok(self.reply)
        }
    }

    #[test]
    fn group_calls_forward_handles_and_decode_results() {
        let group = Capability::from_raw(0x2_0000_0001).unwrap();
        let task = Capability::from_raw(0x3_0000_0001).unwrap();

        let create = Mock {
            number: Cell::new(0),
            args: Cell::new([0; 6]),
            reply: group.as_raw(),
        };
        let runtime = Runtime::new(create);
        assert_eq!(runtime.group_create(), Ok(group));
        assert_eq!(runtime.into_transport().number.get(), syscall::GROUP_CREATE);

        let join = Mock {
            number: Cell::new(0),
            args: Cell::new([0; 6]),
            reply: 0,
        };
        let runtime = Runtime::new(join);
        assert_eq!(runtime.group_join(group, task), Ok(()));
        let transport = runtime.into_transport();
        assert_eq!(transport.number.get(), syscall::GROUP_JOIN);
        assert_eq!(
            transport.args.get(),
            [group.as_raw(), task.as_raw(), 0, 0, 0, 0]
        );

        let destroy = Mock {
            number: Cell::new(0),
            args: Cell::new([0; 6]),
            reply: 0,
        };
        let runtime = Runtime::new(destroy);
        assert_eq!(runtime.group_destroy(group), Ok(()));
        let transport = runtime.into_transport();
        assert_eq!(transport.number.get(), syscall::GROUP_DESTROY);
        assert_eq!(transport.args.get(), [group.as_raw(), 0, 0, 0, 0, 0]);
    }

    #[test]
    fn group_join_maps_kernel_denial() {
        let group = Capability::from_raw(0x2_0000_0001).unwrap();
        let task = Capability::from_raw(0x3_0000_0001).unwrap();
        let runtime = Runtime::new(Mock {
            number: Cell::new(0),
            args: Cell::new([0; 6]),
            reply: (-13i64) as u64,
        });
        assert_eq!(runtime.group_join(group, task), Err(Error::Denied));
    }
}
