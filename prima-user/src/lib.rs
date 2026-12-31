#![no_std]
#![forbid(unsafe_code)]

//! 原生服务的可 host 验证逻辑；ring3 入口与 I/O 留在各二进制中。
#[cfg(feature = "disk-store")]
pub mod disk_service;
#[cfg(feature = "disk-test")]
pub mod disk_witness;
pub mod staging;
pub mod startup;

pub mod calendar;
pub mod console;
pub mod file_ops;
pub mod network;
pub mod proxy;
pub mod sessions;

pub mod domain_probe;

/// 7-G / 7-F：驱动任务在途 I/O 死亡后的停止、DMA 失效与迟到完成拒绝（driver-death）。
#[cfg(any(test, feature = "driver-death"))]
pub mod driver_recovery;

#[cfg(any(
    test,
    feature = "service-group",
    feature = "service-supervisor",
    feature = "driver-death"
))]
pub mod supervision {
    //! 监督者与管理器重启的纯策略状态机（DG-5-4c，host 片）。
    //!
    //! 只在测试（提供 host 证据）或 `service-group` feature（管理器接线）下编译；默认
    //! 镜像不包含本模块的任何代码，因此既有启动事件逐字节不变。真实监督 Task 的
    //! 内核启动接线不在本片。
    //!
    //! 监督者本身应是内核启动时创建的独立最小任务（DG-5-4b-1）；本模块只冻结与
    //! 内核实机制无关的决策部分：观测管理器死亡（显式通知或周期心跳检查）、在既有
    //! [`RestartPolicy`] 预算下决定重启/放弃、重启前要求销毁旧受管组、发布新管理器
    //! epoch，并在预算耗尽或任一步失败时进入有界的显式降级。调用方负责实际创建/销毁
    //! Task 与组，并把每一步结果回灌；内核不承载重启策略。
    //!
    //! 段所有权迁移、真实监督任务启动、Store 重启与客户端重连不在本片。

    use prima_runtime::recovery::{GiveUpReason, RestartDecision, RestartPolicy, Supervisor};

    /// 单个受管组可跟踪的成员上限（仅 host 记账；内核组容量独立）。
    pub const MAX_MANAGED_MEMBERS: usize = 32;

    /// 周期检查的默认存活期限（毫秒）。管理器在期限内无心跳即视为死亡。
    pub const DEFAULT_LIVENESS_TIMEOUT_MS: u64 = 1_000;

    /// 初始管理器实例 epoch。
    pub const INITIAL_EPOCH: u32 = 1;

    /// 管理器死亡的观测来源。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum DeathSignal {
        /// 显式死亡通知。
        Notified,
        /// 周期检查发现心跳超时。
        PollTimeout,
    }

    /// 停止自动重启的原因。预算原因沿用 DG-5-4a 的 [`GiveUpReason`]；销毁失败
    /// 是监督顺序中的确定错误，也必须停止而不是假定组已清空。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum StopReason {
        RestartsExhausted,
        DeadlineExceeded,
        EpochExhausted,
        /// 旧受管组销毁失败；成员快照保留，不再自动重启。
        GroupDestroyFailed,
        /// 状态机收到不可能的输入（内部不变量；不静默继续）。
        UnexpectedState,
    }

    /// 监督者要求调用方执行的动作或到达的终态。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum SupervisorEvent {
        /// 管理器已死亡；先销毁旧受管组，确认成功后再重启或停止。
        DestroyGroup { epoch: u32 },
        /// 旧组已清空；在 `delay_ms` 后创建新管理器并发布 `epoch`。
        SpawnManager { epoch: u32, delay_ms: u32 },
        /// 不再自动重启；显式降级。
        Stopped { reason: StopReason },
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Phase {
        /// 管理器存活（可能尚未完成就绪）。
        Running,
        /// 管理器已死亡，旧组销毁待确认。
        Destroying,
        /// 旧组已清空，等待调用方创建新管理器。
        AwaitingSpawn,
        /// 已放弃自动重启。
        Stopped,
    }

    /// 管理器监督者的预算与状态。
    ///
    /// 预算复用 [`Supervisor`]（5 次/10 ms 起/10 s），本类型只增加“先销毁组、再
    /// 发布新 epoch”的顺序、成员记账与旧 epoch 失效判定。就绪（完成服务重建与
    /// 名字发布）才视为成功并清零预算；仅创建成功不算，避免“启动即崩溃”的无限
    /// 循环。
    #[derive(Clone, Copy, Debug)]
    pub struct ManagerSupervisor {
        budget: Supervisor,
        phase: Phase,
        epoch: u32,
        members: [u64; MAX_MANAGED_MEMBERS],
        member_count: usize,
        liveness_timeout_ms: u64,
        last_heartbeat_ms: u64,
        next_epoch: u32,
        next_delay_ms: u32,
        stop: Option<StopReason>,
        /// DG-5 驱动任务实例监督（独立于管理器预算的按槽状态机）。
        drivers: DriverSupervisor,
    }

    impl ManagerSupervisor {
        /// 默认策略与初始 epoch 1。
        pub const fn new() -> Self {
            Self::with_policy(
                RestartPolicy::defaults(),
                INITIAL_EPOCH,
                DEFAULT_LIVENESS_TIMEOUT_MS,
            )
        }

        pub const fn with_policy(
            policy: RestartPolicy,
            initial_epoch: u32,
            liveness_timeout_ms: u64,
        ) -> Self {
            Self {
                budget: Supervisor::new(policy, initial_epoch),
                phase: Phase::Running,
                epoch: initial_epoch,
                members: [0; MAX_MANAGED_MEMBERS],
                member_count: 0,
                liveness_timeout_ms,
                last_heartbeat_ms: 0,
                next_epoch: initial_epoch,
                next_delay_ms: 0,
                stop: None,
                drivers: DriverSupervisor::new(),
            }
        }

        /// 驱动任务实例监督状态（独立槽位、预算、确认门控与审计）。
        pub const fn drivers(&self) -> &DriverSupervisor {
            &self.drivers
        }

        /// 可变访问供管理器/监督者接线回灌观测（死亡、确认、绑定、就绪）。
        pub fn drivers_mut(&mut self) -> &mut DriverSupervisor {
            &mut self.drivers
        }

        /// 携带 `manager_epoch` 的驱动操作是否仍被接受：管理器必须存活且 epoch
        /// 匹配，并且驱动实例的 epoch 与完整 Task cookie 均匹配当前绑定。
        pub fn accepts_driver_operation(
            &self,
            manager_epoch: u32,
            slot: usize,
            epoch: u32,
            cookie: u64,
        ) -> bool {
            self.accepts(manager_epoch) && self.drivers.accepts_request(slot, epoch, cookie)
        }

        /// 当前已发布的管理器 epoch。
        pub const fn epoch(&self) -> u32 {
            self.epoch
        }

        pub const fn member_count(&self) -> usize {
            self.member_count
        }

        pub fn has_member(&self, id: u64) -> bool {
            self.members[..self.member_count].contains(&id)
        }

        /// 是否有存活且已发布的管理器实例。
        pub fn is_running(&self) -> bool {
            matches!(self.phase, Phase::Running)
        }

        pub fn stop_reason(&self) -> Option<StopReason> {
            self.stop
        }

        /// 本轮连续重启次数（就绪后清零）。
        pub fn restarts(&self) -> u32 {
            self.budget.restarts()
        }

        /// 携带 `epoch` 的旧管理器/旧服务句柄是否仍对应当前存活实例。
        /// 管理器一旦死亡或重启，旧 epoch 立即失效。
        pub fn accepts(&self, epoch: u32) -> bool {
            matches!(self.phase, Phase::Running) && epoch == self.epoch
        }

        /// 记录管理器创建（并入组）的服务。仅在管理器存活时可加入。
        pub fn add_member(&mut self, id: u64) -> bool {
            if id == 0
                || !matches!(self.phase, Phase::Running)
                || self.has_member(id)
                || self.member_count == MAX_MANAGED_MEMBERS
            {
                return false;
            }
            self.members[self.member_count] = id;
            self.member_count += 1;
            true
        }

        /// 记录管理器终止（已离开内核组）的服务，移除 host 记账。
        pub fn remove_member(&mut self, id: u64) -> bool {
            let Some(index) = self.members[..self.member_count]
                .iter()
                .position(|member| *member == id)
            else {
                return false;
            };
            self.member_count -= 1;
            self.members[index] = self.members[self.member_count];
            self.members[self.member_count] = 0;
            true
        }

        /// 周期检查存活。仅在管理器存活时刷新；死亡后忽略迟到心跳。
        pub fn heartbeat(&mut self, now_ms: u64) {
            if matches!(self.phase, Phase::Running) {
                self.last_heartbeat_ms = now_ms;
            }
        }

        /// 周期检查：存活期限内无心跳即合成一次超时死亡事件。
        pub fn poll(&mut self, now_ms: u64) -> Option<SupervisorEvent> {
            if !matches!(self.phase, Phase::Running)
                || now_ms.saturating_sub(self.last_heartbeat_ms) < self.liveness_timeout_ms
            {
                return None;
            }
            self.on_manager_death(self.epoch, now_ms, DeathSignal::PollTimeout)
        }

        /// 观测到当前管理器死亡。携带旧 epoch 的迟到通知被忽略。
        ///
        /// 返回首个动作 `DestroyGroup`：重启候选与退避在此刻由预算决定，但只有
        /// 旧组确认清空后才会发布新 epoch（`on_group_destroyed`）。放弃预算时同样
        /// 先清空组，再以 `Stopped` 收尾，避免遗留受管组件。
        pub fn on_manager_death(
            &mut self,
            epoch: u32,
            now_ms: u64,
            _signal: DeathSignal,
        ) -> Option<SupervisorEvent> {
            if !matches!(self.phase, Phase::Running) || epoch != self.epoch {
                return None;
            }
            self.phase = Phase::Destroying;
            // 管理器死亡立即阻止所有旧驱动实例的提交/接收；停止与 DMA 失效确认
            // 仍需显式到达后才允许新实例绑定（不假设组销毁等于设备已停止）。
            self.drivers.on_manager_death(now_ms);
            match self.budget.on_failure(now_ms) {
                RestartDecision::Restart { epoch, delay_ms } => {
                    self.next_epoch = epoch;
                    self.next_delay_ms = delay_ms;
                }
                RestartDecision::GiveUp(reason) => {
                    self.stop = Some(map_give_up(reason));
                }
            }
            Some(SupervisorEvent::DestroyGroup { epoch: self.epoch })
        }

        /// 旧受管组销毁结果。成功则清空成员并给出下一动作；失败则保留成员快照、
        /// 停止自动重启，绝不假定组已清空。
        pub fn on_group_destroyed(&mut self, destroyed: bool) -> Option<SupervisorEvent> {
            if !matches!(self.phase, Phase::Destroying) {
                return None;
            }
            if !destroyed {
                self.phase = Phase::Stopped;
                self.stop = Some(StopReason::GroupDestroyFailed);
                return Some(SupervisorEvent::Stopped {
                    reason: StopReason::GroupDestroyFailed,
                });
            }
            self.members = [0; MAX_MANAGED_MEMBERS];
            self.member_count = 0;
            if let Some(reason) = self.stop {
                self.phase = Phase::Stopped;
                return Some(SupervisorEvent::Stopped { reason });
            }
            self.phase = Phase::AwaitingSpawn;
            Some(SupervisorEvent::SpawnManager {
                epoch: self.next_epoch,
                delay_ms: self.next_delay_ms,
            })
        }

        /// 新管理器 Task 已按 `epoch` 创建。此时尚未就绪，不重置预算。
        pub fn on_manager_spawned(&mut self, epoch: u32, now_ms: u64) -> bool {
            if !matches!(self.phase, Phase::AwaitingSpawn) || epoch != self.next_epoch {
                return false;
            }
            self.phase = Phase::Running;
            self.epoch = epoch;
            self.last_heartbeat_ms = now_ms;
            true
        }

        /// 新管理器完成服务重建与名字发布：视为成功启动，清零连续失败与期限。
        pub fn on_manager_ready(&mut self, epoch: u32, now_ms: u64) -> bool {
            if !matches!(self.phase, Phase::Running) || epoch != self.epoch {
                return false;
            }
            self.budget.on_success(epoch);
            self.last_heartbeat_ms = now_ms;
            true
        }

        /// 新管理器 Task 创建失败：按连续失败继续预算，不发布任何绑定。
        pub fn on_spawn_failed(&mut self, now_ms: u64) -> Option<SupervisorEvent> {
            if !matches!(self.phase, Phase::AwaitingSpawn) {
                return None;
            }
            match self.budget.on_failure(now_ms) {
                RestartDecision::Restart { epoch, delay_ms } => {
                    self.next_epoch = epoch;
                    self.next_delay_ms = delay_ms;
                    Some(SupervisorEvent::SpawnManager { epoch, delay_ms })
                }
                RestartDecision::GiveUp(reason) => {
                    let reason = map_give_up(reason);
                    self.stop = Some(reason);
                    self.phase = Phase::Stopped;
                    Some(SupervisorEvent::Stopped { reason })
                }
            }
        }
    }

    impl Default for ManagerSupervisor {
        fn default() -> Self {
            Self::new()
        }
    }

    /// 监督者执行宿主：把纯策略事件映射到真实机制。
    ///
    /// guest 适配器（未来的 `prima-supervisor` 入口，boot 接线由 lead 落地）用
    /// `Runtime` 的公开调用实现：`task_cookie` 轮询或 wait-destroy 判活、
    /// `group_destroy` 销毁旧组、`task_create` 发布新管理器。host 测试用脚本化
    /// mock，证明“死亡→销毁→重启→新 epoch”的完整驱动顺序。
    pub trait SupervisorHost {
        /// 当前已发布的管理器实例是否仍存活。
        fn manager_alive(&mut self) -> bool;
        /// 新管理器是否已完成服务重建与名字发布（就绪点，清零预算）。
        fn manager_ready(&mut self) -> bool;
        /// 销毁旧受管组；只有全部成员终止才返回 `true`。
        fn destroy_group(&mut self) -> bool;
        /// 以 `epoch` 创建新管理器 Task；创建成功返回 `true`。
        fn spawn_manager(&mut self, epoch: u32) -> bool;
    }

    /// 单次推进的观察结果。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum SupervisorTick {
        /// 管理器存活（`epoch` 为当前实例）。
        Running { epoch: u32 },
        /// 旧组已销毁；等待在 `delay_ms` 后退避创建 `epoch` 实例。
        Restarting { epoch: u32, delay_ms: u32 },
        /// 本次推进成功创建了 `epoch` 实例。
        Restarted { epoch: u32, delay_ms: u32 },
        /// 不再自动重启；显式降级。
        Stopped { reason: StopReason },
    }

    /// 监督循环：把 [`ManagerSupervisor`] 的决策落到 [`SupervisorHost`]。
    ///
    /// 每次 [`SupervisorLoop::tick`] 至多执行一个宿主动作：死亡时一次组销毁，或一次
    /// 重启尝试。调用方按实际单调毫秒推进；退避等待由调用方在两次 `tick` 之间完成。
    #[derive(Clone, Copy, Debug)]
    pub struct SupervisorLoop<H: SupervisorHost> {
        host: H,
        model: ManagerSupervisor,
        /// 组已清空、待创建的 `(epoch, delay_ms)`。
        pending: Option<(u32, u32)>,
    }

    impl<H: SupervisorHost> SupervisorLoop<H> {
        pub const fn new(host: H) -> Self {
            Self {
                host,
                model: ManagerSupervisor::new(),
                pending: None,
            }
        }

        pub const fn with_model(host: H, model: ManagerSupervisor) -> Self {
            Self {
                host,
                model,
                pending: None,
            }
        }

        pub const fn model(&self) -> &ManagerSupervisor {
            &self.model
        }

        /// 管理器侧记账：把创建/终止的服务接入同一实例。
        pub const fn model_mut(&mut self) -> &mut ManagerSupervisor {
            &mut self.model
        }

        pub const fn host(&self) -> &H {
            &self.host
        }

        pub fn host_mut(&mut self) -> &mut H {
            &mut self.host
        }

        /// 推进一次监督。`now_ms` 必须是调用方提供的单调毫秒。
        pub fn tick(&mut self, now_ms: u64) -> SupervisorTick {
            if self.model.is_running() {
                if self.host.manager_alive() {
                    self.model.heartbeat(now_ms);
                    let epoch = self.model.epoch();
                    if self.host.manager_ready() {
                        let _ = self.model.on_manager_ready(epoch, now_ms);
                    }
                    return SupervisorTick::Running { epoch };
                }
                let epoch = self.model.epoch();
                let Some(event) = self
                    .model
                    .on_manager_death(epoch, now_ms, DeathSignal::Notified)
                else {
                    return self.stopped();
                };
                return self.execute(event);
            }
            if let Some((epoch, delay_ms)) = self.pending {
                if self.host.spawn_manager(epoch) {
                    if self.model.on_manager_spawned(epoch, now_ms) {
                        self.pending = None;
                        return SupervisorTick::Restarted { epoch, delay_ms };
                    }
                    self.pending = None;
                    return self.stopped();
                }
                match self.model.on_spawn_failed(now_ms) {
                    Some(SupervisorEvent::SpawnManager { epoch, delay_ms }) => {
                        self.pending = Some((epoch, delay_ms));
                        return SupervisorTick::Restarting { epoch, delay_ms };
                    }
                    Some(SupervisorEvent::Stopped { reason }) => {
                        self.pending = None;
                        return SupervisorTick::Stopped { reason };
                    }
                    _ => {
                        self.pending = None;
                        return self.stopped();
                    }
                }
            }
            self.stopped()
        }

        fn execute(&mut self, event: SupervisorEvent) -> SupervisorTick {
            match event {
                SupervisorEvent::DestroyGroup { .. } => {
                    let destroyed = self.host.destroy_group();
                    match self.model.on_group_destroyed(destroyed) {
                        Some(SupervisorEvent::SpawnManager { epoch, delay_ms }) => {
                            self.pending = Some((epoch, delay_ms));
                            SupervisorTick::Restarting { epoch, delay_ms }
                        }
                        Some(SupervisorEvent::Stopped { reason }) => {
                            self.pending = None;
                            SupervisorTick::Stopped { reason }
                        }
                        _ => self.stopped(),
                    }
                }
                // 死亡事件是唯一进入执行阶段的入口；其余事件在此视为不变量破坏。
                SupervisorEvent::SpawnManager { .. } | SupervisorEvent::Stopped { .. } => {
                    self.pending = None;
                    SupervisorTick::Stopped {
                        reason: StopReason::UnexpectedState,
                    }
                }
            }
        }

        fn stopped(&self) -> SupervisorTick {
            SupervisorTick::Stopped {
                reason: self
                    .model
                    .stop_reason()
                    .unwrap_or(StopReason::UnexpectedState),
            }
        }
    }

    /// DG-5 驱动任务实例监督：可独立跟踪的驱动槽位上限（host 记账；真实服务表
    /// 与内核组容量独立）。
    pub const MAX_DRIVER_SLOTS: usize = 4;

    /// R6：跨核撤销可跟踪的 CPU 上限（2/4 vCPU 联合矩阵）。
    pub const MAX_DRIVER_CPUS: usize = 4;

    /// 驱动监督审计记录上限。满后新转移 fail-closed（返回 `AuditFull`），不静默
    /// 丢弃历史；默认 5 次预算的完整循环约 41 条，留有余量。
    pub const MAX_DRIVER_AUDIT: usize = 64;

    /// 停止/DMA 失效确认的默认期限（毫秒）：超时进入隔离态，保留资源与待结算记录。
    pub const DEFAULT_SETTLE_TIMEOUT_MS: u64 = 1_000;

    /// 单个驱动实例生命周期的阶段。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum DriverPhase {
        /// 尚无实例绑定。
        Unbound,
        /// 当前实例存活并可提交/接收请求。
        Running,
        /// 实例已死亡或随管理器死亡被阻止；等待设备停止与 DMA 域失效确认。
        Quiescing,
        /// 确认超时：资源保留隔离、待结算记录可追踪；迟到确认仍可完成结算。
        Isolated,
        /// 停止与失效均已确认、资源可复用；等待新 epoch 实例绑定。
        AwaitingBind,
        /// 预算耗尽或不可恢复错误：有界停止，不再自动绑定。
        Stopped,
    }

    /// 拒绝一次驱动操作的原因（映射到显式客户端结局，见 [`DriverRefusal::outcome`]）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum DriverRefusal {
        InvalidSlot,
        Unbound,
        StaleEpoch,
        StaleCookie,
        Dead,
        Quiescing,
        Isolated,
        BindNotReady,
        RevocationPending,
        /// 跨核撤销的目标 CPU 不在本次撤销目标集合内。
        InvalidCpuTarget,
        /// 新实例复用旧实例的完整 cookie（同 id 同代次）；必须拒绝。
        DuplicateInstance,
        Stopped,
        /// 审计容量已满；fail-closed。
        AuditFull,
    }

    /// 客户端可观察的显式结局；绝不把拒绝当作静默成功。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum DriverOutcome {
        /// 请求被当前实例接受/完成。
        Served,
        /// 尚无可用实例，可在一段有界期限内重试。
        Retry,
        /// 副作用是否发生无法判定（按协议返回 Unknown）。
        Unknown,
        /// 确定失败，不得重放旧请求。
        Failed,
    }

    impl DriverRefusal {
        pub const fn outcome(self) -> DriverOutcome {
            match self {
                DriverRefusal::Quiescing | DriverRefusal::Isolated => DriverOutcome::Unknown,
                DriverRefusal::BindNotReady => DriverOutcome::Retry,
                DriverRefusal::InvalidSlot
                | DriverRefusal::Unbound
                | DriverRefusal::StaleEpoch
                | DriverRefusal::StaleCookie
                | DriverRefusal::Dead
                | DriverRefusal::RevocationPending
                | DriverRefusal::InvalidCpuTarget
                | DriverRefusal::DuplicateInstance
                | DriverRefusal::Stopped
                | DriverRefusal::AuditFull => DriverOutcome::Failed,
            }
        }
    }

    /// 驱动监督停止原因；预算原因沿用 DG-5-4a 的三类，审计满为确定错误。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum DriverStopReason {
        TakeoverFailed,
        RestartsExhausted,
        DeadlineExceeded,
        EpochExhausted,
        AuditFull,
    }

    /// 监督者要求调用方执行的动作或终态。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum DriverEvent {
        /// 旧实例已被阻止；调用方须停止设备并确认 DMA 域失效。
        Quiesce { slot: u8, epoch: u32 },
        /// 停止与失效均已确认；在 `delay_ms` 后绑定 `epoch` 新实例。
        Bind { slot: u8, epoch: u32, delay_ms: u32 },
        /// 确认超时：资源保留隔离，记录待结算；不得复用或绑定。
        Isolated { slot: u8, epoch: u32 },
        /// 有界停止：不再自动绑定，审计已记录原因。
        Stopped { slot: u8, reason: DriverStopReason },
    }

    /// 驱动监督审计条目（不含 cookie 以控制体积；身份由 slot+epoch 与状态机核对）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum DriverAuditKind {
        Bound,
        /// 接管探针结束（不代表服务可用、不清零预算）。
        Ready,
        /// 外部客户端经当前服务 epoch 完成新请求（ServiceReady，预算清零点）。
        ServiceReady,
        DeathDetected,
        ManagerDeathBlocked,
        DeviceStopped,
        DmaInvalidated,
        ResourcesReusable,
        BindRefused,
        RequestRefused,
        CompletionRefused,
        RevocationStarted,
        RevocationConfirmed,
        IsolationTimeout,
        TakeoverFailed,
        RestartScheduled,
        Stopped,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct DriverAudit {
        pub kind: DriverAuditKind,
        pub slot: u8,
        pub epoch: u32,
    }

    impl DriverAudit {
        const EMPTY: Self = Self {
            kind: DriverAuditKind::Bound,
            slot: 0,
            epoch: 0,
        };
    }

    /// R6：跨核撤销的每 CPU 目标与确认集合（2/4 vCPU 联合矩阵）。
    ///
    /// 目标集合初始为 CPU 0..`cpus`；每个目标 CPU 必须单独确认，重复确认幂等且
    /// 不增加计数，非目标/越界 CPU 被拒绝。全部目标确认前 `reuse_allowed()` 为假，
    /// 调用方不得复用旧映射/页或恢复旧权限。
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct CpuRevocationTargets {
        target_mask: u8,
        confirmed_mask: u8,
        acks: [u8; MAX_DRIVER_CPUS],
    }

    impl CpuRevocationTargets {
        pub fn new(cpus: u8) -> Option<Self> {
            if cpus == 0 || cpus as usize > MAX_DRIVER_CPUS {
                return None;
            }
            Some(Self {
                target_mask: ((1u16 << cpus) - 1) as u8,
                confirmed_mask: 0,
                acks: [0; MAX_DRIVER_CPUS],
            })
        }

        pub const fn target_mask(self) -> u8 {
            self.target_mask
        }

        pub const fn confirmed_mask(self) -> u8 {
            self.confirmed_mask
        }

        pub const fn pending_mask(self) -> u8 {
            self.target_mask & !self.confirmed_mask
        }

        pub const fn all_confirmed(self) -> bool {
            self.confirmed_mask == self.target_mask
        }

        pub const fn reuse_allowed(self) -> bool {
            self.all_confirmed()
        }

        pub const fn targets_cpu(self, cpu: u8) -> bool {
            (cpu as usize) < MAX_DRIVER_CPUS && (self.target_mask & (1u8 << cpu)) != 0
        }

        pub const fn acks(self, cpu: usize) -> u8 {
            if cpu < MAX_DRIVER_CPUS {
                self.acks[cpu]
            } else {
                0
            }
        }

        /// 记录一个目标 CPU 的失效确认；非目标/越界或重复确认返回 false 且
        /// 不改变确认集合或计数。
        pub fn confirm(&mut self, cpu: u8) -> bool {
            let index = cpu as usize;
            if index >= MAX_DRIVER_CPUS
                || (self.target_mask & (1u8 << index)) == 0
                || (self.confirmed_mask & (1u8 << index)) != 0
            {
                return false;
            }
            self.confirmed_mask |= 1u8 << index;
            self.acks[index] = self.acks[index].saturating_add(1);
            true
        }
    }

    #[derive(Clone, Copy, Debug)]
    struct DriverSlot {
        phase: DriverPhase,
        /// 最近一次绑定（或正在退场的当前）实例的完整 Task cookie。
        cookie: u64,
        epoch: u32,
        /// 上一代已退休实例（供旧句柄/会话/代次核对与同 cookie 重绑定拒绝）。
        retired_cookie: u64,
        retired_epoch: u32,
        next_epoch: u32,
        delay_ms: u32,
        stop_confirmed: bool,
        dma_confirmed: bool,
        /// 当前运行实例已被撤销：确认撤销后旧权限也不复活，直到死亡/重绑。
        revoked_current: bool,
        revoke_pending: bool,
        revoke_epoch: u32,
        revoke_cookie: u64,
        /// 跨核撤销目标确认（`begin_revocation_targets` 设置；全部确认前
        /// `confirm_revocation` 拒绝）。
        revoke_targets: Option<CpuRevocationTargets>,
        settle_deadline_ms: u64,
        isolated_reported: bool,
        stop_reason: Option<DriverStopReason>,
        /// 接管探针已结束（读回/关闭/旧段结算成功）；不表示服务可用。
        probe_end: bool,
        /// 探针结束后已有外部客户端经当前实例完成新请求；预算在此点清零。
        service_ready: bool,
        /// 该域已成功完成的请求计数（无关域进展证据）。
        progress: u64,
        budget: Supervisor,
    }

    impl DriverSlot {
        const fn new(policy: RestartPolicy, initial_epoch: u32) -> Self {
            Self {
                phase: DriverPhase::Unbound,
                cookie: 0,
                epoch: initial_epoch,
                retired_cookie: 0,
                retired_epoch: 0,
                next_epoch: initial_epoch,
                delay_ms: 0,
                stop_confirmed: false,
                dma_confirmed: false,
                revoked_current: false,
                revoke_pending: false,
                revoke_epoch: 0,
                revoke_cookie: 0,
                revoke_targets: None,
                settle_deadline_ms: 0,
                isolated_reported: false,
                stop_reason: None,
                probe_end: false,
                service_ready: false,
                progress: 0,
                budget: Supervisor::new(policy, initial_epoch),
            }
        }
    }

    /// DG-5：按 Task cookie 代次独立监督驱动任务实例的纯策略状态机。
    ///
    /// - 实例身份 `(epoch, cookie)`：cookie 高 32 位为代次，完整比较，数值 id
    ///   复用（同 id 新代次）永不命中旧实例，同 cookie 重绑定被拒绝。
    /// - 死亡后立即阻止旧实例提交/接收新请求；只有设备停止与 DMA 域失效**两项
    ///   显式确认**后资源才可复用、新实例才可绑定；确认超时进入 `Isolated` 保留
    ///   资源与待结算记录。
    /// - 预算复用 [`Supervisor`]（默认 5 次/10 ms 起/10 s），不扩预算；
    ///   `on_instance_ready` 只记录探针结束（不表示服务可用、不清零预算），
    ///   只有 `on_service_ready`（探针结束后外部非 worker 客户端经当前实例完成
    ///   新请求）才清零连续失败；耗尽后 `Stopped` 且有界审计。
    /// - 跨核撤销与重绑重叠：撤销在飞时绑定被拒绝（显式失败），旧 epoch/cookie
    ///   请求与迟到完成始终被拒；槽位相互独立，无关域持续进展。
    /// - 并发由调用方线性化（内核对象锁串行）；本模型不声称 SMP 机器证据。
    #[derive(Clone, Copy, Debug)]
    pub struct DriverSupervisor {
        slots: [DriverSlot; MAX_DRIVER_SLOTS],
        settle_timeout_ms: u64,
        audit: [DriverAudit; MAX_DRIVER_AUDIT],
        audit_len: usize,
    }

    impl DriverSupervisor {
        pub const fn new() -> Self {
            Self::with_policy(
                RestartPolicy::defaults(),
                INITIAL_EPOCH,
                DEFAULT_SETTLE_TIMEOUT_MS,
            )
        }

        pub const fn with_policy(
            policy: RestartPolicy,
            initial_epoch: u32,
            settle_timeout_ms: u64,
        ) -> Self {
            Self {
                slots: [DriverSlot::new(policy, initial_epoch); MAX_DRIVER_SLOTS],
                settle_timeout_ms,
                audit: [DriverAudit::EMPTY; MAX_DRIVER_AUDIT],
                audit_len: 0,
            }
        }

        pub const fn audit_len(&self) -> usize {
            self.audit_len
        }

        pub fn audit(&self, index: usize) -> Option<DriverAudit> {
            (index < self.audit_len).then(|| self.audit[index])
        }

        fn record(&mut self, kind: DriverAuditKind, slot: usize, epoch: u32) -> bool {
            if self.audit_len >= MAX_DRIVER_AUDIT {
                return false;
            }
            self.audit[self.audit_len] = DriverAudit {
                kind,
                slot: slot as u8,
                epoch,
            };
            self.audit_len += 1;
            true
        }

        fn slot(&self, slot: usize) -> Option<&DriverSlot> {
            self.slots.get(slot)
        }

        fn slot_mut(&mut self, slot: usize) -> Option<&mut DriverSlot> {
            self.slots.get_mut(slot)
        }

        pub fn phase(&self, slot: usize) -> Option<DriverPhase> {
            self.slot(slot).map(|entry| entry.phase)
        }

        /// 当前已绑定实例的 `(epoch, cookie)`；仅 `Running` 时存在。
        pub fn current(&self, slot: usize) -> Option<(u32, u64)> {
            self.slot(slot)
                .filter(|entry| entry.phase == DriverPhase::Running && entry.cookie != 0)
                .map(|entry| (entry.epoch, entry.cookie))
        }

        /// 该槽位已退休的上一代实例 `(epoch, cookie)`。
        pub fn retired(&self, slot: usize) -> Option<(u32, u64)> {
            self.slot(slot)
                .filter(|entry| entry.retired_cookie != 0)
                .map(|entry| (entry.retired_epoch, entry.retired_cookie))
        }

        pub fn progress(&self, slot: usize) -> u64 {
            self.slot(slot).map_or(0, |entry| entry.progress)
        }

        pub fn restarts(&self, slot: usize) -> u32 {
            self.slot(slot).map_or(0, |entry| entry.budget.restarts())
        }

        pub fn stop_reason(&self, slot: usize) -> Option<DriverStopReason> {
            self.slot(slot).and_then(|entry| entry.stop_reason)
        }

        /// 待结算记录：实例已死但仍等待停止/失效确认（含隔离态）时保留其 epoch。
        pub fn pending_settlement(&self, slot: usize) -> Option<u32> {
            self.slot(slot).and_then(|entry| {
                // Audit exhaustion can stop supervision before either hardware
                // confirmation arrives. Never discard that outstanding epoch.
                let pending = match entry.phase {
                    DriverPhase::Quiescing | DriverPhase::Isolated => true,
                    DriverPhase::Stopped => !entry.stop_confirmed || !entry.dma_confirmed,
                    _ => false,
                };
                (entry.cookie != 0 && pending).then_some(entry.epoch)
            })
        }

        /// 资源是否已可复用：必须已经离开 `Running` 且两项确认均已到达。
        pub fn resources_reusable(&self, slot: usize) -> bool {
            self.slot(slot).is_some_and(|entry| {
                entry.stop_confirmed
                    && entry.dma_confirmed
                    && matches!(
                        entry.phase,
                        DriverPhase::Quiescing
                            | DriverPhase::Isolated
                            | DriverPhase::AwaitingBind
                            | DriverPhase::Stopped
                    )
            })
        }

        /// 当前绑定是否接受携带完整 `(epoch, cookie)` 的请求。
        pub fn accepts_request(&self, slot: usize, epoch: u32, cookie: u64) -> bool {
            self.slot(slot).is_some_and(|entry| {
                entry.phase == DriverPhase::Running
                    && cookie != 0
                    && entry.epoch == epoch
                    && entry.cookie == cookie
                    && !entry.revoked_current
                    && !(entry.revoke_pending && entry.revoke_epoch == epoch)
            })
        }

        /// 旧句柄/会话/票据核对：除实例身份外还要求资源归属 epoch 与当前绑定一致。
        pub fn accepts_resource(
            &self,
            slot: usize,
            epoch: u32,
            cookie: u64,
            resource_epoch: u32,
        ) -> bool {
            self.accepts_request(slot, epoch, cookie) && resource_epoch == epoch
        }

        fn refuse(
            &mut self,
            slot: usize,
            epoch: u32,
            kind: DriverAuditKind,
            refusal: DriverRefusal,
        ) -> DriverRefusal {
            if self.record(kind, slot, epoch) {
                refusal
            } else {
                DriverRefusal::AuditFull
            }
        }

        /// 绑定初始或新代次实例。仅当旧实例已确认资源可复用且无撤销在飞时允许；
        /// `epoch` 必须等于预算发布的下一个 epoch，`cookie` 不得等于当前或已退休
        /// 实例的完整 cookie（数值 id 相同但代次不同是不同 cookie）。
        pub fn bind_instance(
            &mut self,
            slot: usize,
            epoch: u32,
            cookie: u64,
            _now_ms: u64,
        ) -> Result<(), DriverRefusal> {
            let Some(entry) = self.slot(slot) else {
                return Err(DriverRefusal::InvalidSlot);
            };
            // 仅初始绑定（Unbound）或确认后的 AwaitingBind 允许。
            let initial = entry.phase == DriverPhase::Unbound;
            if !initial && entry.phase != DriverPhase::AwaitingBind {
                let refusal = match entry.phase {
                    DriverPhase::Running => DriverRefusal::DuplicateInstance,
                    DriverPhase::Quiescing | DriverPhase::Isolated => DriverRefusal::BindNotReady,
                    DriverPhase::Stopped => DriverRefusal::Stopped,
                    _ => DriverRefusal::BindNotReady,
                };
                return Err(self.refuse(slot, entry.epoch, DriverAuditKind::BindRefused, refusal));
            }
            if epoch != entry.next_epoch {
                return Err(self.refuse(
                    slot,
                    epoch,
                    DriverAuditKind::BindRefused,
                    DriverRefusal::StaleEpoch,
                ));
            }
            if entry.revoke_pending {
                return Err(self.refuse(
                    slot,
                    epoch,
                    DriverAuditKind::BindRefused,
                    DriverRefusal::RevocationPending,
                ));
            }
            if !initial && !(entry.stop_confirmed && entry.dma_confirmed) {
                return Err(self.refuse(
                    slot,
                    epoch,
                    DriverAuditKind::BindRefused,
                    DriverRefusal::BindNotReady,
                ));
            }
            if cookie == 0 {
                return Err(self.refuse(
                    slot,
                    epoch,
                    DriverAuditKind::BindRefused,
                    DriverRefusal::StaleCookie,
                ));
            }
            if cookie == entry.cookie || cookie == entry.retired_cookie {
                return Err(self.refuse(
                    slot,
                    epoch,
                    DriverAuditKind::BindRefused,
                    DriverRefusal::DuplicateInstance,
                ));
            }
            if self.audit_len >= MAX_DRIVER_AUDIT {
                // 审计不可写：fail-closed，不发布绑定。
                if let Some(entry) = self.slot_mut(slot) {
                    entry.phase = DriverPhase::Stopped;
                    entry.stop_reason = Some(DriverStopReason::AuditFull);
                }
                return Err(DriverRefusal::AuditFull);
            }
            let entry = self.slots.get_mut(slot).expect("slot checked above");
            if !initial {
                entry.retired_cookie = entry.cookie;
                entry.retired_epoch = entry.epoch;
            }
            entry.cookie = cookie;
            entry.epoch = epoch;
            entry.phase = DriverPhase::Running;
            entry.stop_confirmed = false;
            entry.dma_confirmed = false;
            entry.revoked_current = false;
            entry.revoke_pending = false;
            entry.revoke_targets = None;
            entry.isolated_reported = false;
            entry.stop_reason = None;
            entry.probe_end = false;
            entry.service_ready = false;
            entry.next_epoch = epoch;
            entry.delay_ms = 0;
            // 外部（管理器重启等）造成 epoch 前进时同步预算游标但不消耗/清零预算。
            entry.budget.advance_epoch_to(epoch);
            self.record(DriverAuditKind::Bound, slot, epoch);
            Ok(())
        }

        /// 观测到 Task cookie：完整 cookie（含代次）与当前绑定不符即判定死亡并进入
        /// 隔离确认流程。数值 id 相同不豁免；`None`（无此任务）同样判死。
        pub fn observe_cookie(
            &mut self,
            slot: usize,
            observed_cookie: Option<u64>,
            now_ms: u64,
        ) -> Option<DriverEvent> {
            let entry = self.slot(slot)?;
            if entry.phase != DriverPhase::Running {
                return None;
            }
            if observed_cookie == Some(entry.cookie) {
                return None;
            }
            let (epoch, cookie) = (entry.epoch, entry.cookie);
            self.on_instance_death(slot, epoch, cookie, now_ms)
        }

        /// 显式死亡通知；携带旧 epoch 或错误 cookie 的迟到通知被忽略。
        pub fn on_instance_death(
            &mut self,
            slot: usize,
            epoch: u32,
            cookie: u64,
            now_ms: u64,
        ) -> Option<DriverEvent> {
            let entry = self.slot(slot)?;
            if entry.phase != DriverPhase::Running
                || epoch != entry.epoch
                || cookie != entry.cookie
                || cookie == 0
            {
                return None;
            }
            let deadline = now_ms.saturating_add(self.settle_timeout_ms);
            let decision = {
                let entry = self.slots.get_mut(slot).expect("slot checked above");
                entry.phase = DriverPhase::Quiescing;
                entry.stop_confirmed = false;
                entry.dma_confirmed = false;
                entry.isolated_reported = false;
                entry.probe_end = false;
                entry.service_ready = false;
                // 撤销在飞标记跨死亡保留：新实例绑定必须等撤销确认，旧授权不复活。
                entry.settle_deadline_ms = deadline;
                entry.stop_reason = None;
                entry.budget.on_failure(now_ms)
            };
            match decision {
                RestartDecision::Restart {
                    epoch: next,
                    delay_ms,
                } => {
                    if self.audit_len + 2 > MAX_DRIVER_AUDIT {
                        if let Some(entry) = self.slot_mut(slot) {
                            entry.phase = DriverPhase::Stopped;
                            entry.stop_reason = Some(DriverStopReason::AuditFull);
                        }
                        return Some(DriverEvent::Stopped {
                            slot: slot as u8,
                            reason: DriverStopReason::AuditFull,
                        });
                    }
                    let entry = self.slots.get_mut(slot).expect("slot checked above");
                    entry.next_epoch = next;
                    entry.delay_ms = delay_ms;
                    self.record(DriverAuditKind::DeathDetected, slot, epoch);
                    self.record(DriverAuditKind::RestartScheduled, slot, next);
                }
                RestartDecision::GiveUp(reason) => {
                    let reason = match reason {
                        GiveUpReason::RestartsExhausted => DriverStopReason::RestartsExhausted,
                        GiveUpReason::DeadlineExceeded => DriverStopReason::DeadlineExceeded,
                        GiveUpReason::EpochExhausted => DriverStopReason::EpochExhausted,
                    };
                    if self.audit_len + 2 > MAX_DRIVER_AUDIT {
                        if let Some(entry) = self.slot_mut(slot) {
                            entry.phase = DriverPhase::Stopped;
                            entry.stop_reason = Some(DriverStopReason::AuditFull);
                        }
                        return Some(DriverEvent::Stopped {
                            slot: slot as u8,
                            reason: DriverStopReason::AuditFull,
                        });
                    }
                    let entry = self.slots.get_mut(slot).expect("slot checked above");
                    entry.stop_reason = Some(reason);
                    entry.next_epoch = entry.epoch;
                    self.record(DriverAuditKind::DeathDetected, slot, epoch);
                    self.record(DriverAuditKind::Stopped, slot, epoch);
                }
            }
            Some(DriverEvent::Quiesce {
                slot: slot as u8,
                epoch,
            })
        }

        /// 管理器死亡：立即阻止所有旧驱动实例提交/接收（不消耗驱动预算），
        /// 但**不**假定设备已停止或 DMA 已失效——两项确认仍需显式到达。
        pub fn on_manager_death(&mut self, now_ms: u64) -> bool {
            let deadline = now_ms.saturating_add(self.settle_timeout_ms);
            let mut changed = false;
            for slot in 0..MAX_DRIVER_SLOTS {
                let Some(entry) = self.slot(slot) else {
                    continue;
                };
                if entry.phase != DriverPhase::Running || entry.cookie == 0 {
                    continue;
                }
                let (epoch, cookie) = (entry.epoch, entry.cookie);
                changed = true;
                let audit_ok = self.record(DriverAuditKind::ManagerDeathBlocked, slot, epoch);
                let entry = self.slots.get_mut(slot).expect("slot in range");
                entry.phase = DriverPhase::Quiescing;
                entry.stop_confirmed = false;
                entry.dma_confirmed = false;
                entry.isolated_reported = false;
                entry.probe_end = false;
                entry.service_ready = false;
                entry.settle_deadline_ms = deadline;
                entry.stop_reason = None;
                let _ = cookie;
                if epoch == u32::MAX || !audit_ok {
                    entry.phase = DriverPhase::Stopped;
                    entry.stop_reason = Some(if !audit_ok {
                        DriverStopReason::AuditFull
                    } else {
                        DriverStopReason::EpochExhausted
                    });
                } else {
                    entry.next_epoch = epoch + 1;
                    entry.delay_ms = 0;
                }
            }
            changed
        }

        /// 旧实例随管理器受管组终止后的结算：仍需显式停止/DMA 确认，故仅记录
        /// 审计并保留 `Quiescing`/`Isolated`（不提前发布资源可复用）。
        pub fn note_group_terminated(&mut self, slot: usize) -> bool {
            let Some(entry) = self.slot(slot) else {
                return false;
            };
            if !matches!(entry.phase, DriverPhase::Quiescing | DriverPhase::Isolated) {
                return false;
            }
            self.record(DriverAuditKind::ManagerDeathBlocked, slot, entry.epoch)
        }

        /// 设备停止确认；只接受当前退场实例的 epoch，重复确认幂等。
        pub fn confirm_device_stopped(&mut self, slot: usize, epoch: u32) -> Option<DriverEvent> {
            let entry = self.slot(slot)?;
            if !matches!(entry.phase, DriverPhase::Quiescing | DriverPhase::Isolated)
                || entry.epoch != epoch
                || entry.cookie == 0
                || entry.stop_confirmed
            {
                return None;
            }
            if !self.record(DriverAuditKind::DeviceStopped, slot, epoch) {
                let entry = self.slot_mut(slot)?;
                entry.phase = DriverPhase::Stopped;
                entry.stop_reason = Some(DriverStopReason::AuditFull);
                return Some(DriverEvent::Stopped {
                    slot: slot as u8,
                    reason: DriverStopReason::AuditFull,
                });
            }
            let entry = self.slot_mut(slot)?;
            entry.stop_confirmed = true;
            self.advance_after_confirmations(slot)
        }

        /// DMA 域失效确认；只接受当前退场实例的 epoch，重复确认幂等。
        pub fn confirm_dma_invalidated(&mut self, slot: usize, epoch: u32) -> Option<DriverEvent> {
            let entry = self.slot(slot)?;
            if !matches!(entry.phase, DriverPhase::Quiescing | DriverPhase::Isolated)
                || entry.epoch != epoch
                || entry.cookie == 0
                || entry.dma_confirmed
            {
                return None;
            }
            if !self.record(DriverAuditKind::DmaInvalidated, slot, epoch) {
                let entry = self.slot_mut(slot)?;
                entry.phase = DriverPhase::Stopped;
                entry.stop_reason = Some(DriverStopReason::AuditFull);
                return Some(DriverEvent::Stopped {
                    slot: slot as u8,
                    reason: DriverStopReason::AuditFull,
                });
            }
            let entry = self.slot_mut(slot)?;
            entry.dma_confirmed = true;
            self.advance_after_confirmations(slot)
        }

        fn advance_after_confirmations(&mut self, slot: usize) -> Option<DriverEvent> {
            let entry = self.slot(slot)?;
            if !(entry.stop_confirmed && entry.dma_confirmed)
                || !matches!(entry.phase, DriverPhase::Quiescing | DriverPhase::Isolated)
            {
                return None;
            }
            let epoch = entry.epoch;
            if !self.record(DriverAuditKind::ResourcesReusable, slot, epoch) {
                let entry = self.slot_mut(slot)?;
                entry.phase = DriverPhase::Stopped;
                entry.stop_reason = Some(DriverStopReason::AuditFull);
                return Some(DriverEvent::Stopped {
                    slot: slot as u8,
                    reason: DriverStopReason::AuditFull,
                });
            }
            let stop_reason = self.slot(slot).and_then(|entry| entry.stop_reason);
            if let Some(reason) = stop_reason {
                let entry = self.slot_mut(slot)?;
                entry.phase = DriverPhase::Stopped;
                return Some(DriverEvent::Stopped {
                    slot: slot as u8,
                    reason,
                });
            }
            let (next_epoch, delay_ms) = {
                let entry = self.slots.get_mut(slot)?;
                entry.phase = DriverPhase::AwaitingBind;
                (entry.next_epoch, entry.delay_ms)
            };
            Some(DriverEvent::Bind {
                slot: slot as u8,
                epoch: next_epoch,
                delay_ms,
            })
        }

        /// Explicit failure is not a synthetic timeout. Pending hardware
        /// confirmations remain settleable. After settlement, cancel the
        /// outstanding bind without reopening the old epoch.
        pub fn fail_takeover(&mut self, slot: usize) -> Option<DriverEvent> {
            let entry = self.slot(slot)?;
            match entry.phase {
                DriverPhase::Quiescing => {
                    self.enter_isolation(slot, DriverAuditKind::TakeoverFailed)
                }
                DriverPhase::AwaitingBind => {
                    let epoch = entry.next_epoch;
                    let reason = if self.record(DriverAuditKind::TakeoverFailed, slot, epoch) {
                        DriverStopReason::TakeoverFailed
                    } else {
                        DriverStopReason::AuditFull
                    };
                    let entry = self.slot_mut(slot)?;
                    entry.phase = DriverPhase::Stopped;
                    entry.stop_reason = Some(reason);
                    Some(DriverEvent::Stopped {
                        slot: slot as u8,
                        reason,
                    })
                }
                _ => None,
            }
        }

        /// 推进到 `now_ms`：确认超时进入 `Isolated`（只报告一次），保留资源与
        /// 待结算记录；迟到确认仍可完成结算。
        pub fn poll(&mut self, slot: usize, now_ms: u64) -> Option<DriverEvent> {
            let entry = self.slot(slot)?;
            if entry.phase != DriverPhase::Quiescing
                || entry.isolated_reported
                || now_ms < entry.settle_deadline_ms
            {
                return None;
            }
            self.enter_isolation(slot, DriverAuditKind::IsolationTimeout)
        }

        fn enter_isolation(&mut self, slot: usize, kind: DriverAuditKind) -> Option<DriverEvent> {
            let epoch = self.slot(slot)?.epoch;
            if !self.record(kind, slot, epoch) {
                let entry = self.slot_mut(slot)?;
                entry.phase = DriverPhase::Stopped;
                entry.stop_reason = Some(DriverStopReason::AuditFull);
                return Some(DriverEvent::Stopped {
                    slot: slot as u8,
                    reason: DriverStopReason::AuditFull,
                });
            }
            let entry = self.slot_mut(slot)?;
            entry.phase = DriverPhase::Isolated;
            entry.isolated_reported = true;
            Some(DriverEvent::Isolated {
                slot: slot as u8,
                epoch,
            })
        }

        /// 接管探针结束：只记录探针完成（读回、关闭设备、旧段结算成功）。
        ///
        /// **不表示服务可用，也不清零连续失败预算**：探针结束时设备已关闭、
        /// 服务端点未注册。预算清零改为 `on_service_ready`。重复调用无新审计。
        pub fn on_instance_ready(
            &mut self,
            slot: usize,
            epoch: u32,
            cookie: u64,
            now_ms: u64,
        ) -> bool {
            let Some(entry) = self.slot(slot) else {
                return false;
            };
            if entry.phase != DriverPhase::Running
                || entry.epoch != epoch
                || entry.cookie != cookie
                || cookie == 0
                || entry.probe_end
            {
                return false;
            }
            if !self.record(DriverAuditKind::Ready, slot, epoch) {
                if let Some(entry) = self.slot_mut(slot) {
                    entry.phase = DriverPhase::Stopped;
                    entry.stop_reason = Some(DriverStopReason::AuditFull);
                }
                return false;
            }
            let entry = self.slot_mut(slot).expect("slot checked above");
            entry.probe_end = true;
            let _ = now_ms;
            true
        }

        /// 服务可用（ServiceReady）：探针结束后由**外部**客户端（`client_cookie`
        /// 非零且不等于当前实例/worker 自己的 cookie）经当前服务 epoch 完成新请求，
        /// 这是唯一清零连续失败预算与期限的点。旧 epoch/旧 cookie、worker 自读、
        /// 零 cookie 与重复完成均不计入且不产生新审计。
        pub fn on_service_ready(
            &mut self,
            slot: usize,
            epoch: u32,
            cookie: u64,
            client_cookie: u64,
            now_ms: u64,
        ) -> bool {
            let Some(entry) = self.slot(slot) else {
                return false;
            };
            if entry.phase != DriverPhase::Running
                || entry.epoch != epoch
                || entry.cookie != cookie
                || cookie == 0
                || !entry.probe_end
                || client_cookie == 0
                || client_cookie == cookie
                || entry.service_ready
            {
                return false;
            }
            if !self.record(DriverAuditKind::ServiceReady, slot, epoch) {
                if let Some(entry) = self.slot_mut(slot) {
                    entry.phase = DriverPhase::Stopped;
                    entry.stop_reason = Some(DriverStopReason::AuditFull);
                }
                return false;
            }
            let entry = self.slot_mut(slot).expect("slot checked above");
            entry.service_ready = true;
            entry.budget.on_success(epoch);
            let _ = now_ms;
            true
        }

        /// 当前运行实例是否已有外部客户端完成新请求（ServiceReady）证据。
        pub fn service_ready(&self, slot: usize) -> bool {
            self.slot(slot)
                .is_some_and(|entry| entry.phase == DriverPhase::Running && entry.service_ready)
        }

        /// 请求路由/接收核对：仅当前 `Running` 实例的完整 `(epoch, cookie)` 被接受；
        /// 旧实例、旧代次、退场/隔离/停止态一律拒绝并审计。
        pub fn route_request(
            &mut self,
            slot: usize,
            epoch: u32,
            cookie: u64,
        ) -> Result<(), DriverRefusal> {
            let Some(entry) = self.slot(slot) else {
                return Err(DriverRefusal::InvalidSlot);
            };
            match entry.phase {
                DriverPhase::Running => {
                    if cookie == 0 {
                        return Err(self.refuse(
                            slot,
                            epoch,
                            DriverAuditKind::RequestRefused,
                            DriverRefusal::StaleCookie,
                        ));
                    }
                    if epoch != entry.epoch {
                        return Err(self.refuse(
                            slot,
                            epoch,
                            DriverAuditKind::RequestRefused,
                            DriverRefusal::StaleEpoch,
                        ));
                    }
                    if cookie != entry.cookie {
                        return Err(self.refuse(
                            slot,
                            epoch,
                            DriverAuditKind::RequestRefused,
                            DriverRefusal::StaleCookie,
                        ));
                    }
                    if entry.revoked_current
                        || (entry.revoke_pending && entry.revoke_epoch == epoch)
                    {
                        return Err(self.refuse(
                            slot,
                            epoch,
                            DriverAuditKind::RequestRefused,
                            DriverRefusal::RevocationPending,
                        ));
                    }
                    Ok(())
                }
                DriverPhase::Quiescing | DriverPhase::Isolated => {
                    let refusal = if epoch == entry.epoch {
                        if entry.phase == DriverPhase::Isolated {
                            DriverRefusal::Isolated
                        } else {
                            DriverRefusal::Dead
                        }
                    } else {
                        DriverRefusal::StaleEpoch
                    };
                    Err(self.refuse(slot, epoch, DriverAuditKind::RequestRefused, refusal))
                }
                DriverPhase::AwaitingBind => {
                    let refusal = if epoch == entry.next_epoch {
                        DriverRefusal::BindNotReady
                    } else {
                        DriverRefusal::StaleEpoch
                    };
                    Err(self.refuse(slot, epoch, DriverAuditKind::RequestRefused, refusal))
                }
                DriverPhase::Stopped => Err(self.refuse(
                    slot,
                    epoch,
                    DriverAuditKind::RequestRefused,
                    DriverRefusal::Stopped,
                )),
                DriverPhase::Unbound => Err(self.refuse(
                    slot,
                    epoch,
                    DriverAuditKind::RequestRefused,
                    DriverRefusal::Unbound,
                )),
            }
        }

        /// 旧实例不得继续提交：与 [`Self::route_request`] 同一门控。
        pub fn accepts_submission(&self, slot: usize, epoch: u32, cookie: u64) -> bool {
            self.accepts_request(slot, epoch, cookie)
        }

        /// 迟到完成拒绝：完成必须携带当前绑定身份；否则拒绝并审计。
        pub fn complete_request(
            &mut self,
            slot: usize,
            epoch: u32,
            cookie: u64,
        ) -> Result<(), DriverRefusal> {
            let Some(entry) = self.slot(slot) else {
                return Err(DriverRefusal::InvalidSlot);
            };
            if entry.phase == DriverPhase::Running
                && cookie != 0
                && epoch == entry.epoch
                && cookie == entry.cookie
                && !entry.revoked_current
            {
                let entry = self.slot_mut(slot).expect("slot checked above");
                entry.progress = entry.progress.saturating_add(1);
                return Ok(());
            }
            let refusal = match entry.phase {
                DriverPhase::Running => {
                    if entry.revoked_current
                        || (entry.revoke_pending && entry.revoke_epoch == epoch)
                    {
                        DriverRefusal::RevocationPending
                    } else if epoch != entry.epoch {
                        DriverRefusal::StaleEpoch
                    } else {
                        DriverRefusal::StaleCookie
                    }
                }
                DriverPhase::Quiescing => DriverRefusal::Quiescing,
                DriverPhase::Isolated => DriverRefusal::Isolated,
                DriverPhase::AwaitingBind => DriverRefusal::Dead,
                DriverPhase::Stopped => DriverRefusal::Stopped,
                DriverPhase::Unbound => DriverRefusal::Unbound,
            };
            Err(self.refuse(slot, epoch, DriverAuditKind::CompletionRefused, refusal))
        }

        /// 发起撤销（可能来自另一核并与重绑并发）。目标可以是正在退场的当前实例
        /// 或已退休的旧实例；在飞期间阻止新绑定，旧 epoch 请求始终被拒；迟到撤销
        /// 只作用于旧代次，不触碰新实例。
        pub fn begin_revocation(
            &mut self,
            slot: usize,
            epoch: u32,
            cookie: u64,
        ) -> Result<(), DriverRefusal> {
            self.begin_revocation_inner(slot, epoch, cookie, None)
        }

        /// R6：带跨核目标集合的撤销。目标 CPU 必须逐个确认（`confirm_revocation_cpu`），
        /// 全部确认前 `confirm_revocation` 与绑定/复用均被拒绝。
        pub fn begin_revocation_targets(
            &mut self,
            slot: usize,
            epoch: u32,
            cookie: u64,
            cpus: u8,
        ) -> Result<(), DriverRefusal> {
            let Some(targets) = CpuRevocationTargets::new(cpus) else {
                return Err(DriverRefusal::InvalidCpuTarget);
            };
            self.begin_revocation_inner(slot, epoch, cookie, Some(targets))
        }

        fn begin_revocation_inner(
            &mut self,
            slot: usize,
            epoch: u32,
            cookie: u64,
            targets: Option<CpuRevocationTargets>,
        ) -> Result<(), DriverRefusal> {
            let Some(entry) = self.slot(slot) else {
                return Err(DriverRefusal::InvalidSlot);
            };
            let targets_current =
                entry.cookie != 0 && entry.epoch == epoch && entry.cookie == cookie;
            let targets_retired = entry.retired_cookie != 0
                && entry.retired_epoch == epoch
                && entry.retired_cookie == cookie;
            if !(targets_current || targets_retired) || cookie == 0 {
                return Err(self.refuse(
                    slot,
                    epoch,
                    DriverAuditKind::RequestRefused,
                    DriverRefusal::StaleEpoch,
                ));
            }
            if entry.revoke_pending {
                if entry.revoke_epoch == epoch && entry.revoke_cookie == cookie {
                    let install = entry.revoke_targets.is_none() && targets.is_some();
                    if install && let (Some(targets), Some(entry)) = (targets, self.slot_mut(slot))
                    {
                        entry.revoke_targets = Some(targets);
                    }
                    return Ok(());
                }
                return Err(self.refuse(
                    slot,
                    epoch,
                    DriverAuditKind::RequestRefused,
                    DriverRefusal::RevocationPending,
                ));
            }
            if !self.record(DriverAuditKind::RevocationStarted, slot, epoch) {
                return Err(DriverRefusal::AuditFull);
            }
            let entry = self.slot_mut(slot).expect("slot checked above");
            entry.revoke_pending = true;
            entry.revoke_epoch = epoch;
            entry.revoke_cookie = cookie;
            entry.revoke_targets = targets;
            if targets_current && entry.phase == DriverPhase::Running {
                // 撤销运行中的当前实例：确认撤销后旧权限也不得复活，直到死亡/重绑。
                entry.revoked_current = true;
            }
            Ok(())
        }

        /// R6：确认一个目标 CPU 的失效完成。仅当前在飞撤销的目标 CPU 有效；重复
        /// 确认幂等返回 `Ok(false)` 且不增加计数；非目标 CPU 返回 `InvalidCpuTarget`。
        pub fn confirm_revocation_cpu(
            &mut self,
            slot: usize,
            epoch: u32,
            cookie: u64,
            cpu: u8,
        ) -> Result<bool, DriverRefusal> {
            let Some(entry) = self.slot(slot) else {
                return Err(DriverRefusal::InvalidSlot);
            };
            if !entry.revoke_pending || entry.revoke_epoch != epoch || entry.revoke_cookie != cookie
            {
                return Err(self.refuse(
                    slot,
                    epoch,
                    DriverAuditKind::RequestRefused,
                    DriverRefusal::StaleEpoch,
                ));
            }
            let Some(mut targets) = entry.revoke_targets else {
                return Err(self.refuse(
                    slot,
                    epoch,
                    DriverAuditKind::RequestRefused,
                    DriverRefusal::InvalidCpuTarget,
                ));
            };
            if !targets.targets_cpu(cpu) {
                return Err(self.refuse(
                    slot,
                    epoch,
                    DriverAuditKind::RequestRefused,
                    DriverRefusal::InvalidCpuTarget,
                ));
            }
            let acked = targets.confirm(cpu);
            if let Some(entry) = self.slot_mut(slot) {
                entry.revoke_targets = Some(targets);
            }
            Ok(acked)
        }

        /// 撤销完成确认：清除在飞标记，之后才允许新实例绑定。带跨核目标时
        /// 必须全部目标 CPU 均已确认，否则返回 `RevocationPending`。
        pub fn confirm_revocation(
            &mut self,
            slot: usize,
            epoch: u32,
            cookie: u64,
        ) -> Result<(), DriverRefusal> {
            let Some(entry) = self.slot(slot) else {
                return Err(DriverRefusal::InvalidSlot);
            };
            if !entry.revoke_pending || entry.revoke_epoch != epoch || entry.revoke_cookie != cookie
            {
                return Err(self.refuse(
                    slot,
                    epoch,
                    DriverAuditKind::RequestRefused,
                    DriverRefusal::StaleEpoch,
                ));
            }
            if let Some(targets) = entry.revoke_targets
                && !targets.all_confirmed()
            {
                return Err(self.refuse(
                    slot,
                    epoch,
                    DriverAuditKind::RequestRefused,
                    DriverRefusal::RevocationPending,
                ));
            }
            if !self.record(DriverAuditKind::RevocationConfirmed, slot, epoch) {
                return Err(DriverRefusal::AuditFull);
            }
            let entry = self.slot_mut(slot).expect("slot checked above");
            entry.revoke_pending = false;
            entry.revoke_epoch = 0;
            entry.revoke_cookie = 0;
            entry.revoke_targets = None;
            Ok(())
        }

        pub fn revocation_pending(&self, slot: usize) -> bool {
            self.slot(slot).is_some_and(|entry| entry.revoke_pending)
        }

        /// R6：当前在飞撤销的跨核目标与逐 CPU 确认集合。
        pub fn revocation_targets(&self, slot: usize) -> Option<CpuRevocationTargets> {
            self.slot(slot).and_then(|entry| {
                entry
                    .revoke_pending
                    .then_some(entry.revoke_targets)
                    .flatten()
            })
        }

        /// 当前退场/隔离实例的确认结算期限（毫秒）；无待结算时 None。
        pub fn settle_deadline_ms(&self, slot: usize) -> Option<u64> {
            self.slot(slot).and_then(|entry| {
                (entry.cookie != 0
                    && matches!(entry.phase, DriverPhase::Quiescing | DriverPhase::Isolated))
                .then_some(entry.settle_deadline_ms)
            })
        }
    }

    impl Default for DriverSupervisor {
        fn default() -> Self {
            Self::new()
        }
    }

    const fn map_give_up(reason: GiveUpReason) -> StopReason {
        match reason {
            GiveUpReason::RestartsExhausted => StopReason::RestartsExhausted,
            GiveUpReason::DeadlineExceeded => StopReason::DeadlineExceeded,
            GiveUpReason::EpochExhausted => StopReason::EpochExhausted,
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn initial_manager_owns_the_first_epoch_and_accepts_members() {
            let mut supervisor = ManagerSupervisor::new();
            assert_eq!(supervisor.epoch(), 1);
            assert!(supervisor.is_running());
            assert!(supervisor.accepts(1));
            assert!(!supervisor.accepts(2));
            assert!(supervisor.add_member(0x30));
            assert!(supervisor.add_member(0x31));
            assert!(!supervisor.add_member(0x30), "duplicates are rejected");
            assert!(!supervisor.add_member(0), "zero is not a member id");
            assert_eq!(supervisor.member_count(), 2);
            assert!(supervisor.has_member(0x31));
            assert!(supervisor.remove_member(0x30));
            assert!(!supervisor.has_member(0x30));
            assert_eq!(supervisor.member_count(), 1);
        }

        #[test]
        fn a_single_manager_crash_destroys_the_group_then_restarts_the_next_epoch() {
            let mut supervisor = ManagerSupervisor::new();
            assert!(supervisor.add_member(10));
            assert!(supervisor.add_member(11));
            assert_eq!(
                supervisor.on_manager_death(1, 0, DeathSignal::Notified),
                Some(SupervisorEvent::DestroyGroup { epoch: 1 })
            );
            assert!(
                !supervisor.accepts(1),
                "manager death invalidates the old epoch"
            );
            assert_eq!(
                supervisor.member_count(),
                2,
                "members are retained until destruction is confirmed"
            );
            assert_eq!(
                supervisor.on_group_destroyed(true),
                Some(SupervisorEvent::SpawnManager {
                    epoch: 2,
                    delay_ms: 10
                })
            );
            assert_eq!(
                supervisor.member_count(),
                0,
                "group cleared without residue"
            );
            assert!(!supervisor.has_member(10));
            assert!(supervisor.on_manager_spawned(2, 2));
            assert_eq!(supervisor.epoch(), 2);
            assert!(!supervisor.accepts(1));
            assert!(supervisor.accepts(2));
            assert!(supervisor.on_manager_ready(2, 5));
        }

        #[test]
        fn a_crash_before_the_restarted_manager_is_ready_consumes_the_budget() {
            let mut supervisor = ManagerSupervisor::new();
            let mut now = 0;
            let mut epoch = 1;
            for expected in 2..=6u32 {
                assert_eq!(
                    supervisor.on_manager_death(epoch, now, DeathSignal::Notified),
                    Some(SupervisorEvent::DestroyGroup { epoch })
                );
                let Some(SupervisorEvent::SpawnManager {
                    epoch: next,
                    delay_ms,
                }) = supervisor.on_group_destroyed(true)
                else {
                    panic!("expected a spawn after a clean group destruction");
                };
                assert_eq!(next, expected);
                assert_eq!(delay_ms, 10u32 << (expected - 2));
                now += 1;
                assert!(supervisor.on_manager_spawned(next, now));
                epoch = next;
            }
            assert_eq!(
                supervisor.on_manager_death(epoch, now, DeathSignal::Notified),
                Some(SupervisorEvent::DestroyGroup { epoch: 6 })
            );
            assert_eq!(
                supervisor.on_group_destroyed(true),
                Some(SupervisorEvent::Stopped {
                    reason: StopReason::RestartsExhausted
                })
            );
            assert!(!supervisor.is_running());
            assert_eq!(
                supervisor.stop_reason(),
                Some(StopReason::RestartsExhausted)
            );
            assert_eq!(
                supervisor.on_manager_death(6, now + 1, DeathSignal::Notified),
                None,
                "no further restarts after give-up"
            );
        }

        #[test]
        fn a_restart_streak_that_outlives_the_deadline_stops_with_bounded_failure() {
            let mut supervisor = ManagerSupervisor::with_policy(
                RestartPolicy::new(100, 10, 20, 100),
                1,
                DEFAULT_LIVENESS_TIMEOUT_MS,
            );
            assert!(supervisor.add_member(7));
            assert!(matches!(
                supervisor.on_manager_death(1, 0, DeathSignal::Notified),
                Some(SupervisorEvent::DestroyGroup { epoch: 1 })
            ));
            assert!(matches!(
                supervisor.on_group_destroyed(true),
                Some(SupervisorEvent::SpawnManager { epoch: 2, .. })
            ));
            assert!(supervisor.on_manager_spawned(2, 0));
            assert!(matches!(
                supervisor.on_manager_death(2, 99, DeathSignal::Notified),
                Some(SupervisorEvent::DestroyGroup { epoch: 2 })
            ));
            assert!(matches!(
                supervisor.on_group_destroyed(true),
                Some(SupervisorEvent::SpawnManager { epoch: 3, .. })
            ));
            assert!(supervisor.on_manager_spawned(3, 99));
            assert!(matches!(
                supervisor.on_manager_death(3, 100, DeathSignal::Notified),
                Some(SupervisorEvent::DestroyGroup { epoch: 3 })
            ));
            assert_eq!(
                supervisor.on_group_destroyed(true),
                Some(SupervisorEvent::Stopped {
                    reason: StopReason::DeadlineExceeded
                })
            );
            assert_eq!(
                supervisor.member_count(),
                0,
                "clean group leaves no residue"
            );
        }

        #[test]
        fn a_failed_group_destruction_keeps_members_and_stops_without_restart() {
            let mut supervisor = ManagerSupervisor::new();
            assert!(supervisor.add_member(7));
            assert!(supervisor.add_member(8));
            assert!(matches!(
                supervisor.on_manager_death(1, 0, DeathSignal::Notified),
                Some(SupervisorEvent::DestroyGroup { epoch: 1 })
            ));
            assert_eq!(
                supervisor.on_group_destroyed(false),
                Some(SupervisorEvent::Stopped {
                    reason: StopReason::GroupDestroyFailed
                })
            );
            assert_eq!(
                supervisor.member_count(),
                2,
                "a failed destruction keeps the snapshot; never assume cleared"
            );
            assert!(supervisor.has_member(7));
            assert!(!supervisor.is_running());
            assert_eq!(
                supervisor.stop_reason(),
                Some(StopReason::GroupDestroyFailed)
            );
            assert!(!supervisor.on_manager_spawned(2, 0));
            assert_eq!(
                supervisor.on_manager_death(1, 10, DeathSignal::Notified),
                None
            );
        }

        #[test]
        fn spawn_failures_consume_the_same_budget_without_publishing_bindings() {
            let mut supervisor = ManagerSupervisor::new();
            assert!(supervisor.add_member(9));
            assert!(matches!(
                supervisor.on_manager_death(1, 0, DeathSignal::Notified),
                Some(SupervisorEvent::DestroyGroup { epoch: 1 })
            ));
            assert!(matches!(
                supervisor.on_group_destroyed(true),
                Some(SupervisorEvent::SpawnManager { epoch: 2, .. })
            ));
            let mut spawns = 0;
            loop {
                match supervisor.on_spawn_failed(1) {
                    Some(SupervisorEvent::SpawnManager { .. }) => spawns += 1,
                    Some(SupervisorEvent::Stopped { reason }) => {
                        assert_eq!(reason, StopReason::RestartsExhausted);
                        break;
                    }
                    other => panic!("unexpected spawn-failure event: {other:?}"),
                }
            }
            assert_eq!(spawns, 4, "failed spawns stay within the same budget");
            assert_eq!(supervisor.epoch(), 1, "no new manager was ever published");
            assert!(!supervisor.is_running());
        }

        #[test]
        fn periodic_checks_detect_a_missed_heartbeat_and_ignore_late_ones() {
            let mut supervisor = ManagerSupervisor::new();
            supervisor.heartbeat(0);
            assert_eq!(supervisor.poll(DEFAULT_LIVENESS_TIMEOUT_MS - 1), None);
            assert_eq!(
                supervisor.poll(DEFAULT_LIVENESS_TIMEOUT_MS),
                Some(SupervisorEvent::DestroyGroup { epoch: 1 })
            );
            supervisor.heartbeat(2_000);
            assert_eq!(
                supervisor.poll(5_000),
                None,
                "heartbeats and polls are ignored once the manager is gone"
            );
        }

        #[test]
        fn stale_epoch_signals_and_handles_are_rejected_after_a_restart() {
            let mut supervisor = ManagerSupervisor::new();
            assert!(matches!(
                supervisor.on_manager_death(1, 0, DeathSignal::Notified),
                Some(SupervisorEvent::DestroyGroup { epoch: 1 })
            ));
            assert!(matches!(
                supervisor.on_group_destroyed(true),
                Some(SupervisorEvent::SpawnManager { epoch: 2, .. })
            ));
            assert!(supervisor.on_manager_spawned(2, 0));
            assert!(!supervisor.accepts(1));
            assert!(!supervisor.on_manager_ready(1, 1));
            assert_eq!(
                supervisor.on_manager_death(1, 2, DeathSignal::Notified),
                None,
                "a death notice tagged with the retired epoch is ignored"
            );
            assert!(supervisor.accepts(2));
            assert!(supervisor.on_manager_ready(2, 3));
        }

        struct MockHost {
            alive: bool,
            ready: bool,
            destroy_ok: bool,
            spawn_ok: bool,
            destroys: u32,
            spawns: u32,
            last_spawn: Option<u32>,
        }

        impl MockHost {
            const HEALTHY: Self = Self {
                alive: true,
                ready: true,
                destroy_ok: true,
                spawn_ok: true,
                destroys: 0,
                spawns: 0,
                last_spawn: None,
            };
        }

        impl SupervisorHost for MockHost {
            fn manager_alive(&mut self) -> bool {
                self.alive
            }

            fn manager_ready(&mut self) -> bool {
                self.ready
            }

            fn destroy_group(&mut self) -> bool {
                self.destroys += 1;
                self.destroy_ok
            }

            fn spawn_manager(&mut self, epoch: u32) -> bool {
                self.spawns += 1;
                if self.spawn_ok {
                    self.last_spawn = Some(epoch);
                    self.alive = true;
                }
                self.spawn_ok
            }
        }

        #[test]
        fn supervisor_loop_restarts_a_dead_manager_with_a_fresh_epoch() {
            let mut supervisor = SupervisorLoop::new(MockHost::HEALTHY);
            assert!(supervisor.model_mut().add_member(42));
            assert_eq!(supervisor.tick(0), SupervisorTick::Running { epoch: 1 });
            supervisor.host_mut().alive = false;
            assert_eq!(
                supervisor.tick(10),
                SupervisorTick::Restarting {
                    epoch: 2,
                    delay_ms: 10
                }
            );
            assert_eq!(supervisor.host().destroys, 1);
            assert_eq!(supervisor.model().member_count(), 0, "old group cleared");
            assert!(!supervisor.model().accepts(1));
            assert_eq!(
                supervisor.tick(20),
                SupervisorTick::Restarted {
                    epoch: 2,
                    delay_ms: 10
                }
            );
            assert_eq!(supervisor.host().last_spawn, Some(2));
            assert_eq!(supervisor.model().epoch(), 2);
            assert!(!supervisor.model().accepts(1));
            assert!(supervisor.model().accepts(2));
            assert_eq!(supervisor.tick(30), SupervisorTick::Running { epoch: 2 });
        }

        #[test]
        fn supervisor_loop_bounds_repeated_crashes_before_readiness() {
            let mut supervisor = SupervisorLoop::new(MockHost::HEALTHY);
            supervisor.host_mut().ready = false;
            assert!(matches!(
                supervisor.tick(0),
                SupervisorTick::Running { epoch: 1 }
            ));
            let mut now = 1;
            for round in 0..5u32 {
                supervisor.host_mut().alive = false;
                assert!(
                    matches!(supervisor.tick(now), SupervisorTick::Restarting { .. }),
                    "round {round}"
                );
                now += 1;
                assert!(
                    matches!(supervisor.tick(now), SupervisorTick::Restarted { .. }),
                    "round {round}"
                );
                now += 1;
            }
            supervisor.host_mut().alive = false;
            assert_eq!(
                supervisor.tick(now),
                SupervisorTick::Stopped {
                    reason: StopReason::RestartsExhausted
                }
            );
            assert_eq!(supervisor.host().spawns, 5);
            assert_eq!(supervisor.host().destroys, 6);
            assert!(!supervisor.model().is_running());
            assert_eq!(
                supervisor.tick(now + 1),
                SupervisorTick::Stopped {
                    reason: StopReason::RestartsExhausted
                }
            );
        }

        #[test]
        fn supervisor_loop_stops_when_the_group_cannot_be_destroyed() {
            let mut supervisor = SupervisorLoop::new(MockHost::HEALTHY);
            assert!(supervisor.model_mut().add_member(7));
            assert!(supervisor.model_mut().add_member(8));
            supervisor.host_mut().alive = false;
            supervisor.host_mut().destroy_ok = false;
            assert_eq!(
                supervisor.tick(1),
                SupervisorTick::Stopped {
                    reason: StopReason::GroupDestroyFailed
                }
            );
            assert_eq!(supervisor.host().destroys, 1);
            assert_eq!(supervisor.host().spawns, 0);
            assert_eq!(
                supervisor.model().member_count(),
                2,
                "a failed destruction keeps the snapshot"
            );
        }

        #[test]
        fn supervisor_loop_bounds_failed_spawns_without_publishing() {
            let mut supervisor = SupervisorLoop::new(MockHost::HEALTHY);
            supervisor.host_mut().alive = false;
            assert_eq!(
                supervisor.tick(0),
                SupervisorTick::Restarting {
                    epoch: 2,
                    delay_ms: 10
                }
            );
            supervisor.host_mut().spawn_ok = false;
            let mut attempts = 0;
            let mut now = 1;
            loop {
                now += 1;
                match supervisor.tick(now) {
                    SupervisorTick::Restarting { .. } => attempts += 1,
                    SupervisorTick::Stopped { reason } => {
                        assert_eq!(reason, StopReason::RestartsExhausted);
                        break;
                    }
                    other => panic!("unexpected tick: {other:?}"),
                }
                assert!(now < 50, "spawn retries must be bounded");
            }
            assert_eq!(attempts, 4, "four retries after the first pending spawn");
            assert_eq!(supervisor.host().spawns, 5, "five failed spawn attempts");
            assert_eq!(supervisor.model().epoch(), 1, "no new instance published");
        }

        #[test]
        fn supervisor_loop_is_idle_while_the_manager_is_healthy() {
            let mut supervisor = SupervisorLoop::new(MockHost::HEALTHY);
            for now in 0..4 {
                assert_eq!(supervisor.tick(now), SupervisorTick::Running { epoch: 1 });
            }
            assert_eq!(supervisor.host().destroys, 0);
            assert_eq!(supervisor.host().spawns, 0);
        }

        #[test]
        fn supervisor_loop_resets_the_budget_only_after_readiness() {
            let mut supervisor = SupervisorLoop::new(MockHost::HEALTHY);
            supervisor.host_mut().ready = false;
            assert!(matches!(
                supervisor.tick(0),
                SupervisorTick::Running { epoch: 1 }
            ));
            supervisor.host_mut().alive = false;
            assert!(matches!(
                supervisor.tick(1),
                SupervisorTick::Restarting { .. }
            ));
            assert_eq!(supervisor.model().restarts(), 1);
            assert!(matches!(
                supervisor.tick(2),
                SupervisorTick::Restarted { .. }
            ));
            assert_eq!(
                supervisor.model().restarts(),
                1,
                "a spawn alone does not reset the streak"
            );
            supervisor.host_mut().ready = true;
            assert_eq!(supervisor.tick(3), SupervisorTick::Running { epoch: 2 });
            assert_eq!(
                supervisor.model().restarts(),
                0,
                "readiness resets the streak"
            );
        }

        fn cookie(id: u32, generation: u32) -> u64 {
            u64::from(id) | (u64::from(generation) << 32)
        }

        fn confirm_both(
            drivers: &mut DriverSupervisor,
            slot: usize,
            epoch: u32,
        ) -> Option<DriverEvent> {
            let first = drivers.confirm_device_stopped(slot, epoch);
            assert!(first.is_none(), "one confirmation alone must not release");
            assert!(
                !drivers.resources_reusable(slot)
                    || drivers.phase(slot) == Some(DriverPhase::AwaitingBind)
            );
            drivers.confirm_dma_invalidated(slot, epoch)
        }

        #[test]
        fn driver_death_blocks_old_instance_and_requires_both_confirmations() {
            let mut drivers = DriverSupervisor::new();
            let old = cookie(8, 1);
            assert!(drivers.bind_instance(0, 1, old, 0).is_ok());
            assert!(drivers.on_instance_ready(0, 1, old, 0));
            assert_eq!(drivers.route_request(0, 1, old), Ok(()));
            assert_eq!(drivers.complete_request(0, 1, old), Ok(()));
            assert_eq!(drivers.progress(0), 1);

            assert_eq!(
                drivers.observe_cookie(0, Some(old), 1),
                None,
                "same cookie is alive"
            );
            let event = drivers.observe_cookie(0, None, 2);
            assert_eq!(event, Some(DriverEvent::Quiesce { slot: 0, epoch: 1 }));
            assert!(!drivers.accepts_request(0, 1, old));
            assert!(!drivers.accepts_submission(0, 1, old));
            assert_eq!(drivers.pending_settlement(0), Some(1));
            assert!(!drivers.resources_reusable(0));
            assert_eq!(
                drivers.route_request(0, 1, old),
                Err(DriverRefusal::Dead),
                "old instance must not receive new requests"
            );
            assert_eq!(
                drivers.complete_request(0, 1, old),
                Err(DriverRefusal::Quiescing)
            );
            let new = cookie(8, 2);
            assert_eq!(
                drivers.bind_instance(0, 2, new, 3),
                Err(DriverRefusal::BindNotReady),
                "no reuse or binding before confirmations"
            );
            assert_eq!(drivers.confirm_device_stopped(0, 1), None);
            assert!(!drivers.resources_reusable(0));
            assert_eq!(
                drivers.bind_instance(0, 2, new, 4),
                Err(DriverRefusal::BindNotReady)
            );
            let bind = drivers.confirm_dma_invalidated(0, 1);
            assert_eq!(
                bind,
                Some(DriverEvent::Bind {
                    slot: 0,
                    epoch: 2,
                    delay_ms: 10
                })
            );
            assert!(drivers.resources_reusable(0));
            assert_eq!(drivers.bind_instance(0, 2, new, 5), Ok(()));
            // 数值 id 相同但代次不同：旧 cookie 不命中新实例。
            assert!(!drivers.accepts_request(0, 2, old));
            assert!(drivers.accepts_request(0, 2, new));
            assert_eq!(
                drivers.route_request(0, 2, old),
                Err(DriverRefusal::StaleCookie)
            );
            assert_eq!(
                drivers.route_request(0, 1, old),
                Err(DriverRefusal::StaleEpoch)
            );
            assert_eq!(drivers.route_request(0, 2, new), Ok(()));
            assert_eq!(
                drivers.complete_request(0, 2, old),
                Err(DriverRefusal::StaleCookie)
            );
            // 旧资源归属 epoch 不匹配新绑定。
            assert!(drivers.accepts_resource(0, 2, new, 2));
            assert!(!drivers.accepts_resource(0, 2, new, 1));
            assert_eq!(drivers.retired(0), Some((1, old)));
        }

        #[test]
        fn reused_incarnation_cookie_or_stale_epoch_binding_is_refused() {
            let mut drivers = DriverSupervisor::new();
            let first = cookie(8, 1);
            assert!(drivers.bind_instance(0, 1, first, 0).is_ok());
            assert!(matches!(
                drivers.on_instance_death(0, 1, first, 1),
                Some(DriverEvent::Quiesce { .. })
            ));
            assert_eq!(
                confirm_both(&mut drivers, 0, 1),
                Some(DriverEvent::Bind {
                    slot: 0,
                    epoch: 2,
                    delay_ms: 10
                })
            );
            assert_eq!(
                drivers.bind_instance(0, 2, first, 2),
                Err(DriverRefusal::DuplicateInstance),
                "same cookie must not be rebound"
            );
            assert_eq!(
                drivers.bind_instance(0, 3, cookie(8, 2), 2),
                Err(DriverRefusal::StaleEpoch)
            );
            assert_eq!(
                drivers.bind_instance(0, 2, 0, 2),
                Err(DriverRefusal::StaleCookie)
            );
            assert!(drivers.bind_instance(0, 2, cookie(8, 2), 2).is_ok());
            assert_eq!(
                drivers.bind_instance(0, 2, cookie(8, 3), 3),
                Err(DriverRefusal::DuplicateInstance),
                "a running binding cannot be replaced without death"
            );
        }

        #[test]
        fn failed_takeover_preserves_pending_work_and_cancels_a_refused_bind() {
            let mut drivers = DriverSupervisor::new();
            let old = cookie(8, 1);
            drivers.bind_instance(0, 1, old, 0).unwrap();
            drivers.on_instance_death(0, 1, old, 0);
            assert_eq!(
                drivers.fail_takeover(0),
                Some(DriverEvent::Isolated { slot: 0, epoch: 1 })
            );
            assert_eq!(drivers.pending_settlement(0), Some(1));
            assert!(!drivers.resources_reusable(0));
            assert_eq!(drivers.fail_takeover(0), None);
            drivers.confirm_device_stopped(0, 1);
            assert!(matches!(
                drivers.confirm_dma_invalidated(0, 1),
                Some(DriverEvent::Bind { epoch: 2, .. })
            ));
            assert!(drivers.bind_instance(0, 1, old, 1).is_err());
            assert_eq!(
                drivers.fail_takeover(0),
                Some(DriverEvent::Stopped {
                    slot: 0,
                    reason: DriverStopReason::TakeoverFailed
                })
            );
            assert_eq!(drivers.pending_settlement(0), None);
            let count = drivers.audit_len();
            assert_eq!(drivers.fail_takeover(0), None);
            assert_eq!(drivers.confirm_dma_invalidated(0, 1), None);
            assert_eq!(drivers.audit_len(), count);
            assert_eq!(
                drivers.bind_instance(0, 2, cookie(8, 2), 2),
                Err(DriverRefusal::Stopped)
            );
        }

        #[test]
        fn confirmation_timeout_isolates_resources_and_late_confirmations_still_settle() {
            let mut drivers = DriverSupervisor::new();
            let old = cookie(8, 1);
            assert!(drivers.bind_instance(0, 1, old, 0).is_ok());
            assert_eq!(
                drivers.on_instance_death(0, 1, old, 0),
                Some(DriverEvent::Quiesce { slot: 0, epoch: 1 })
            );
            assert_eq!(drivers.poll(0, 999), None);
            assert_eq!(
                drivers.poll(0, 1_000),
                Some(DriverEvent::Isolated { slot: 0, epoch: 1 })
            );
            assert_eq!(drivers.poll(0, 2_000), None, "isolation reported once");
            assert_eq!(drivers.phase(0), Some(DriverPhase::Isolated));
            assert_eq!(drivers.pending_settlement(0), Some(1));
            assert!(!drivers.resources_reusable(0));
            assert_eq!(
                drivers.route_request(0, 1, old),
                Err(DriverRefusal::Isolated)
            );
            assert_eq!(DriverRefusal::Isolated.outcome(), DriverOutcome::Unknown);
            assert_eq!(
                drivers.bind_instance(0, 2, cookie(8, 2), 1_001),
                Err(DriverRefusal::BindNotReady),
                "isolated resources must not be reused"
            );
            let audit_before = drivers.audit_len();
            assert_eq!(drivers.confirm_device_stopped(0, 1), None);
            assert_eq!(
                drivers.confirm_device_stopped(0, 1),
                None,
                "duplicate confirmation is idempotent"
            );
            assert_eq!(drivers.audit_len(), audit_before + 1, "no duplicate audit");
            assert_eq!(
                drivers.confirm_dma_invalidated(0, 1),
                Some(DriverEvent::Bind {
                    slot: 0,
                    epoch: 2,
                    delay_ms: 10
                })
            );
            assert!(drivers.resources_reusable(0));
            assert_eq!(drivers.pending_settlement(0), None);
            assert!(drivers.bind_instance(0, 2, cookie(8, 2), 1_002).is_ok());
        }

        #[test]
        fn repeated_driver_failures_exhaust_the_budget_and_stop_with_audit() {
            let mut drivers = DriverSupervisor::new();
            let mut now = 0;
            let mut epoch = 1;
            let mut current = cookie(8, 1);
            for expected in 2..=6u32 {
                assert!(
                    drivers.bind_instance(0, epoch, current, now).is_ok(),
                    "bind epoch {epoch}"
                );
                assert_eq!(
                    drivers.on_instance_death(0, epoch, current, now),
                    Some(DriverEvent::Quiesce { slot: 0, epoch })
                );
                assert_eq!(
                    confirm_both(&mut drivers, 0, epoch),
                    Some(DriverEvent::Bind {
                        slot: 0,
                        epoch: expected,
                        delay_ms: 10u32 << (expected - 2)
                    })
                );
                epoch = expected;
                current = cookie(8, expected);
                now += 1;
            }
            assert!(drivers.bind_instance(0, epoch, current, now).is_ok());
            assert_eq!(drivers.restarts(0), 5);
            assert_eq!(
                drivers.on_instance_death(0, epoch, current, now),
                Some(DriverEvent::Quiesce { slot: 0, epoch: 6 })
            );
            assert_eq!(
                confirm_both(&mut drivers, 0, epoch),
                Some(DriverEvent::Stopped {
                    slot: 0,
                    reason: DriverStopReason::RestartsExhausted
                })
            );
            assert_eq!(drivers.phase(0), Some(DriverPhase::Stopped));
            assert_eq!(drivers.restarts(0), 5, "budget is never expanded");
            assert_eq!(
                drivers.on_instance_death(0, epoch, current, now + 1),
                None,
                "no transition after bounded stop"
            );
            assert_eq!(
                drivers.bind_instance(0, 7, cookie(8, 7), now + 1),
                Err(DriverRefusal::Stopped)
            );
            let audits: [DriverAuditKind; 64] = {
                let mut out = [DriverAuditKind::Bound; 64];
                for (index, slot) in out.iter_mut().enumerate().take(drivers.audit_len()) {
                    *slot = drivers.audit(index).expect("in range").kind;
                }
                out
            };
            let scheduled = audits[..drivers.audit_len()]
                .iter()
                .filter(|kind| **kind == DriverAuditKind::RestartScheduled)
                .count();
            assert_eq!(scheduled, 5);
            assert_eq!(
                audits[drivers.audit_len() - 1],
                DriverAuditKind::BindRefused
            );
            assert!(
                drivers.audit_len() < MAX_DRIVER_AUDIT,
                "full budget cycle fits within bounded audit capacity"
            );
            assert_eq!(
                audits[drivers.audit_len() - 2],
                DriverAuditKind::ResourcesReusable
            );
            assert_eq!(
                audits[drivers.audit_len() - 3],
                DriverAuditKind::DmaInvalidated
            );
        }

        #[test]
        fn readiness_resets_the_driver_budget_and_deadline() {
            let mut drivers = DriverSupervisor::new();
            let first = cookie(8, 1);
            assert!(drivers.bind_instance(0, 1, first, 0).is_ok());
            assert!(matches!(
                drivers.on_instance_death(0, 1, first, 0),
                Some(DriverEvent::Quiesce { .. })
            ));
            assert!(matches!(
                confirm_both(&mut drivers, 0, 1),
                Some(DriverEvent::Bind { epoch: 2, .. })
            ));
            let second = cookie(8, 2);
            let external = cookie(12, 1);
            assert!(drivers.bind_instance(0, 2, second, 1).is_ok());
            assert_eq!(drivers.restarts(0), 1, "spawn alone does not reset");
            // 探针结束不代表服务可用：预算仍保留。
            assert!(drivers.on_instance_ready(0, 2, second, 2));
            assert!(!drivers.service_ready(0));
            assert_eq!(drivers.restarts(0), 1, "probe end alone does not reset");
            // 外部请求完成前：worker 自读/零 cookie/旧实例均不计入。
            assert!(!drivers.on_service_ready(0, 2, second, second, 2));
            assert!(!drivers.on_service_ready(0, 2, second, 0, 2));
            assert!(!drivers.on_service_ready(0, 1, first, external, 2));
            assert_eq!(drivers.restarts(0), 1);
            // 探针结束后外部非 worker 客户端经当前 epoch 完成新请求：唯一清零点。
            assert!(drivers.on_service_ready(0, 2, second, external, 3));
            assert!(drivers.service_ready(0));
            assert_eq!(drivers.restarts(0), 0);
            assert!(
                !drivers.on_service_ready(0, 2, second, external, 3),
                "duplicate external completion does not add audit or reset again"
            );
            assert!(
                !drivers.on_instance_ready(0, 2, second, 3),
                "probe end once"
            );
            assert!(!drivers.on_instance_ready(0, 1, first, 3));
            assert_eq!(
                drivers.on_instance_death(0, 2, second, 500),
                Some(DriverEvent::Quiesce { slot: 0, epoch: 2 })
            );
            assert_eq!(
                confirm_both(&mut drivers, 0, 2),
                Some(DriverEvent::Bind {
                    slot: 0,
                    epoch: 3,
                    delay_ms: 10
                }),
                "backoff restarts from base after service ready"
            );
        }

        #[test]
        fn probe_end_without_external_request_exhausts_the_budget() {
            let mut drivers = DriverSupervisor::new();
            let mut now = 0u64;
            let mut epoch = 1u32;
            let mut current = cookie(8, 1);
            // 每轮都“探针成功结束”但无外部客户端完成新请求（ServiceReady），
            // 预算照常递减到 RestartsExhausted。
            for expected in 1..=6u32 {
                assert!(drivers.bind_instance(0, epoch, current, now).is_ok());
                assert!(drivers.on_instance_ready(0, epoch, current, now));
                assert!(!drivers.service_ready(0));
                assert!(!drivers.on_service_ready(0, epoch, current, current, now));
                assert_eq!(drivers.restarts(0), expected - 1);
                assert_eq!(
                    drivers.on_instance_death(0, epoch, current, now),
                    Some(DriverEvent::Quiesce { slot: 0, epoch })
                );
                let next = confirm_both(&mut drivers, 0, epoch);
                if expected < 6 {
                    assert_eq!(
                        next,
                        Some(DriverEvent::Bind {
                            slot: 0,
                            epoch: expected + 1,
                            delay_ms: 10u32 << (expected - 1)
                        })
                    );
                    epoch = expected + 1;
                    current = cookie(8, epoch);
                    now += 1;
                } else {
                    assert_eq!(
                        next,
                        Some(DriverEvent::Stopped {
                            slot: 0,
                            reason: DriverStopReason::RestartsExhausted
                        })
                    );
                }
            }
            assert_eq!(drivers.phase(0), Some(DriverPhase::Stopped));
            assert_eq!(drivers.restarts(0), 5, "probe end never resets budget");
            assert_eq!(
                drivers.bind_instance(0, 7, cookie(8, 7), now + 1),
                Err(DriverRefusal::Stopped)
            );
        }

        #[test]
        fn overlapping_revocation_blocks_rebind_while_the_other_domain_progresses() {
            let mut drivers = DriverSupervisor::new();
            let old = cookie(8, 1);
            assert!(drivers.bind_instance(0, 1, old, 0).is_ok());
            assert!(matches!(
                drivers.on_instance_death(0, 1, old, 0),
                Some(DriverEvent::Quiesce { .. })
            ));
            assert!(matches!(
                confirm_both(&mut drivers, 0, 1),
                Some(DriverEvent::Bind { epoch: 2, .. })
            ));
            // 另一域独立绑定并持续完成请求。
            let other = cookie(9, 1);
            assert!(drivers.bind_instance(1, 1, other, 0).is_ok());
            // 撤销在飞：旧句柄/票证撤销与新实例重绑并发。
            assert_eq!(drivers.begin_revocation(0, 1, old), Ok(()));
            assert!(drivers.revocation_pending(0));
            let new = cookie(8, 2);
            assert_eq!(
                drivers.bind_instance(0, 2, new, 1),
                Err(DriverRefusal::RevocationPending),
                "rebind overlaps revocation -> explicit failure"
            );
            assert_eq!(
                drivers.route_request(0, 1, old),
                Err(DriverRefusal::StaleEpoch)
            );
            assert_eq!(drivers.route_request(1, 1, other), Ok(()));
            assert_eq!(drivers.complete_request(1, 1, other), Ok(()));
            assert_eq!(drivers.progress(1), 1, "unrelated domain keeps progressing");
            assert_eq!(drivers.confirm_revocation(0, 1, old), Ok(()));
            assert!(!drivers.revocation_pending(0));
            assert!(drivers.bind_instance(0, 2, new, 2).is_ok());
            assert_eq!(drivers.route_request(1, 1, other), Ok(()));
            assert_eq!(drivers.complete_request(1, 1, other), Ok(()));
            assert_eq!(drivers.progress(1), 2);
            // 新实例生效后，旧代次请求/完成仍被拒；迟到撤销只作用于旧代次。
            assert_eq!(
                drivers.route_request(0, 1, old),
                Err(DriverRefusal::StaleEpoch)
            );
            assert_eq!(
                drivers.complete_request(0, 2, old),
                Err(DriverRefusal::StaleCookie)
            );
            assert_eq!(drivers.route_request(0, 2, new), Ok(()));
            assert_eq!(drivers.begin_revocation(0, 1, old), Ok(()));
            assert_eq!(
                drivers.route_request(0, 2, new),
                Ok(()),
                "new instance untouched"
            );
            assert_eq!(
                drivers.confirm_revocation(0, 2, new),
                Err(DriverRefusal::StaleEpoch)
            );
            assert_eq!(drivers.confirm_revocation(0, 1, old), Ok(()));
            assert_eq!(drivers.route_request(0, 2, new), Ok(()));
        }

        #[test]
        fn manager_death_blocks_driver_ops_and_new_manager_binds_after_confirmations() {
            let mut supervisor = ManagerSupervisor::new();
            let first = cookie(8, 1);
            assert!(
                supervisor
                    .drivers_mut()
                    .bind_instance(0, 1, first, 0)
                    .is_ok()
            );
            assert!(supervisor.drivers_mut().on_instance_ready(0, 1, first, 0));
            assert!(supervisor.accepts_driver_operation(1, 0, 1, first));
            assert!(matches!(
                supervisor.on_manager_death(1, 0, DeathSignal::Notified),
                Some(SupervisorEvent::DestroyGroup { epoch: 1 })
            ));
            assert!(!supervisor.accepts_driver_operation(1, 0, 1, first));
            assert_eq!(
                supervisor.drivers_mut().route_request(0, 1, first),
                Err(DriverRefusal::Dead)
            );
            assert!(!supervisor.drivers().resources_reusable(0));
            assert_eq!(
                supervisor
                    .drivers_mut()
                    .bind_instance(0, 2, cookie(8, 2), 1),
                Err(DriverRefusal::BindNotReady)
            );
            assert_eq!(supervisor.drivers_mut().confirm_device_stopped(0, 1), None);
            assert_eq!(
                supervisor.drivers_mut().confirm_dma_invalidated(0, 1),
                Some(DriverEvent::Bind {
                    slot: 0,
                    epoch: 2,
                    delay_ms: 0
                })
            );
            assert!(matches!(
                supervisor.on_group_destroyed(true),
                Some(SupervisorEvent::SpawnManager { epoch: 2, .. })
            ));
            assert!(supervisor.on_manager_spawned(2, 1));
            let second = cookie(8, 2);
            assert!(
                supervisor
                    .drivers_mut()
                    .bind_instance(0, 2, second, 2)
                    .is_ok()
            );
            assert!(supervisor.accepts_driver_operation(2, 0, 2, second));
            assert!(!supervisor.accepts_driver_operation(2, 0, 2, first));
            assert!(!supervisor.accepts_driver_operation(2, 0, 1, first));
            assert!(!supervisor.accepts_driver_operation(1, 0, 2, second));
        }

        #[test]
        fn manager_death_before_worker_activation_blocks_epoch_two_and_keeps_pending_settlement() {
            let mut supervisor = ManagerSupervisor::new();
            let old = cookie(8, 1);
            let worker = cookie(9, 1);
            assert!(supervisor.drivers_mut().bind_instance(0, 1, old, 0).is_ok());
            assert!(supervisor.drivers_mut().on_instance_ready(0, 1, old, 0));
            assert_eq!(
                supervisor.drivers_mut().on_instance_death(0, 1, old, 1),
                Some(DriverEvent::Quiesce { slot: 0, epoch: 1 })
            );
            assert_eq!(supervisor.drivers_mut().confirm_device_stopped(0, 1), None);
            assert_eq!(
                supervisor.drivers_mut().confirm_dma_invalidated(0, 1),
                Some(DriverEvent::Bind {
                    slot: 0,
                    epoch: 2,
                    delay_ms: 10
                })
            );
            // 独立 worker 已绑定 epoch 2，但激活许可尚未发出。
            assert!(
                supervisor
                    .drivers_mut()
                    .bind_instance(0, 2, worker, 2)
                    .is_ok()
            );
            assert!(supervisor.accepts_driver_operation(1, 0, 2, worker));
            assert!(supervisor.drivers().accepts_request(0, 2, worker));
            // 激活前管理器死亡：旧 worker 被立即阻止、资源未释放、待结算保留 epoch 2。
            assert!(matches!(
                supervisor.on_manager_death(1, 3, DeathSignal::Notified),
                Some(SupervisorEvent::DestroyGroup { epoch: 1 })
            ));
            assert!(!supervisor.accepts_driver_operation(1, 0, 2, worker));
            assert!(!supervisor.drivers().accepts_request(0, 2, worker));
            assert_eq!(
                supervisor.drivers_mut().route_request(0, 2, worker),
                Err(DriverRefusal::Dead)
            );
            assert_eq!(supervisor.drivers().pending_settlement(0), Some(2));
            assert!(!supervisor.drivers().resources_reusable(0));
            assert_eq!(
                supervisor.drivers_mut().bind_instance(0, 2, worker, 4),
                Err(DriverRefusal::BindNotReady)
            );
            // 组销毁与重新确认之后才发布下一个 epoch；旧 worker cookie 不得复用。
            assert!(matches!(
                supervisor.on_group_destroyed(true),
                Some(SupervisorEvent::SpawnManager { epoch: 2, .. })
            ));
            assert!(supervisor.on_manager_spawned(2, 5));
            assert_eq!(supervisor.drivers_mut().confirm_device_stopped(0, 2), None);
            assert_eq!(
                supervisor.drivers_mut().confirm_dma_invalidated(0, 2),
                Some(DriverEvent::Bind {
                    slot: 0,
                    epoch: 3,
                    delay_ms: 0
                })
            );
            assert_eq!(
                supervisor.drivers_mut().bind_instance(0, 3, worker, 6),
                Err(DriverRefusal::DuplicateInstance),
                "旧 worker 完整 cookie 不得在新 epoch 绑定"
            );
            let fresh = cookie(9, 2);
            assert!(
                supervisor
                    .drivers_mut()
                    .bind_instance(0, 3, fresh, 6)
                    .is_ok()
            );
            assert!(supervisor.accepts_driver_operation(2, 0, 3, fresh));
            // 旧管理器 epoch、旧 worker 身份与旧 epoch 均不能操作新实例。
            assert!(!supervisor.accepts_driver_operation(1, 0, 3, fresh));
            assert!(!supervisor.accepts_driver_operation(2, 0, 2, worker));
            assert!(!supervisor.drivers().accepts_request(0, 3, worker));
        }

        #[test]
        fn driver_audit_capacity_fails_closed_without_silent_drop() {
            let mut drivers = DriverSupervisor::new();
            let live = cookie(8, 1);
            assert!(drivers.bind_instance(0, 1, live, 0).is_ok());
            let mut refusals = 0;
            for _ in 0..(MAX_DRIVER_AUDIT * 2) {
                match drivers.route_request(0, 1, cookie(8, 99)) {
                    Err(DriverRefusal::StaleCookie) => refusals += 1,
                    Err(DriverRefusal::AuditFull) => break,
                    other => panic!("unexpected route result: {other:?}"),
                }
            }
            assert_eq!(refusals, MAX_DRIVER_AUDIT - 1);
            assert!(drivers.audit_len() <= MAX_DRIVER_AUDIT);
            assert_eq!(
                drivers.route_request(0, 1, live),
                Ok(()),
                "valid current requests are unaffected by refusal audit"
            );
            assert_eq!(DriverRefusal::AuditFull.outcome(), DriverOutcome::Failed);
            assert_eq!(
                drivers.complete_request(0, 1, cookie(8, 99)),
                Err(DriverRefusal::AuditFull),
                "audit writes fail closed once full"
            );
            assert_eq!(drivers.progress(0), 0, "refused completion does not count");
        }

        #[test]
        fn supervisor_loop_blocks_driver_ops_on_manager_death_and_rebinds_after_confirmations() {
            let mut supervisor = SupervisorLoop::new(MockHost::HEALTHY);
            let first = cookie(8, 1);
            assert!(
                supervisor
                    .model_mut()
                    .drivers_mut()
                    .bind_instance(0, 1, first, 0)
                    .is_ok()
            );
            assert!(
                supervisor
                    .model_mut()
                    .drivers_mut()
                    .on_instance_ready(0, 1, first, 0)
            );
            assert_eq!(supervisor.tick(0), SupervisorTick::Running { epoch: 1 });
            assert!(supervisor.model().accepts_driver_operation(1, 0, 1, first));
            supervisor.host_mut().alive = false;
            // 管理器死亡：监督者销毁旧组，旧驱动实例立刻被阻止且资源未释放。
            assert!(matches!(
                supervisor.tick(10),
                SupervisorTick::Restarting { epoch: 2, .. }
            ));
            assert!(!supervisor.model().accepts_driver_operation(1, 0, 1, first));
            assert_eq!(
                supervisor
                    .model_mut()
                    .drivers_mut()
                    .route_request(0, 1, first),
                Err(DriverRefusal::Dead)
            );
            assert!(!supervisor.model().drivers().resources_reusable(0));
            assert_eq!(
                supervisor
                    .model_mut()
                    .drivers_mut()
                    .confirm_device_stopped(0, 1),
                None
            );
            assert_eq!(
                supervisor
                    .model_mut()
                    .drivers_mut()
                    .confirm_dma_invalidated(0, 1),
                Some(DriverEvent::Bind {
                    slot: 0,
                    epoch: 2,
                    delay_ms: 0
                })
            );
            assert!(matches!(
                supervisor.tick(20),
                SupervisorTick::Restarted { epoch: 2, .. }
            ));
            let second = cookie(8, 2);
            assert!(
                supervisor
                    .model_mut()
                    .drivers_mut()
                    .bind_instance(0, 2, second, 21)
                    .is_ok()
            );
            assert!(supervisor.model().accepts_driver_operation(2, 0, 2, second));
            assert!(!supervisor.model().accepts_driver_operation(2, 0, 2, first));
        }

        #[test]
        fn takeover_requires_real_evidence_and_supervisor_permission_before_new_instance() {
            use crate::driver_recovery::{
                DmaInvalidationEvidence, GateError, ReuseGate, SubmitVerdict, TakeoverRefusal,
                begin_takeover, confirm_takeover,
            };
            let mut drivers = DriverSupervisor::new();
            let old = cookie(8, 1);
            assert!(drivers.bind_instance(0, 1, old, 0).is_ok());
            assert!(drivers.on_instance_ready(0, 1, old, 0));
            // 未收到死亡前不得进入接管决策（不产生 Quiesce/许可）。
            assert_eq!(
                begin_takeover(&mut drivers, 0, 1, cookie(8, 99), 1),
                Err(TakeoverRefusal::DeathNotSignalled)
            );
            assert_eq!(
                begin_takeover(&mut drivers, 0, 1, old, 2),
                Ok(DriverEvent::Quiesce { slot: 0, epoch: 1 })
            );
            // 旧实例在任何重绑/新实例操作前已被监督者阻止。
            assert!(!drivers.accepts_submission(0, 1, old));
            assert!(!drivers.accepts_request(0, 1, old));
            assert_eq!(drivers.route_request(0, 1, old), Err(DriverRefusal::Dead));
            let pending_only = DmaInvalidationEvidence::flush_incomplete(
                crate::driver_recovery::FlushOutcome::Completed,
                crate::driver_recovery::FlushOutcome::Pending,
                true,
            );
            let released = DmaInvalidationEvidence::released(true);
            // 仅有真实 DMA 失效证据、停止读回非 0（0xff）：不产生 Bind 许可、资源不可复用。
            assert_eq!(
                confirm_takeover(&mut drivers, 0, 1, 0xff, released),
                Err(TakeoverRefusal::StopUnconfirmed)
            );
            assert_eq!(drivers.phase(0), Some(DriverPhase::Quiescing));
            assert!(!drivers.resources_reusable(0));
            // 停止读回 0 但 DMA 失效未确认（另一监督者实例）：同样不许可。
            let mut stop_only = DriverSupervisor::new();
            assert!(stop_only.bind_instance(0, 1, old, 0).is_ok());
            assert!(matches!(
                begin_takeover(&mut stop_only, 0, 1, old, 0),
                Ok(DriverEvent::Quiesce { .. })
            ));
            assert_eq!(
                confirm_takeover(&mut stop_only, 0, 1, 0, pending_only),
                Err(TakeoverRefusal::DmaUnconfirmed)
            );
            assert_eq!(stop_only.phase(0), Some(DriverPhase::Quiescing));
            assert!(!stop_only.resources_reusable(0));
            assert_eq!(
                stop_only.bind_instance(0, 2, cookie(8, 2), 3),
                Err(DriverRefusal::BindNotReady),
                "no new instance before both confirmations"
            );
            // 停止证据到达（DMA 之前已确认）后才得到 Bind { epoch: 2 } 许可。
            assert_eq!(confirm_takeover(&mut drivers, 0, 1, 0, released), Ok(2));
            assert_eq!(drivers.phase(0), Some(DriverPhase::AwaitingBind));
            // ReuseGate 同样受真实证据门控，绑定前拒绝新实例提交。
            let mut gate = ReuseGate::new(1, old);
            assert_eq!(
                gate.confirm_from_evidence(0, pending_only),
                Err(GateError::StopUnconfirmed)
            );
            assert!(!gate.proof().reusable());
            assert_eq!(
                gate.bind_new(2, cookie(8, 2)),
                Err(GateError::StopUnconfirmed)
            );
            assert_eq!(
                gate.accepts_submission(2, cookie(8, 2)),
                SubmitVerdict::RejectUnconfirmedStop
            );
            assert!(gate.confirm_from_evidence(0, released).is_ok());
            // 拒绝/超时路径进入隔离：保留待结算且不产生新实例提交。
            let mut isolated = DriverSupervisor::new();
            assert!(isolated.bind_instance(0, 1, old, 0).is_ok());
            assert!(matches!(
                begin_takeover(&mut isolated, 0, 1, old, 0),
                Ok(DriverEvent::Quiesce { .. })
            ));
            assert!(matches!(
                isolated.poll(0, DEFAULT_SETTLE_TIMEOUT_MS),
                Some(DriverEvent::Isolated { slot: 0, epoch: 1 })
            ));
            assert_eq!(isolated.pending_settlement(0), Some(1));
            assert_eq!(
                confirm_takeover(&mut isolated, 0, 1, 0xff, pending_only),
                Err(TakeoverRefusal::DmaUnconfirmed)
            );
            assert!(!isolated.resources_reusable(0));
            assert_eq!(
                isolated.bind_instance(0, 2, cookie(8, 2), DEFAULT_SETTLE_TIMEOUT_MS + 1),
                Err(DriverRefusal::BindNotReady)
            );
            assert!(!isolated.accepts_submission(0, 2, cookie(8, 2)));
        }

        #[test]
        fn independent_worker_instance_is_reauthorized_and_old_resources_miss_it() {
            use crate::driver_recovery::{
                CompletionGate, CompletionVerdict, DmaInvalidationEvidence, DriverInstance,
                GateError, RequestIdentity, ReuseGate, SubmitVerdict, TaskIdentity,
                bind_authorized_instance, classify_late_completion, late_completion_rejected,
                new_instance_identity,
            };
            let old = cookie(8, 1);
            let manager = cookie(4, 1);
            let worker = cookie(8, 2); // 同数值 task id、新 generation：完整 cookie 不同
            assert_eq!(
                new_instance_identity(2, old, old, manager, 1, 0),
                Err(GateError::DuplicateInstance)
            );
            assert_eq!(
                new_instance_identity(2, manager, old, manager, 1, 0),
                Err(GateError::DuplicateInstance)
            );
            assert_eq!(
                new_instance_identity(2, worker, old, 0, 1, 0),
                Err(GateError::InvalidCookie)
            );
            assert_eq!(
                new_instance_identity(1, worker, old, manager, 1, 0),
                Err(GateError::StaleEpoch)
            );
            let identity = new_instance_identity(2, worker, old, manager, 3, 9).unwrap();
            assert_eq!(identity.instance_epoch, 2);
            assert_eq!(identity.task, TaskIdentity::from_cookie(worker));
            assert_eq!(identity.domain_id, 3);
            assert_eq!(identity.audit_seq, 9);
            let released = DmaInvalidationEvidence::released(true);
            let mut gate = ReuseGate::new(1, old);
            assert!(gate.confirm_from_evidence(0, released).is_ok());
            assert_eq!(
                bind_authorized_instance(&mut gate, 2, manager, old, manager),
                Err(GateError::DuplicateInstance),
                "管理器自身身份不得绑定 epoch 2"
            );
            assert_eq!(
                bind_authorized_instance(&mut gate, 2, old, old, manager),
                Err(GateError::DuplicateInstance)
            );
            assert!(bind_authorized_instance(&mut gate, 2, worker, old, manager).is_ok());
            assert_eq!(gate.accepts_submission(2, worker), SubmitVerdict::Accept);
            assert_eq!(
                gate.accepts_submission(1, old),
                SubmitVerdict::RejectOldInstance
            );
            let mut drivers = DriverSupervisor::new();
            assert!(drivers.bind_instance(0, 1, old, 0).is_ok());
            assert!(matches!(
                drivers.on_instance_death(0, 1, old, 1),
                Some(DriverEvent::Quiesce { .. })
            ));
            assert_eq!(
                confirm_both(&mut drivers, 0, 1),
                Some(DriverEvent::Bind {
                    slot: 0,
                    epoch: 2,
                    delay_ms: 10
                })
            );
            assert_eq!(
                drivers.bind_instance(0, 2, old, 2),
                Err(DriverRefusal::DuplicateInstance)
            );
            assert!(drivers.bind_instance(0, 2, worker, 2).is_ok());
            assert!(drivers.on_instance_ready(0, 2, worker, 2));
            assert_eq!(drivers.route_request(0, 2, worker), Ok(()));
            assert_eq!(
                drivers.route_request(0, 2, old),
                Err(DriverRefusal::StaleCookie)
            );
            assert_eq!(
                drivers.route_request(0, 2, manager),
                Err(DriverRefusal::StaleCookie)
            );
            assert_eq!(
                drivers.route_request(0, 1, old),
                Err(DriverRefusal::StaleEpoch)
            );
            assert_eq!(
                drivers.complete_request(0, 2, old),
                Err(DriverRefusal::StaleCookie)
            );
            assert!(drivers.accepts_resource(0, 2, worker, 2));
            assert!(!drivers.accepts_resource(0, 2, worker, 1));
            assert!(!drivers.accepts_resource(0, 2, manager, 2));
            assert_eq!(drivers.retired(0), Some((1, old)));
            let new_identity = DriverInstance {
                instance_epoch: 2,
                task: TaskIdentity::from_cookie(worker),
                bdf: 0x20,
                domain_id: 3,
                quota_domain: worker,
                audit_seq: 9,
            };
            let mut completion = CompletionGate::new(new_identity, 2);
            let verdict = classify_late_completion(&mut completion, old, 1, 5);
            assert_eq!(verdict, CompletionVerdict::RejectStaleGeneration);
            assert!(late_completion_rejected(verdict));
            assert_eq!(
                completion.observe(RequestIdentity {
                    instance_cookie: worker,
                    queue_generation: 2,
                    head: 5
                }),
                CompletionVerdict::RejectUnknownHead,
                "old completion did not arm/consume a new request"
            );
        }

        #[test]
        fn revocation_in_flight_blocks_bind_and_old_permission_never_revives() {
            let mut drivers = DriverSupervisor::new();
            let live = cookie(8, 1);
            assert!(drivers.bind_instance(0, 1, live, 0).is_ok());
            assert!(drivers.on_instance_ready(0, 1, live, 0));
            assert_eq!(drivers.route_request(0, 1, live), Ok(()));
            assert_eq!(drivers.begin_revocation(0, 1, live), Ok(()));
            assert!(drivers.revocation_pending(0));
            assert!(!drivers.accepts_request(0, 1, live));
            assert_eq!(
                drivers.route_request(0, 1, live),
                Err(DriverRefusal::RevocationPending)
            );
            assert_eq!(
                drivers.complete_request(0, 1, live),
                Err(DriverRefusal::RevocationPending)
            );
            assert_eq!(
                DriverRefusal::RevocationPending.outcome(),
                DriverOutcome::Failed
            );
            let audit_before = drivers.audit_len();
            assert_eq!(drivers.begin_revocation(0, 1, live), Ok(()));
            assert_eq!(
                drivers.audit_len(),
                audit_before,
                "same target is idempotent"
            );
            assert_eq!(
                drivers.begin_revocation(0, 2, cookie(8, 2)),
                Err(DriverRefusal::StaleEpoch),
                "a non-current, non-retired target is rejected"
            );
            // 撤销确认后旧权限不得复活；运行中的被撤销实例不能被直接替换。
            assert_eq!(drivers.confirm_revocation(0, 1, live), Ok(()));
            assert!(!drivers.revocation_pending(0));
            assert!(!drivers.accepts_request(0, 1, live));
            assert_eq!(
                drivers.route_request(0, 1, live),
                Err(DriverRefusal::RevocationPending)
            );
            assert_eq!(
                drivers.bind_instance(0, 2, cookie(8, 2), 1),
                Err(DriverRefusal::DuplicateInstance)
            );
            assert!(matches!(
                drivers.on_instance_death(0, 1, live, 2),
                Some(DriverEvent::Quiesce { .. })
            ));
            assert_eq!(
                drivers.bind_instance(0, 2, cookie(8, 2), 3),
                Err(DriverRefusal::BindNotReady)
            );
            assert_eq!(
                confirm_both(&mut drivers, 0, 1),
                Some(DriverEvent::Bind {
                    slot: 0,
                    epoch: 2,
                    delay_ms: 10
                })
            );
            assert!(drivers.bind_instance(0, 2, cookie(8, 2), 4).is_ok());
            assert_eq!(drivers.route_request(0, 2, cookie(8, 2)), Ok(()));
            // 旧代次迟到撤销只作用于旧代次，不触碰新实例；在飞时第二目标显式失败。
            assert_eq!(drivers.begin_revocation(0, 1, live), Ok(()));
            assert_eq!(
                drivers.begin_revocation(0, 2, cookie(8, 2)),
                Err(DriverRefusal::RevocationPending),
                "a second in-flight revocation target is refused, not silently accepted"
            );
            assert_eq!(drivers.route_request(0, 2, cookie(8, 2)), Ok(()));
            assert_eq!(drivers.complete_request(0, 2, cookie(8, 2)), Ok(()));
            assert_eq!(drivers.confirm_revocation(0, 1, live), Ok(()));
            assert_eq!(drivers.route_request(0, 2, cookie(8, 2)), Ok(()));
        }

        #[test]
        fn repeated_faults_with_revocation_keep_other_domain_progress_and_stop_boundedly() {
            let mut drivers = DriverSupervisor::new();
            let other = cookie(11, 1);
            assert!(drivers.bind_instance(1, 1, other, 0).is_ok());
            assert!(drivers.on_instance_ready(1, 1, other, 0));
            let mut progress = 0u64;
            let mut now = 0u64;
            let mut epoch = 1u32;
            let mut current = cookie(8, 1);
            for expected in 2..=6u32 {
                assert!(drivers.bind_instance(0, epoch, current, now).is_ok());
                assert_eq!(
                    drivers.on_instance_death(0, epoch, current, now),
                    Some(DriverEvent::Quiesce { slot: 0, epoch })
                );
                // 另一域在故障窗口内持续完成独立请求。
                assert_eq!(drivers.route_request(1, 1, other), Ok(()));
                assert_eq!(drivers.complete_request(1, 1, other), Ok(()));
                progress += 1;
                assert_eq!(drivers.progress(1), progress);
                assert_eq!(drivers.progress(0), 0);
                assert_eq!(
                    confirm_both(&mut drivers, 0, epoch),
                    Some(DriverEvent::Bind {
                        slot: 0,
                        epoch: expected,
                        delay_ms: 10u32 << (expected - 2)
                    })
                );
                assert_eq!(drivers.route_request(1, 1, other), Ok(()));
                assert_eq!(drivers.complete_request(1, 1, other), Ok(()));
                progress += 1;
                assert_eq!(drivers.progress(1), progress);
                epoch = expected;
                current = cookie(8, expected);
                now += 1;
            }
            assert!(drivers.bind_instance(0, epoch, current, now).is_ok());
            assert_eq!(drivers.begin_revocation(0, epoch, current), Ok(()));
            assert_eq!(
                drivers.on_instance_death(0, epoch, current, now),
                Some(DriverEvent::Quiesce { slot: 0, epoch })
            );
            assert_eq!(
                confirm_both(&mut drivers, 0, epoch),
                Some(DriverEvent::Stopped {
                    slot: 0,
                    reason: DriverStopReason::RestartsExhausted
                })
            );
            assert_eq!(drivers.phase(0), Some(DriverPhase::Stopped));
            assert_eq!(drivers.restarts(0), 5, "budget is never expanded");
            assert_eq!(drivers.pending_settlement(0), None);
            let audit_at_stop = drivers.audit_len();
            assert_eq!(drivers.confirm_device_stopped(0, epoch), None);
            assert_eq!(drivers.confirm_dma_invalidated(0, epoch), None);
            assert_eq!(drivers.on_instance_death(0, epoch, current, now + 10), None);
            assert_eq!(
                drivers.audit_len(),
                audit_at_stop,
                "no duplicate settlement audit after stop"
            );
            let mut scheduled = 0;
            let mut stopped = 0;
            for index in 0..drivers.audit_len() {
                match drivers.audit(index).expect("in range").kind {
                    DriverAuditKind::RestartScheduled => scheduled += 1,
                    DriverAuditKind::Stopped => stopped += 1,
                    _ => {}
                }
            }
            assert_eq!(scheduled, 5);
            assert_eq!(stopped, 1);
            assert_eq!(drivers.retired(0), Some((5, cookie(8, 5))));
            assert_eq!(
                drivers.bind_instance(0, 7, cookie(8, 7), now + 11),
                Err(DriverRefusal::Stopped)
            );
            assert_eq!(drivers.route_request(1, 1, other), Ok(()));
            assert_eq!(drivers.complete_request(1, 1, other), Ok(()));
            assert_eq!(drivers.progress(1), progress + 1);
        }

        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        struct SmpRoundRecord {
            cpus: u8,
            epoch: u32,
            restarts: u32,
            backoff_ms: u32,
            settle_deadline_ms: u64,
            stop_reason: Option<DriverStopReason>,
        }

        #[test]
        fn smp_two_and_four_vcpu_revocation_rebind_repeated_death_matrix_is_bounded() {
            for cpus in [2u8, 4u8] {
                let mut drivers = DriverSupervisor::new();
                let other = cookie(11, 1);
                assert!(drivers.bind_instance(1, 1, other, 0).is_ok());
                assert!(drivers.on_instance_ready(1, 1, other, 0));
                let mut other_progress = 0u64;
                let mut records = [SmpRoundRecord::default(); 6];
                let mut record_count = 0usize;
                let mut epoch = 1u32;
                let mut current = cookie(8, 1);
                let mut now = 100u64;
                assert!(drivers.bind_instance(0, epoch, current, now).is_ok());
                assert!(drivers.on_instance_ready(0, epoch, current, now));
                for _ in 0..6 {
                    assert_eq!(
                        drivers.begin_revocation_targets(0, epoch, current, cpus),
                        Ok(())
                    );
                    let targets = drivers.revocation_targets(0).expect("targets recorded");
                    assert_eq!(targets.target_mask(), ((1u16 << cpus) - 1) as u8);
                    assert!(!targets.all_confirmed() && !targets.reuse_allowed());
                    assert!(!drivers.accepts_request(0, epoch, current));
                    if epoch == 1 {
                        assert_eq!(
                            drivers.route_request(0, epoch, current),
                            Err(DriverRefusal::RevocationPending)
                        );
                    }
                    assert_eq!(
                        drivers.on_instance_death(0, epoch, current, now),
                        Some(DriverEvent::Quiesce { slot: 0, epoch })
                    );
                    let deadline = drivers.settle_deadline_ms(0).expect("deadline recorded");
                    assert_eq!(deadline, now + DEFAULT_SETTLE_TIMEOUT_MS);
                    assert_eq!(drivers.pending_settlement(0), Some(epoch));
                    assert!(!drivers.resources_reusable(0));
                    // 另一域在确认等待窗口内持续完成请求。
                    assert_eq!(drivers.route_request(1, 1, other), Ok(()));
                    assert_eq!(drivers.complete_request(1, 1, other), Ok(()));
                    other_progress += 1;
                    assert_eq!(drivers.progress(1), other_progress);
                    // 代表性一轮覆盖确认超时隔离：只报告一次，期限保留，期间不可复用。
                    if epoch == 2 {
                        assert_eq!(drivers.poll(0, deadline - 1), None);
                        assert_eq!(
                            drivers.poll(0, deadline),
                            Some(DriverEvent::Isolated { slot: 0, epoch })
                        );
                        assert_eq!(drivers.poll(0, deadline + 500), None);
                        assert_eq!(drivers.settle_deadline_ms(0), Some(deadline));
                        assert_eq!(drivers.pending_settlement(0), Some(epoch));
                        assert!(!drivers.resources_reusable(0));
                        assert_eq!(drivers.route_request(1, 1, other), Ok(()));
                        assert_eq!(drivers.complete_request(1, 1, other), Ok(()));
                        other_progress += 1;
                        assert_eq!(drivers.progress(1), other_progress);
                    }
                    let settled = confirm_both(&mut drivers, 0, epoch);
                    assert_eq!(drivers.settle_deadline_ms(0), None);
                    let restarts = drivers.restarts(0);
                    assert_eq!(restarts, epoch.min(5));
                    if epoch <= 5 {
                        let expected_next = epoch + 1;
                        let backoff = 10u32 << (epoch - 1);
                        assert_eq!(
                            settled,
                            Some(DriverEvent::Bind {
                                slot: 0,
                                epoch: expected_next,
                                delay_ms: backoff
                            })
                        );
                        let next_cookie = cookie(8, expected_next);
                        let mut seen = 0u8;
                        for cpu in 0..(cpus - 1) {
                            assert_eq!(
                                drivers.confirm_revocation_cpu(0, epoch, current, cpu),
                                Ok(true)
                            );
                            // 重复确认幂等，不重复计数。
                            assert_eq!(
                                drivers.confirm_revocation_cpu(0, epoch, current, cpu),
                                Ok(false)
                            );
                            seen |= 1 << cpu;
                            let live = drivers.revocation_targets(0).unwrap();
                            assert_eq!(live.confirmed_mask(), seen);
                            assert_eq!(live.acks(cpu as usize), 1);
                            assert!(!live.all_confirmed() && !live.reuse_allowed());
                        }
                        // 最后一个 CPU 确认前不得绑定新实例或服务新 epoch。
                        assert_eq!(
                            drivers.bind_instance(0, expected_next, next_cookie, now + 1),
                            Err(DriverRefusal::RevocationPending)
                        );
                        assert!(!drivers.accepts_request(0, expected_next, next_cookie));
                        if epoch == 1 {
                            // 非目标/越界 CPU 被拒绝且不改变确认集合。
                            let invalid_cpu = cpus;
                            assert_eq!(
                                drivers.confirm_revocation_cpu(0, epoch, current, invalid_cpu),
                                Err(DriverRefusal::InvalidCpuTarget)
                            );
                            assert_eq!(
                                drivers.revocation_targets(0).unwrap().confirmed_mask(),
                                seen
                            );
                        }
                        // 最后一个目标 CPU 确认后才允许撤销完成与绑定。
                        assert_eq!(
                            drivers.confirm_revocation_cpu(0, epoch, current, cpus - 1),
                            Ok(true)
                        );
                        seen |= 1 << (cpus - 1);
                        let final_targets = drivers.revocation_targets(0).unwrap();
                        assert_eq!(final_targets.confirmed_mask(), seen);
                        assert!(final_targets.all_confirmed() && final_targets.reuse_allowed());
                        assert_eq!(drivers.confirm_revocation(0, epoch, current), Ok(()));
                        assert!(!drivers.revocation_pending(0));
                        assert_eq!(drivers.revocation_targets(0), None);
                        assert!(
                            drivers
                                .bind_instance(0, expected_next, next_cookie, now + 1)
                                .is_ok()
                        );
                        // 就绪前重复死亡：不调用 on_instance_ready，预算逐轮递减；
                        // 旧权限不得经同 id 新代次槽位复用复活。
                        assert!(!drivers.accepts_request(0, expected_next, current));
                        assert!(!drivers.accepts_resource(0, expected_next, next_cookie, epoch));
                        assert!(drivers.accepts_resource(
                            0,
                            expected_next,
                            next_cookie,
                            expected_next
                        ));
                        assert!(drivers.accepts_request(0, expected_next, next_cookie));
                        if epoch == 1 {
                            assert_eq!(
                                drivers.route_request(0, expected_next, current),
                                Err(DriverRefusal::StaleCookie)
                            );
                            assert_eq!(
                                drivers.complete_request(0, expected_next, current),
                                Err(DriverRefusal::StaleCookie)
                            );
                            assert_eq!(
                                drivers.route_request(0, epoch, current),
                                Err(DriverRefusal::StaleEpoch)
                            );
                            assert_eq!(
                                drivers.confirm_revocation_cpu(0, epoch, current, 0),
                                Err(DriverRefusal::StaleEpoch)
                            );
                        }
                        records[record_count] = SmpRoundRecord {
                            cpus,
                            epoch,
                            restarts,
                            backoff_ms: backoff,
                            settle_deadline_ms: deadline,
                            stop_reason: None,
                        };
                        record_count += 1;
                        epoch = expected_next;
                        current = next_cookie;
                        now += 10;
                    } else {
                        // 第六次死亡：5 次预算耗尽后有界停止，不产生新实例。
                        assert_eq!(
                            settled,
                            Some(DriverEvent::Stopped {
                                slot: 0,
                                reason: DriverStopReason::RestartsExhausted
                            })
                        );
                        assert_eq!(drivers.phase(0), Some(DriverPhase::Stopped));
                        assert_eq!(
                            drivers.stop_reason(0),
                            Some(DriverStopReason::RestartsExhausted)
                        );
                        assert_eq!(drivers.restarts(0), 5);
                        records[record_count] = SmpRoundRecord {
                            cpus,
                            epoch,
                            restarts,
                            backoff_ms: 0,
                            settle_deadline_ms: deadline,
                            stop_reason: Some(DriverStopReason::RestartsExhausted),
                        };
                        record_count += 1;
                        // 停止后补收全部 CPU 确认与撤销确认也不得复活或绑定。
                        for cpu in 0..cpus {
                            assert_eq!(
                                drivers.confirm_revocation_cpu(0, epoch, current, cpu),
                                Ok(true)
                            );
                        }
                        assert_eq!(drivers.confirm_revocation(0, epoch, current), Ok(()));
                        assert_eq!(
                            drivers.bind_instance(0, 7, cookie(8, 7), now + 1),
                            Err(DriverRefusal::Stopped)
                        );
                        let audit_at_stop = drivers.audit_len();
                        assert_eq!(drivers.on_instance_death(0, epoch, current, now + 2), None);
                        assert_eq!(drivers.confirm_device_stopped(0, epoch), None);
                        assert_eq!(drivers.confirm_dma_invalidated(0, epoch), None);
                        assert_eq!(drivers.audit_len(), audit_at_stop);
                        assert_eq!(drivers.route_request(1, 1, other), Ok(()));
                        assert_eq!(drivers.complete_request(1, 1, other), Ok(()));
                        other_progress += 1;
                        assert_eq!(drivers.progress(1), other_progress);
                    }
                }
                assert_eq!(record_count, 6);
                for (round, record) in records.iter().enumerate().take(5) {
                    let record = *record;
                    assert_eq!(record.cpus, cpus);
                    assert_eq!(record.epoch, round as u32 + 1);
                    assert_eq!(record.restarts, round as u32 + 1);
                    assert_eq!(record.backoff_ms, 10u32 << round);
                    assert_eq!(record.stop_reason, None);
                    assert!(record.settle_deadline_ms >= 100 + round as u64 * 10);
                }
                assert_eq!(records[5].epoch, 6);
                assert_eq!(records[5].restarts, 5);
                assert_eq!(
                    records[5].stop_reason,
                    Some(DriverStopReason::RestartsExhausted)
                );
                let mut scheduled = 0;
                let mut stopped = 0;
                for index in 0..drivers.audit_len() {
                    match drivers.audit(index).expect("in range").kind {
                        DriverAuditKind::RestartScheduled => scheduled += 1,
                        DriverAuditKind::Stopped => stopped += 1,
                        _ => {}
                    }
                }
                assert_eq!(scheduled, 5, "5 restarts recorded for {cpus} vCPU");
                assert_eq!(stopped, 1, "bounded stop recorded once for {cpus} vCPU");
            }
        }
        #[test]
        fn smp_cross_core_targets_confirm_out_of_order_and_late_revocation_is_old_only() {
            for cpus in [2u8, 4u8] {
                let mut targets = CpuRevocationTargets::new(cpus).unwrap();
                assert!(!targets.all_confirmed() && !targets.reuse_allowed());
                assert_eq!(targets.target_mask(), ((1u16 << cpus) - 1) as u8);
                // 非法/越界 CPU 目标被拒绝且不改变状态。
                assert!(!targets.confirm(cpus));
                assert!(!targets.confirm(4));
                assert!(!targets.confirm(7));
                assert_eq!(targets.confirmed_mask(), 0);
                // 乱序确认：从最后一个目标 CPU 开始，最后确认前不得复用。
                for cpu in (0..cpus).rev() {
                    assert!(targets.confirm(cpu));
                    assert!(!targets.confirm(cpu), "duplicate ack is idempotent");
                    assert_eq!(targets.acks(cpu as usize), 1);
                    let last = cpu == 0;
                    assert_eq!(targets.all_confirmed(), last);
                    assert_eq!(targets.reuse_allowed(), last);
                }
                assert_eq!(
                    targets.pending_mask(),
                    0,
                    "all target CPUs confirmed for {cpus} vCPU"
                );
                assert!(CpuRevocationTargets::new(0).is_none());
                assert!(CpuRevocationTargets::new(5).is_none());
                // 监督者门控：部分确认时 confirm_revocation 拒绝，最后确认后才完成。
                let mut partial = DriverSupervisor::new();
                let live = cookie(8, 1);
                assert!(partial.bind_instance(0, 1, live, 0).is_ok());
                assert!(partial.on_instance_ready(0, 1, live, 0));
                assert!(partial.begin_revocation_targets(0, 1, live, cpus).is_ok());
                assert_eq!(
                    partial.confirm_revocation(0, 1, live),
                    Err(DriverRefusal::RevocationPending)
                );
                for cpu in 0..(cpus - 1) {
                    assert_eq!(partial.confirm_revocation_cpu(0, 1, live, cpu), Ok(true));
                    assert_eq!(
                        partial.confirm_revocation(0, 1, live),
                        Err(DriverRefusal::RevocationPending)
                    );
                }
                assert_eq!(
                    partial.confirm_revocation_cpu(0, 1, live, cpus - 1),
                    Ok(true)
                );
                assert_eq!(partial.confirm_revocation(0, 1, live), Ok(()));
                assert_eq!(
                    DriverRefusal::InvalidCpuTarget.outcome(),
                    DriverOutcome::Failed
                );
            }
            // 迟到撤销只作用于旧代次：新实例请求持续被接受，旧权限不复活。
            let mut drivers = DriverSupervisor::new();
            let old = cookie(8, 1);
            let new = cookie(8, 2);
            assert!(drivers.bind_instance(0, 1, old, 0).is_ok());
            assert!(drivers.on_instance_ready(0, 1, old, 0));
            assert_eq!(
                drivers.begin_revocation_targets(0, 1, old, 0),
                Err(DriverRefusal::InvalidCpuTarget)
            );
            assert_eq!(
                drivers.on_instance_death(0, 1, old, 1),
                Some(DriverEvent::Quiesce { slot: 0, epoch: 1 })
            );
            assert_eq!(
                confirm_both(&mut drivers, 0, 1),
                Some(DriverEvent::Bind {
                    slot: 0,
                    epoch: 2,
                    delay_ms: 10
                })
            );
            assert!(drivers.bind_instance(0, 2, new, 2).is_ok());
            assert!(drivers.on_instance_ready(0, 2, new, 2));
            // 对已退休旧实例发起带 4 核目标的迟到撤销：新实例请求不受影响。
            assert_eq!(drivers.begin_revocation_targets(0, 1, old, 4), Ok(()));
            assert_eq!(drivers.route_request(0, 2, new), Ok(()));
            assert_eq!(drivers.complete_request(0, 2, new), Ok(()));
            // 旧实例普通 begin_revocation 已无感知：confirm_revocation_cpu 需要目标集合。
            assert_eq!(drivers.confirm_revocation_cpu(0, 1, old, 0), Ok(true));
            // 同一在飞撤销期间不得登记第二个目标；迟到目标确认不触碰新实例。
            assert_eq!(
                drivers.begin_revocation_targets(0, 2, new, 2),
                Err(DriverRefusal::RevocationPending)
            );
            assert_eq!(drivers.route_request(0, 2, new), Ok(()));
            for cpu in 1..4 {
                assert_eq!(drivers.confirm_revocation_cpu(0, 1, old, cpu), Ok(true));
            }
            assert_eq!(drivers.confirm_revocation(0, 1, old), Ok(()));
            assert_eq!(drivers.route_request(0, 2, new), Ok(()));
            // 普通 begin_revocation 无目标集合时 confirm_revocation_cpu 被拒绝。
            assert_eq!(drivers.begin_revocation(0, 1, old), Ok(()));
            assert_eq!(
                drivers.confirm_revocation_cpu(0, 1, old, 0),
                Err(DriverRefusal::InvalidCpuTarget)
            );
            assert_eq!(drivers.confirm_revocation(0, 1, old), Ok(()));
        }

        #[test]
        fn manager_death_with_full_audit_keeps_unconfirmed_epoch_across_group_destroy() {
            let mut supervisor = ManagerSupervisor::new();
            let drivers = supervisor.drivers_mut();
            let live = cookie(8, 1);
            assert!(drivers.bind_instance(0, 1, live, 0).is_ok());
            for _ in 1..MAX_DRIVER_AUDIT {
                let _ = drivers.route_request(0, 1, cookie(8, 77));
            }
            assert_eq!(drivers.audit_len(), MAX_DRIVER_AUDIT);
            assert_eq!(
                supervisor.on_manager_death(1, 1, DeathSignal::Notified),
                Some(SupervisorEvent::DestroyGroup { epoch: 1 })
            );
            assert_eq!(supervisor.drivers().pending_settlement(0), Some(1));
            let _ = supervisor.on_group_destroyed(true);
            let drivers = supervisor.drivers_mut();
            assert_eq!(drivers.stop_reason(0), Some(DriverStopReason::AuditFull));
            assert_eq!(drivers.pending_settlement(0), Some(1));
            assert!(!drivers.resources_reusable(0));
            assert!(!drivers.accepts_request(0, 1, live));
            assert!(drivers.bind_instance(0, 2, cookie(9, 2), 2).is_err());
            assert_eq!(drivers.pending_settlement(1), None);
        }

        #[test]
        fn audit_full_fails_closed_on_ready_and_isolation_transitions() {
            let mut drivers = DriverSupervisor::new();
            let live = cookie(8, 1);
            assert!(drivers.bind_instance(0, 1, live, 0).is_ok());
            let mut refusals = 0;
            while drivers.audit_len() < MAX_DRIVER_AUDIT {
                match drivers.route_request(0, 1, cookie(8, 77)) {
                    Err(DriverRefusal::StaleCookie) => refusals += 1,
                    Err(DriverRefusal::AuditFull) => break,
                    other => panic!("unexpected {other:?}"),
                }
            }
            assert_eq!(refusals, MAX_DRIVER_AUDIT - 1);
            assert_eq!(drivers.audit_len(), MAX_DRIVER_AUDIT);
            assert!(!drivers.on_instance_ready(0, 1, live, 1));
            assert_eq!(drivers.phase(0), Some(DriverPhase::Stopped));
            assert_eq!(drivers.stop_reason(0), Some(DriverStopReason::AuditFull));
            // 审计仅剩 2 条时允许死亡审计，但隔离超时审计满必须 fail-closed。
            let mut narrow = DriverSupervisor::with_policy(
                RestartPolicy::defaults(),
                1,
                DEFAULT_SETTLE_TIMEOUT_MS,
            );
            assert!(narrow.bind_instance(0, 1, live, 0).is_ok());
            while narrow.audit_len() < MAX_DRIVER_AUDIT - 2 {
                let _ = narrow.route_request(0, 1, cookie(8, 77));
            }
            assert_eq!(narrow.audit_len(), MAX_DRIVER_AUDIT - 2);
            assert!(matches!(
                narrow.on_instance_death(0, 1, live, 0),
                Some(DriverEvent::Quiesce { .. })
            ));
            assert_eq!(narrow.audit_len(), MAX_DRIVER_AUDIT);
            assert_eq!(
                narrow.poll(0, DEFAULT_SETTLE_TIMEOUT_MS),
                Some(DriverEvent::Stopped {
                    slot: 0,
                    reason: DriverStopReason::AuditFull
                })
            );
            assert_eq!(narrow.phase(0), Some(DriverPhase::Stopped));
        }

        #[test]
        fn takeover_audit_attribution_and_old_request_effect_isolation() {
            use crate::driver_recovery::{
                DmaInvalidationEvidence, begin_takeover, confirm_takeover,
            };
            let mut drivers = DriverSupervisor::new();
            let old = cookie(8, 1);
            let worker = cookie(8, 2);
            assert!(drivers.bind_instance(0, 1, old, 0).is_ok());
            assert!(drivers.on_instance_ready(0, 1, old, 0));
            assert_eq!(drivers.route_request(0, 1, old), Ok(()));
            assert_eq!(drivers.complete_request(0, 1, old), Ok(()));
            assert_eq!(drivers.progress(0), 1);
            assert!(matches!(
                begin_takeover(&mut drivers, 0, 1, old, 1),
                Ok(DriverEvent::Quiesce { .. })
            ));
            let released = DmaInvalidationEvidence::released(true);
            assert_eq!(confirm_takeover(&mut drivers, 0, 1, 0, released), Ok(2));
            let audit_before_bind = drivers.audit_len();
            assert!(drivers.bind_instance(0, 2, worker, 2).is_ok());
            assert!(drivers.on_instance_ready(0, 2, worker, 2));
            assert_eq!(
                drivers.audit(audit_before_bind).expect("in range").kind,
                DriverAuditKind::Bound
            );
            assert_eq!(
                drivers.audit(audit_before_bind + 1).expect("in range").kind,
                DriverAuditKind::Ready
            );
            let mut all = [DriverAuditKind::Bound; MAX_DRIVER_AUDIT];
            for (index, slot) in all.iter_mut().enumerate().take(drivers.audit_len()) {
                *slot = drivers.audit(index).expect("in range").kind;
            }
            let seen = &all[..drivers.audit_len()];
            let death = seen
                .iter()
                .position(|kind| *kind == DriverAuditKind::DeathDetected)
                .expect("death audited");
            let stopped = seen
                .iter()
                .position(|kind| *kind == DriverAuditKind::DeviceStopped)
                .expect("stop audited");
            let dma = seen
                .iter()
                .position(|kind| *kind == DriverAuditKind::DmaInvalidated)
                .expect("dma audited");
            let reusable = seen
                .iter()
                .position(|kind| *kind == DriverAuditKind::ResourcesReusable)
                .expect("reusable audited");
            assert!(death < stopped && stopped < dma && dma < reusable);
            // Old identity requests/completions do not count as effects on the new instance.
            assert_eq!(
                drivers.route_request(0, 2, old),
                Err(DriverRefusal::StaleCookie)
            );
            assert_eq!(
                drivers.complete_request(0, 2, old),
                Err(DriverRefusal::StaleCookie)
            );
            assert_eq!(drivers.progress(0), 1, "old completion is not a new effect");
            assert_eq!(drivers.route_request(0, 2, worker), Ok(()));
            assert_eq!(drivers.complete_request(0, 2, worker), Ok(()));
            assert_eq!(drivers.progress(0), 2);
        }
    }
}

/// DG-7-1b：真实 QEMU 内的授权 PCI 枚举探针（专用 `pci-probe` 构建）。
#[cfg(feature = "pci-probe")]
pub mod pci_probe;

/// DRV-3a：真实 QEMU 内的最小 virtio-blk 只读探针（专用 `blk-probe` 构建）。
#[cfg(feature = "blk-probe")]
pub mod blk_probe;

/// DRV-5：真实 QEMU 内的现代 virtio-net 用户态驱动探针（专用 `net-probe` 构建）。
#[cfg(feature = "net-probe")]
pub mod net_probe;

/// 7-F / DRV-1：q35 + intel-iommu 的第二级翻译与非法 DMA 拒绝探针（专用 `iommu-probe` 构建）。
#[cfg(feature = "iommu-probe")]
pub mod iommu_probe;
