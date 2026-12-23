//! 权限位集（COSIR §4.1）。
//!
//! 规范要求 `rights: FiniteSet<Right>`，且 `well_typed_rights(target, rights)` 要求权限与目标
//! 对象类型匹配（`Derive` 例外，可用于任何对象类型）。本模块是纯逻辑、无 asm，唯一权限宿主，
//! 供 host 单测钉死；内核其余部分不再用逗号分隔字符串表示权限。
//!
//! 先前实现用字符串 `"all"` 表示 init Namespace 的完整权限，既非有限集合也无法做类型匹配，
//! 本模块将其替换为规范列出的有限集。

/// §4.1 的全部合法 Right。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Right {
    Derive,
    SegMapR,
    SegMapW,
    SegMapX,
    SegDestroy,
    TaskSend,
    TaskManageVSpace,
    TaskDestroy,
    NsResolve,
    NsBind,
    NsUnbind,
    NsMount,
    NsUnmount,
    NsDestroy,
    TimerCancel,
    TimerDestroy,
    ExcSubscribe,
    ExcSourceDestroy,
    NodeConnect,
    NodeDestroy,
    /// §15.3 `DeviceRight` 的 IOPortRange 子集。
    DevIORead,
    DevIOWrite,
    DevDestroy,
    // 以下为 §4.1 已定义、此前内核枚举遗漏的权利。**追加在末尾**以保持既有权利的位序
    // 与渲染顺序不变（既有 QEMU 事件中的权限列表不受影响）。
    WaitWait,
    WaitSignal,
    WaitDestroy,
    DevMMIOR,
    DevMMIOW,
    DevDMAR,
    DevDMAW,
    DevInterruptSubscribe,
    // S6-M1（M1b）：门控对象权利。按 D17 的追加规则只加在末尾（位 31、32），
    // 既有 0–30 的位号、枚举序与渲染顺序不变。
    /// 把一个 Task 挂到门控上（`Gate` 对象；另需 `TaskManageVSpace`）。
    GateAttach,
    /// 等待/答复请求与代理复制（`Gate` 与 `GateRequest` 对象）。
    GateServe,
    /// Read or replace a Task's user frame through a Delivered Gate request.
    TaskContext,
    // DG-5-4b-3c：受管服务组权利。按 D17 追加规则只加在末尾（位 34、35），
    // 既有 0–33 的位号、枚举序与渲染顺序不变。
    /// 把一个 Task 加入组（`Group` 对象；另需 `TaskDestroy` 校验成员身份）。
    GroupJoin,
    /// 销毁组并终止全部成员（`Group` 对象）。
    GroupDestroy,
}

/// §15.2 的设备种类；`ObjectRef::Device(dev, kind)` 随引用携带，供 W2 类型检查。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceKind {
    MmioRegion,
    IoPortRange,
    DmaBuffer,
    InterruptLine,
}

/// 全部 Right 的规范枚举顺序（同时是渲染顺序与解析顺序）。
pub const ALL_RIGHTS: [Right; 36] = [
    Right::Derive,
    Right::SegMapR,
    Right::SegMapW,
    Right::SegMapX,
    Right::SegDestroy,
    Right::TaskSend,
    Right::TaskManageVSpace,
    Right::TaskDestroy,
    Right::NsResolve,
    Right::NsBind,
    Right::NsUnbind,
    Right::NsMount,
    Right::NsUnmount,
    Right::NsDestroy,
    Right::TimerCancel,
    Right::TimerDestroy,
    Right::ExcSubscribe,
    Right::ExcSourceDestroy,
    Right::NodeConnect,
    Right::NodeDestroy,
    Right::DevIORead,
    Right::DevIOWrite,
    Right::DevDestroy,
    Right::WaitWait,
    Right::WaitSignal,
    Right::WaitDestroy,
    Right::DevMMIOR,
    Right::DevMMIOW,
    Right::DevDMAR,
    Right::DevDMAW,
    Right::DevInterruptSubscribe,
    Right::GateAttach,
    Right::GateServe,
    Right::TaskContext,
    Right::GroupJoin,
    Right::GroupDestroy,
];

impl Right {
    pub const fn name(self) -> &'static str {
        match self {
            Right::Derive => "Derive",
            Right::SegMapR => "SegMapR",
            Right::SegMapW => "SegMapW",
            Right::SegMapX => "SegMapX",
            Right::SegDestroy => "SegDestroy",
            Right::TaskSend => "TaskSend",
            Right::TaskManageVSpace => "TaskManageVSpace",
            Right::TaskDestroy => "TaskDestroy",
            Right::NsResolve => "NsResolve",
            Right::NsBind => "NsBind",
            Right::NsUnbind => "NsUnbind",
            Right::NsMount => "NsMount",
            Right::NsUnmount => "NsUnmount",
            Right::NsDestroy => "NsDestroy",
            Right::TimerCancel => "TimerCancel",
            Right::TimerDestroy => "TimerDestroy",
            Right::ExcSubscribe => "ExcSubscribe",
            Right::ExcSourceDestroy => "ExcSourceDestroy",
            Right::NodeConnect => "NodeConnect",
            Right::NodeDestroy => "NodeDestroy",
            Right::DevIORead => "DevIORead",
            Right::DevIOWrite => "DevIOWrite",
            Right::DevDestroy => "DevDestroy",
            Right::WaitWait => "WaitWait",
            Right::WaitSignal => "WaitSignal",
            Right::WaitDestroy => "WaitDestroy",
            Right::DevMMIOR => "DevMMIOR",
            Right::DevMMIOW => "DevMMIOW",
            Right::DevDMAR => "DevDMAR",
            Right::DevDMAW => "DevDMAW",
            Right::DevInterruptSubscribe => "DevInterruptSubscribe",
            Right::GateAttach => "GateAttach",
            Right::GateServe => "GateServe",
            Right::TaskContext => "TaskContext",
            Right::GroupJoin => "GroupJoin",
            Right::GroupDestroy => "GroupDestroy",
        }
    }

    const fn bit(self) -> u64 {
        1 << (self as u32)
    }

    fn parse(name: &str) -> Option<Self> {
        ALL_RIGHTS.into_iter().find(|right| right.name() == name)
    }
}

/// Capability 目标的对象类型（§4.1 的类型匹配表）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectKind {
    Segment,
    Task,
    Namespace,
    Timer,
    ExcSource,
    Node,
    /// §5.6 / §4.1：等待对象。
    WaitObject,
    /// S6-M1：门控对象（固定服务 Task，多个客户端）。
    Gate,
    /// S6-M1：单个被拦下的请求（答复后终结）。
    GateRequest,
    /// DG-5-4b-3c：受管服务组（不可变成员的终止单元）。
    Group,
    /// §15.2 `Device(DevId, kind)`——按设备种类做 W2 类型检查（本片仅实现 `IOPortRange`）。
    Device(DeviceKind),
}

impl ObjectKind {
    /// 该对象类型允许的**非 Derive** 权限。
    const fn allowed(self) -> &'static [Right] {
        match self {
            ObjectKind::Segment => &[
                Right::SegMapR,
                Right::SegMapW,
                Right::SegMapX,
                Right::SegDestroy,
            ],
            ObjectKind::Task => &[
                Right::TaskSend,
                Right::TaskManageVSpace,
                Right::TaskDestroy,
                Right::TaskContext,
            ],
            ObjectKind::Namespace => &[
                Right::NsResolve,
                Right::NsBind,
                Right::NsUnbind,
                Right::NsMount,
                Right::NsUnmount,
                Right::NsDestroy,
            ],
            ObjectKind::Timer => &[Right::TimerCancel, Right::TimerDestroy],
            ObjectKind::ExcSource => &[Right::ExcSubscribe, Right::ExcSourceDestroy],
            ObjectKind::Node => &[Right::NodeConnect, Right::NodeDestroy],
            ObjectKind::WaitObject => &[Right::WaitWait, Right::WaitSignal, Right::WaitDestroy],
            ObjectKind::Gate => &[Right::GateAttach, Right::GateServe],
            ObjectKind::GateRequest => &[Right::GateServe],
            ObjectKind::Group => &[Right::GroupJoin, Right::GroupDestroy],
            ObjectKind::Device(DeviceKind::MmioRegion) => {
                &[Right::DevMMIOR, Right::DevMMIOW, Right::DevDestroy]
            }
            ObjectKind::Device(DeviceKind::IoPortRange) => {
                &[Right::DevIORead, Right::DevIOWrite, Right::DevDestroy]
            }
            ObjectKind::Device(DeviceKind::DmaBuffer) => {
                &[Right::DevDMAR, Right::DevDMAW, Right::DevDestroy]
            }
            ObjectKind::Device(DeviceKind::InterruptLine) => {
                &[Right::DevInterruptSubscribe, Right::DevDestroy]
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RightsError {
    UnknownRight,
    EmptyName,
}

/// 权限有限集合（位集）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rights(u64);

impl Rights {
    pub const EMPTY: Self = Self(0);

    /// 由显式 Right 列表构造（const 上下文可用，供初始 Authority 常量使用）。
    pub const fn from_rights(rights: &[Right]) -> Self {
        let mut bits = 0u64;
        let mut index = 0;
        while index < rights.len() {
            bits |= rights[index].bit();
            index += 1;
        }
        Self(bits)
    }

    /// 原始位数（仅供跨 crate 镜像常量与测试使用）。
    pub const fn bits(self) -> u64 {
        self.0
    }

    /// 由原始位集还原（syscall ABI 的 `cap_derive` 请求权限），未定义位被保留原样，
    /// 由后续 `well_typed` / `subset_of` 判定拒绝。
    pub const fn from_bits(bits: u64) -> Self {
        Self(bits)
    }

    pub const fn contains(self, right: Right) -> bool {
        self.0 & right.bit() != 0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn count(self) -> u32 {
        self.0.count_ones()
    }

    /// 位集超集判定（`self ⊇ other`）。
    pub const fn superset_of(self, other: Self) -> bool {
        contains_all(self.0, other.0)
    }

    /// 子集判定（`self ⊆ other`），派生时用 `child.subset_of(parent)`。
    pub const fn subset_of(self, other: Self) -> bool {
        other.superset_of(self)
    }

    /// 交集（用于错误信息与测试）。
    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// 并集（铸造根 Capability 时合成权限）。
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// 差集 `self \ other`（`memseg_protect` 判断“新增了哪些权限”，§7.4 前置 6）。
    pub const fn difference(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// 类型匹配：非 `Derive` 权限必须落在该对象类型的合法集合内（`Derive` 可用于任何类型）。
    pub fn well_typed(self, kind: ObjectKind) -> bool {
        self.subset_of(Self::from_rights(kind.allowed()).union(Self::from_rights(&[Right::Derive])))
    }

    /// 解析逗号分隔的权限名。空白会被忽略；空名与未知名报错。
    pub fn parse(text: &str) -> Result<Self, RightsError> {
        let mut bits = 0u64;
        for part in text.split(',') {
            let name = part.trim();
            if name.is_empty() {
                return Err(RightsError::EmptyName);
            }
            let right = Right::parse(name).ok_or(RightsError::UnknownRight)?;
            bits |= right.bit();
        }
        Ok(Self(bits))
    }

    /// 按 [`ALL_RIGHTS`] 顺序渲染到调用方提供的缓冲，返回其中的 `&str`。
    ///
    /// 缓冲不足时返回 `None`（调用方提供 ≥ 256 字节即可，本模块不做分配）。
    pub fn render(self, buffer: &mut [u8]) -> Option<&str> {
        let mut length = 0usize;
        let mut first = true;
        for right in ALL_RIGHTS {
            if !self.contains(right) {
                continue;
            }
            if !first {
                if length == buffer.len() {
                    return None;
                }
                buffer[length] = b',';
                length += 1;
            }
            first = false;
            let name = right.name().as_bytes();
            if length + name.len() > buffer.len() {
                return None;
            }
            buffer[length..length + name.len()].copy_from_slice(name);
            length += name.len();
        }
        core::str::from_utf8(&buffer[..length]).ok()
    }
}

/// Test a platform's raw authority mask without interpreting its bit assignments.
pub const fn contains_all(granted: u64, required: u64) -> bool {
    granted & required == required
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Rights {
        Rights::parse(text).expect("rights text parses")
    }

    fn render(rights: Rights) -> String {
        let mut buffer = [0u8; 256];
        rights
            .render(&mut buffer)
            .expect("buffer is large enough")
            .to_owned()
    }

    #[test]
    fn wide_rights_preserve_bit_32_and_reject_all_unknown_high_bits() {
        let low = parse("Derive,SegMapR");
        for bit in 31..64 {
            let high = Rights::from_bits(1u64 << bit);
            assert_eq!(high.bits(), 1u64 << bit);
            assert!(!high.is_empty());
            assert!(!high.subset_of(low));
            assert!(!high.union(low).well_typed(ObjectKind::Segment));
        }
    }

    #[test]
    fn parses_and_renders_in_canonical_order() {
        let rights = parse("SegDestroy,Derive,SegMapR");
        assert_eq!(render(rights), "Derive,SegMapR,SegDestroy");
        assert!(rights.contains(Right::Derive));
        assert!(rights.contains(Right::SegMapR));
        assert!(!rights.contains(Right::SegMapW));
    }

    #[test]
    fn initial_authority_rights_match_spec_4_1() {
        assert_eq!(
            render(parse("Derive,SegMapR,SegMapX,SegDestroy")),
            "Derive,SegMapR,SegMapX,SegDestroy"
        );
        assert_eq!(
            render(parse(
                "Derive,NsResolve,NsBind,NsUnbind,NsMount,NsUnmount,NsDestroy"
            )),
            "Derive,NsResolve,NsBind,NsUnbind,NsMount,NsUnmount,NsDestroy"
        );
        assert_eq!(
            render(parse("Derive,TaskSend,TaskManageVSpace,TaskDestroy")),
            "Derive,TaskSend,TaskManageVSpace,TaskDestroy"
        );
        assert_eq!(
            render(parse("Derive,ExcSubscribe,ExcSourceDestroy")),
            "Derive,ExcSubscribe,ExcSourceDestroy"
        );
    }

    #[test]
    fn rejects_unknown_and_empty_names() {
        assert_eq!(Rights::parse("Derive,Nope"), Err(RightsError::UnknownRight));
        assert_eq!(
            Rights::parse("Derive,,SegMapR"),
            Err(RightsError::EmptyName)
        );
        assert_eq!(Rights::parse(""), Err(RightsError::EmptyName));
    }

    #[test]
    fn wildcard_is_not_a_right() {
        // 先前实现的 `"all"` 通配符不是规范权限，必须被拒绝。
        assert_eq!(Rights::parse("all"), Err(RightsError::UnknownRight));
    }

    #[test]
    fn subset_and_superset_track_derivation_monotonicity() {
        let parent = parse("Derive,SegMapR,SegMapW");
        let child = parse("SegMapR");
        assert!(child.subset_of(parent));
        assert!(parent.superset_of(child));
        assert!(!parent.subset_of(child));
        assert_eq!(render(parent.intersection(child)), "SegMapR");
        assert_eq!(render(parent.difference(child)), "Derive,SegMapW");
        assert_eq!(
            parent.difference(parse("Derive,SegMapR,SegMapW")),
            Rights::EMPTY
        );
    }

    #[test]
    fn well_typed_matches_the_object_kind_table() {
        assert!(parse("Derive,SegMapR,SegDestroy").well_typed(ObjectKind::Segment));
        assert!(!parse("TaskSend").well_typed(ObjectKind::Segment));
        assert!(parse("Derive,TaskDestroy").well_typed(ObjectKind::Task));
        assert!(!parse("NsResolve").well_typed(ObjectKind::Task));
        assert!(parse("Derive,NsMount,NsResolve").well_typed(ObjectKind::Namespace));
        assert!(parse("ExcSubscribe").well_typed(ObjectKind::ExcSource));
        assert!(!parse("ExcSubscribe").well_typed(ObjectKind::Namespace));
        // `Derive` 自身可用于任何对象类型。
        assert!(parse("Derive").well_typed(ObjectKind::Node));
    }

    #[test]
    fn every_raw_bit_is_checked_for_each_object_kind() {
        for kind in [
            ObjectKind::Segment,
            ObjectKind::Task,
            ObjectKind::Namespace,
            ObjectKind::Timer,
            ObjectKind::ExcSource,
            ObjectKind::Node,
            ObjectKind::WaitObject,
            ObjectKind::Device(DeviceKind::MmioRegion),
            ObjectKind::Device(DeviceKind::IoPortRange),
            ObjectKind::Device(DeviceKind::DmaBuffer),
            ObjectKind::Device(DeviceKind::InterruptLine),
        ] {
            let mut mask = Right::Derive.bit();
            for right in kind.allowed() {
                mask |= right.bit();
            }
            assert!(Rights::from_bits(mask).well_typed(kind));
            for bit in 0..64 {
                let single = 1 << bit;
                assert_eq!(
                    Rights::from_bits(single).well_typed(kind),
                    mask & single != 0,
                    "kind={kind:?}, bit={bit}"
                );
                assert_eq!(
                    Rights::from_bits(mask | single).well_typed(kind),
                    mask & single != 0,
                    "allowed rights must not hide unknown bits: kind={kind:?}, bit={bit}"
                );
            }
        }
    }

    #[test]
    fn device_ioport_rights_are_typed_to_devices_only() {
        // §15.5：`dev_ioport_create` 的根 cap 权限 = {Derive, DevIORead, DevIOWrite, DevDestroy}。
        let ioport = parse("DevIOWrite,Derive,DevIORead,DevDestroy");
        let kind = ObjectKind::Device(DeviceKind::IoPortRange);
        assert_eq!(render(ioport), "Derive,DevIORead,DevIOWrite,DevDestroy");
        assert!(ioport.well_typed(kind));
        // 设备权利不得落在其它对象类型上，反之亦然。
        assert!(!parse("DevIORead").well_typed(ObjectKind::Segment));
        assert!(!parse("SegMapR").well_typed(kind));
        assert!(parse("Derive").well_typed(kind));
        // W2 按设备种类匹配：MMIO/DMA/IRQ 权利不得用于 IOPortRange。
        assert!(!parse("DevMMIOR").well_typed(kind));
        assert!(
            parse("DevMMIOR,DevMMIOW,DevDestroy")
                .well_typed(ObjectKind::Device(DeviceKind::MmioRegion))
        );
        assert!(
            parse("DevInterruptSubscribe,DevDestroy")
                .well_typed(ObjectKind::Device(DeviceKind::InterruptLine))
        );
    }

    #[test]
    fn all_spec_4_1_rights_parse_and_round_trip() {
        // 回归：此前 Right/ALL_RIGHTS 遗漏 Wait* 与 DevMMIO/DMA/IRQ 权利。
        for name in [
            "WaitWait",
            "WaitSignal",
            "WaitDestroy",
            "DevMMIOR",
            "DevMMIOW",
            "DevDMAR",
            "DevDMAW",
            "DevInterruptSubscribe",
        ] {
            assert_eq!(render(parse(name)), name);
        }
        assert!(parse("WaitWait,WaitSignal,WaitDestroy").well_typed(ObjectKind::WaitObject));
    }

    #[test]
    fn render_reports_small_buffers() {
        let rights = parse("Derive,SegMapR,SegMapX,SegDestroy");
        let mut small = [0u8; 8];
        assert!(rights.render(&mut small).is_none());
    }

    #[test]
    fn empty_rights_are_empty_and_not_well_typed_violating() {
        assert!(Rights::EMPTY.is_empty());
        assert_eq!(Rights::EMPTY.count(), 0);
        assert!(Rights::EMPTY.well_typed(ObjectKind::Segment));
    }

    /// D17/S6-M1：`Right` 的位序是**对外契约**——派生授权的位集、渲染顺序和已归账的
    /// QEMU 权限列表都按 [`ALL_RIGHTS`] 排列。M1b 追加 `GateAttach`/`GateServe` 时只能
    /// 加在末尾（位 31、32）；重排、插入或删除会静默改变既有证据的语义，因此逐项钉死。
    #[test]
    fn right_bit_order_is_frozen_and_only_appendable() {
        const FROZEN: [&str; 36] = [
            "Derive",
            "SegMapR",
            "SegMapW",
            "SegMapX",
            "SegDestroy",
            "TaskSend",
            "TaskManageVSpace",
            "TaskDestroy",
            "NsResolve",
            "NsBind",
            "NsUnbind",
            "NsMount",
            "NsUnmount",
            "NsDestroy",
            "TimerCancel",
            "TimerDestroy",
            "ExcSubscribe",
            "ExcSourceDestroy",
            "NodeConnect",
            "NodeDestroy",
            "DevIORead",
            "DevIOWrite",
            "DevDestroy",
            "WaitWait",
            "WaitSignal",
            "WaitDestroy",
            "DevMMIOR",
            "DevMMIOW",
            "DevDMAR",
            "DevDMAW",
            "DevInterruptSubscribe",
            // M1b 追加位 31/32（D17 只允许末尾追加）。
            "GateAttach",
            "GateServe",
            "TaskContext",
            // DG-5-4b-3c 追加位 34/35（D17 只允许末尾追加）。
            "GroupJoin",
            "GroupDestroy",
        ];
        assert_eq!(ALL_RIGHTS.len(), FROZEN.len());
        for (index, (right, name)) in ALL_RIGHTS.iter().zip(FROZEN).enumerate() {
            assert_eq!(right.name(), name, "第 {index} 个 Right 的位置被改动");
            assert_eq!(right.bit(), 1u64 << index, "{name} 的位号被改动");
            assert_eq!(*right as u32, index as u32, "{name} 的枚举序被改动");
        }
        assert_eq!(
            Rights::from_rights(&ALL_RIGHTS).count(),
            FROZEN.len() as u32,
            "ALL_RIGHTS 里出现了重复项"
        );
    }
}
