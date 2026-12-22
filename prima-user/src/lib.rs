#![no_std]
#![forbid(unsafe_code)]

//! 原生服务的可 host 验证逻辑；ring3 入口与 I/O 留在各二进制中。
#[cfg(feature = "disk-store")]
pub mod disk_service;
#[cfg(feature = "disk-test")]
pub mod disk_witness;
pub mod staging;
pub mod startup;

pub mod console;
pub mod file_ops;
pub mod network;
pub mod proxy;
pub mod sessions;

pub mod domain_probe;

#[cfg(any(test, feature = "service-group", feature = "service-supervisor"))]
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
            }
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
