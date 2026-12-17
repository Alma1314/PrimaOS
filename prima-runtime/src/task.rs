//! Task 生命周期操作。

use crate::{Capability, Result, Rights, SyscallTransport, syscall, transport::Runtime};

/// 内核分配的 Task ID；它用于寻址，不授予 Task 管理权限。
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(transparent)]
pub struct TaskId(u32);

impl TaskId {
    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }

    pub const fn as_raw(self) -> u32 {
        self.0
    }
}

/// 创建子 Task 所需的映像、入口、栈和初始 Authority。
#[derive(Clone, Copy, Debug)]
pub struct TaskSpec {
    pub code_segment: Capability,
    pub code_offset: u64,
    pub code_pages: u64,
    pub load_base: u64,
    pub entry: u64,
    pub stack_top: u64,
    pub parent_namespace: Option<Capability>,
    pub root_rights: Rights,
    pub initial_capabilities: [Option<Capability>; 2],
    /// SPEC-102：运行期指派给新 Task 的**服务名/身份令牌**，按值写入其初始帧 `rcx`（第 4 个入口
    /// 参数）。与内核 `TaskCreateRequest::name`（SPEC-101 的第 11 个 qword）对应。
    pub name: u64,
}

/// SPEC-102：`task_create` 请求块的字数。必须与内核 `syscall::TASK_CREATE_REQ_QWORDS` 一致
/// （SPEC-101 起为 11：第 11 个 qword 是 [`TaskSpec::name`]）。
pub const TASK_CREATE_WORDS: usize = 11;

// The native ABI requires this 88-byte request to stay within one 4 KiB page.
// A 128-byte alignment guarantees that for every stack placement.
#[repr(align(128))]
struct TaskCreateRequest([u64; TASK_CREATE_WORDS]);

/// 按内核 `TaskCreateRequest` 的固定顺序把 [`TaskSpec`] 编成请求块字数组。
fn task_create_words(spec: &TaskSpec) -> [u64; TASK_CREATE_WORDS] {
    [
        spec.code_segment.as_raw(),
        spec.code_offset,
        spec.code_pages,
        spec.load_base,
        spec.entry,
        spec.stack_top,
        spec.parent_namespace.map_or(0, Capability::as_raw),
        spec.root_rights.bits(),
        spec.initial_capabilities[0].map_or(0, Capability::as_raw),
        spec.initial_capabilities[1].map_or(0, Capability::as_raw),
        spec.name,
    ]
}

impl<T: SyscallTransport> Runtime<T> {
    /// 查询当前运行 Task 的 ID。
    pub fn task_id(&self) -> Result<TaskId> {
        let raw = self.call(syscall::TASK_ID, [0; 6])?;
        let id = u32::try_from(raw).map_err(|_| crate::Error::InvalidResponse)?;
        Ok(TaskId::from_raw(id))
    }

    /// Process leader identity; threads in one Process return the same ID.
    pub fn process_id(&self) -> Result<TaskId> {
        let raw = self.call(syscall::PROCESS_ID, [0; 6])?;
        Ok(TaskId::from_raw(
            u32::try_from(raw).map_err(|_| crate::Error::InvalidResponse)?,
        ))
    }

    pub fn parent_process_id(&self) -> Result<Option<TaskId>> {
        let raw = self.call(syscall::PROCESS_ID, [1, 0, 0, 0, 0, 0])?;
        let id = u32::try_from(raw).map_err(|_| crate::Error::InvalidResponse)?;
        Ok((id != 0).then_some(TaskId::from_raw(id)))
    }

    /// Read a live Task incarnation cookie (generation in the high 32 bits).
    pub fn task_cookie(&self, task: TaskId) -> Result<u64> {
        self.call(syscall::TASK_INFO, [1, task.as_raw() as u64, 0, 0, 0, 0])
    }
    pub fn task_process_cookie(&self, task: TaskId) -> Result<u64> {
        self.call(syscall::TASK_INFO, [2, task.as_raw() as u64, 0, 0, 0, 0])
    }
    pub fn task_parent_cookie(&self, task: TaskId) -> Result<u64> {
        self.call(syscall::TASK_INFO, [3, task.as_raw() as u64, 0, 0, 0, 0])
    }
    /// 内核能力空间（资源域）id；同一 Process 的线程返回同一值。
    /// 仅用于服务侧配额归属，不是授权凭据。
    pub fn task_space(&self, task: TaskId) -> Result<u32> {
        u32::try_from(self.call(syscall::TASK_INFO, [9, task.as_raw() as u64, 0, 0, 0, 0])?)
            .map_err(|_| crate::Error::InvalidResponse)
    }

    pub fn task_prepared(&self, task: TaskId) -> Result<bool> {
        match self.call(syscall::TASK_INFO, [6, task.as_raw() as u64, 0, 0, 0, 0])? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(crate::Error::InvalidResponse),
        }
    }
    pub fn send_target_cookie(&self, cap: Capability) -> Result<u64> {
        self.call(syscall::TASK_INFO, [4, cap.as_raw(), 0, 0, 0, 0])
    }
    pub fn self_capability(&self) -> Result<Capability> {
        Capability::from_raw(self.call(syscall::TASK_INFO, [5, 0, 0, 0, 0, 0])?)
    }

    pub fn root_namespace(&self) -> Result<Capability> {
        Capability::from_raw(self.call(syscall::TASK_INFO, [8, 0, 0, 0, 0, 0])?)
    }

    /// Construct an unpublished Task. It cannot run until task_start commits.
    pub fn task_create_held(&self, spec: &TaskSpec) -> Result<Capability> {
        if spec.initial_capabilities != [None; 2] {
            return Err(crate::Error::InvalidInput);
        }
        let words = TaskCreateRequest(task_create_words(spec));
        Capability::from_raw(self.call(
            prima_abi::syscall::SYS_TASK_CREATE_HELD,
            [words.0.as_ptr() as u64, 0, 0, 0, 0, 0],
        )?)
    }

    /// Build a private ELF image from this service's memory. The target remains
    /// held on both success and failure; argv/env pointers must address C strings.
    pub fn task_load_image(
        &self,
        task: Capability,
        image: &[u8],
        argv: &[u64],
        env: &[u64],
    ) -> Result<()> {
        let descriptor = [
            image.as_ptr() as u64,
            image.len() as u64,
            argv.as_ptr() as u64,
            argv.len() as u64,
            env.as_ptr() as u64,
            env.len() as u64,
        ];
        self.call_unit(
            prima_abi::syscall::SYS_TASK_LOAD_IMAGE,
            [task.as_raw(), descriptor.as_ptr() as u64, 0, 0, 0, 0],
        )
    }

    /// Start a held native Task without a Gate.
    pub fn task_start_native(&self, task: Capability) -> Result<()> {
        self.call_unit(
            prima_abi::syscall::SYS_TASK_START,
            [task.as_raw(), 0, 0, 0, 0, 0],
        )
    }

    /// Install a Gate before publishing a held Task as Ready. None creates a
    /// new Gate; Some(gate) joins this service's existing Gate.
    pub fn task_start_gated(
        &self,
        task: Capability,
        gate: Option<Capability>,
        orphan: u64,
    ) -> Result<Capability> {
        Capability::from_raw(self.call(
            prima_abi::syscall::SYS_TASK_START,
            [
                task.as_raw(),
                gate.map_or(0, Capability::as_raw),
                orphan,
                1,
                0,
                0,
            ],
        )?)
    }

    pub fn task_set_tls(&self, task: Capability, base: u64) -> Result<()> {
        self.call_unit(
            prima_abi::syscall::SYS_TASK_SET_TLS,
            [task.as_raw(), base, 0, 0, 0, 0],
        )
    }

    /// 创建 Task，返回管理该 Task 的 Capability。
    ///
    /// 成功时 `initial_capabilities` 中的 token 转移给新 Task；调用失败时不发生部分转移。
    pub fn task_create(&self, spec: &TaskSpec) -> Result<Capability> {
        let words = TaskCreateRequest(task_create_words(spec));
        let raw = self.call(
            syscall::TASK_CREATE,
            [words.0.as_ptr() as usize as u64, 0, 0, 0, 0, 0],
        )?;
        Capability::from_raw(raw)
    }

    /// DG-5-4e：与 [`Self::task_create`] 相同，但正常 id 用尽时允许回收 Dead Task 槽。
    pub fn task_create_reclaim(&self, spec: &TaskSpec) -> Result<Capability> {
        let words = TaskCreateRequest(task_create_words(spec));
        let raw = self.call(
            syscall::TASK_CREATE_RECLAIM,
            [words.0.as_ptr() as usize as u64, 0, 0, 0, 0, 0],
        )?;
        Capability::from_raw(raw)
    }

    /// Terminate all threads in the Process named by its leader capability.
    pub fn process_terminate(&self, leader: Capability, status: u8) -> Result<()> {
        self.call_unit(
            syscall::PROCESS_TERMINATE,
            [leader.as_raw(), status as u64, 0, 0, 0, 0],
        )
    }

    /// 销毁持有 Capability 所指向的 Task。
    pub fn task_destroy(&self, task: Capability) -> Result<()> {
        self.call_unit(syscall::TASK_DESTROY, [task.as_raw(), 0, 0, 0, 0, 0])
    }
}

#[cfg(test)]
mod tests {
    use super::{TASK_CREATE_WORDS, TaskSpec, task_create_words};
    use crate::{Capability, Rights};

    #[test]
    fn task_create_request_carries_name_as_the_last_word() {
        let spec = TaskSpec {
            code_segment: Capability::from_raw(0x0000_0001_0000_002d).unwrap(),
            code_offset: 3,
            code_pages: 2,
            load_base: 0x1000,
            entry: 0x1234,
            stack_top: 0x9000,
            parent_namespace: None,
            root_rights: Rights::from_bits(0),
            initial_capabilities: [None, None],
            name: 0x0000_0000_6174_6562, // "beta"
        };
        let words = task_create_words(&spec);
        // 块长必须与内核 `TASK_CREATE_REQ_QWORDS` 一致（SPEC-102 修越界缺口）。
        assert_eq!(words.len(), TASK_CREATE_WORDS);
        assert_eq!(words.len(), 11);
        // 第 11 个 word 必须是 `name`（SPEC-101 起内核在此读名字）。
        assert_eq!(words[10], 0x0000_0000_6174_6562);
        // 相邻字段不得错位。
        assert_eq!(words[1], 3);
        assert_eq!(words[2], 2);
        assert_eq!(words[5], 0x9000);
        assert_eq!(words[9], 0);

        struct CheckBounds;
        impl crate::SyscallTransport for CheckBounds {
            fn invoke(
                &self,
                _: u64,
                args: [u64; 6],
            ) -> core::result::Result<u64, crate::TransportError> {
                assert_eq!(args[0] % 128, 0);
                assert!(args[0] % 4096 + (TASK_CREATE_WORDS * 8) as u64 <= 4096);
                Ok(0x0000_0001_0000_0001)
            }
        }
        let runtime = crate::Runtime::new(CheckBounds);
        runtime.task_create(&spec).unwrap();
        runtime.task_create_held(&spec).unwrap();
    }
}
