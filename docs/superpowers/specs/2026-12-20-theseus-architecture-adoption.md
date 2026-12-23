---
id: design-theseus-architecture-adoption
kind: specification
authority: architecture-adoption-proposal
status: proposal
lifecycle: current
updated: 2026-12-20
---

# Theseus OS 架构借鉴评估（提案）

## 来源与效力

作者要求考察 Theseus OS 可被本项目借鉴与吸收之处，并归档为文档。本评估以 **2026-12-20 工作区快照**为基线，对照 Prima 的对象能力内核、`prima-x86_64-ostd` 信任边界、用户态服务与恢复体系（DG-5）、Lean/源码细化路线及阶段 7 的未收口范围；文中代码引用是观察与候选，**不构成已批准实施**，不改变[阶段跟踪](../../authority/implementation-stages.md)的阶段、门禁或 profile，也不新增依赖、crate 或阶段承诺。Theseus 一侧依据其 OSDI 2020 论文、官方 *The Theseus OS Book* 与主仓库公开材料；未审计其全部源码，不构成对 Theseus 的完整技术评价或性能结论。

归档与合并（登记到[规格索引](README.md)、主题路由与目录）不等于批准实施；各建议的立项、编号归属与是否进入后继阶段由作者按现有阶段裁决流程决定。维护规则见[文档维护手册](../../architecture/documentation-maintenance.md)。

## 0. 结论摘要

Theseus OS 与 PrimaOS 处在同一个问题域的两端：都在问"操作系统怎样由可单独替换的小组件构成、组件失败与升级时状态归谁"。Theseus 用**单地址空间 + 语言级隔离**回答，PrimaOS 用**对象能力内核 + 硬件隔离 + 形式化细化**回答。因此值得吸收的是**原则与机制**（类型承载契约、依赖元数据、状态溢出视角、替换流程的推广），**不是架构**。

| 序号 | 建议 | 落点（2026-12-20 快照） | 成本 | 依赖 |
|---|---|---|---|---|
| 一 | 类型层不变量：把 `prima-x86_64-ostd` 的文档契约改为类型强制 | `prima-x86_64-ostd/src/{mm,arch,sync}.rs`、`kernel/src/{vspace,frames,cow}.rs` | 中（可分片） | 无 |
| 二 | 服务清单与依赖图：重启/再授权从逐 feature 手写变为图的计算结果 | `prima-user/src/{servicemgr,supervisor}.rs`、`prima-abi/src/program_contract.rs`、`prima-initgen`、`xtask` | 中 | 无 |
| 三 | 状态归属（state spill）账本：资源视角之外补状态视角 | [DG-0 资源生命周期总表](2026-12-03-dg0-resource-lifecycle.md)同格式续作 | 低（文档 + 评审） | 无 |
| 四 | 计划内热替换：把 DG-5 的崩溃恢复推广到"换实例" | DG-5 既有零件（epoch、WAL、组、段根移交、Namespace 重绑） | 高 | 二、三 |
| 五 | unsafe 边界的两处小修：固定映射句柄 + 机器可读台账 | `prima-user/src/service.rs`、`cargo xtask lint` | 低 | 无 |

**如果只做一件事**：做建议一里的 `MappedRegion` 与 `VSpaceRoot` 两个类型——它们直接回应 `prima-x86_64-ostd/src/lib.rs` 自己写下的"本层**不宣称 sound**"，投入最小、覆盖面最大，并能用编译失败负例立刻验收。

---

## 1. Theseus 速览

### 1.1 定位与现状

- 全名 Theseus OS，最初来自莱斯大学 Kevin Boos 等人，论文为 OSDI 2020《Theseus: an Experiment in Operating System Structure and State Management》，后续工作延伸到耶鲁（Lin Zhong 组）及 KISV 2023（轻量级正确性）、OSDI 2022 poster（驱动验证）。
- 从零用 Rust 写的**研究型**操作系统，核心动机来自对 **state spill**（状态溢出）的实证研究（EuroSys 2017）：组件 A 处理 B 的交互后留存了 B 的变更状态，导致两者命运绑定，热更新与故障恢复都难以实现。
- 名称取自"忒修斯之船"：目标是让**任何层、任何组件都能在运行期被替换，而系统不重启**（live evolution）。
- 工程现状：主仓库 `theseus-os/Theseus` 约 3.2k star、MIT 协议，但近两年没有推送；仍是研究原型而非可用系统。**借概念与取向，不借代码与实现。**

### 1.2 四个可操作的概念

1. **cell（≈ crate）**：最小可加载单元。编写期是一个 Rust crate，编译后是单个可重定位 `.o`，运行期是 `kernel/crate_metadata` 里的 `LoadedCrate`——持有自己的 section（`.text`/`.rodata`/`.data` 等）及**逐 section 的双向依赖**，依赖来自 ELF `.rela.*` 重定位项而非 `Cargo.toml` 声明。`CrateNamespace` 维护命名空间做符号解析。
2. **intralingual design（语言内设计）**：让操作系统运行在实现语言的运行时模型里，把资源管理、别名检查、生命周期等职责交给编译器；`unsafe` 只允许受信核心接触硬件，驱动、服务、第三方代码禁止。
3. **避免 state spill**：每个状态只有一个所有者；跨组件是所有权转移而非各留一份副本。
4. **统一的替换流程**：任意层走同一条"定位边界 → 停流 → 替换 → 重链 → 退役旧件"的路径，由运行时元数据（组件边界、依赖、符号表）支撑。

### 1.3 与 PrimaOS 的路线对照

| 维度 | Theseus | PrimaOS |
|---|---|---|
| 隔离机制 | 单地址空间、单特权级；语言与类型系统 | 对象能力 + 硬件页表 / 特权级；`prima-x86_64-ostd` 唯一 unsafe 信任面 |
| 内核形状 | cytokernel：大量细胞组成，含动态加载/链接 | HexArc：小型对象能力机制内核；服务、驱动、LibOS 在用户态 |
| 正确性路线 | 编译期类型与所有权，几乎不写证明 | Lean 模型 + 映照契约 + Charon/Aeneas 源码细化（分片）+ QEMU 见证 |
| 组件替换 | 核内 cell 热替换，统一机制 | 用户态服务组：监督者重启、WAL、epoch、再授权；**限崩溃路径** |
| 兼容策略 | 自研 API，不兼容 POSIX/Linux | 多 LibOS personality（Linux / Windows 原型），内核不理解 OS 对象 |
| 证据纪律 | 论文评估为主 | spec → plan → report → evidence 链 + stage tracker，远重于 Theseus |

**为什么只借原则**：Theseus 的 SAS/SPL 会把安全性全部压在编译器与 `unsafe` 核心代码的正确性上，要求"所有代码都可信"；这同 PrimaOS 的 H2/H3（互不信任的多 LibOS 共享最小可验证内核）正面冲突，也会让 Lean 细化失去对象。所以以下建议全部不改变 PrimaOS 的隔离基座。

---

## 2. PrimaOS 基线观察（2026-12-20 快照）

以下六条事实是后续建议的依据；行号随代码演进会漂移，引用时请以符号名为准。

- **O1 · 安全 `fn` 带 UB 前置条件**。`prima-x86_64-ostd/src/mm.rs` 的访问器全是 safe `fn`（`read_u64(va: u64)`、`write_bytes(va, &[u8])`、`bytes_mut_at(va, len) -> &'static mut [u8]`），契约只存在于注释："`va` 已映射且可读写"。`prima-x86_64-ostd/src/arch.rs` 的 `write_cr3(phys: u64)`、`wrmsr(msr, value)`、`ltr(selector)` 同样是 safe `fn`。`prima-x86_64-ostd/src/lib.rs` 模块文档自述"前置条件降级为文档契约，信任调用方……本层**不宣称 sound**"。
- **O2 · 内存对象没有所有权类型**。`kernel/src/vspace.rs` 的 API 形如 `map_4k(root_phys: u64, va: u64, ...)`、`read_leaf(root_phys: u64, va: u64, map: impl Fn(u64) -> u64)`；`kernel/src/frames.rs` 的分配器返回裸 `u64` 物理帧号，靠 `FrameRegistry` 记账。没有类型表达"这个页表根/帧归谁"。
- **O3 · 锁序靠人记住**。`kernel/src/cow.rs` 出现过 COW 与 State 的 ABBA（[DG-0 资源生命周期总表](2026-12-03-dg0-resource-lifecycle.md)记录），修法是新增 `offset_cached()` 原子快照，让已持 State 锁的路径不再反向取 COW 锁。`prima-x86_64-ostd/src/sync.rs` 的 `StaticCell<T>` 不区分锁层级。
- **O4 · 恢复拓扑是编译期常量与 feature 分支**。`user/services/src/servicemgr.rs` 的 `SERVICE_TABLE: [(u64, u64); SERVICES]` 只有"名字 → 行为码"两列，`SERVICES = 6`、`STORE_SLOT = BASE_FIRST + 2`、`STORE_STACK_PAGES = 40`、`STORE_VOLUME_PAGES = 128` 等全是常量；注释自述"加一个服务 = 表里一行 + 一个二进制 + init 移交一对 cap（'init 零改动'尚未做到）"。`user/services/src/supervisor.rs` 的重启路径大量使用 `#[cfg(feature = "store-restart")]`、`#[cfg(feature = "manager-recovery")]`，每种恢复场景对应一个专用镜像与 `restarts` 标记位。[recovery 主题](../../architecture/topics/recovery.md)明确"重建范围仅基础服务+tty，默认客户端接入、驱动/LibOS 恢复、再派生/Store 重启失败注入与断电持久仍未做"。
- **O5 · 形式化细化昂贵且分片**。[Rust 句柄源码细化切片](2026-10-31-rust-handle-refinement-design.md)把 Charon/Aeneas 的 Rust → Lean 细化限定在 `kernel/src/handle.rs` 的 `Handle::new` 与 `Handle::next_generation`；设计文档声明"不扩大为整个槽表"。其信任边界包括 rustc / Charon / Aeneas / Rust core 标准模型，且标注"没有形式证明翻译器本身"。
- **O6 · "声明"机制已有雏形；unsafe 分布比想象中集中**。
  - `prima-abi/src/program_contract.rs` 已有 ELF note 形式的 persona 与 adapter 版本声明（`NOTE_TYPE = 0x5052_494d`、`LAYOUT`、`ADAPTER_MAJOR/MINOR`），由宿主工具与装载器校验——可作为服务清单的种子。
  - unsafe 实际分布：`kernel/src` 零 unsafe（`#![deny(unsafe_code)]`）；`prima-x86_64-ostd` 是唯一信任面（约 132 处）；`prima-user` 的 `allow(unsafe_code)` 多数只是给 `#[unsafe(no_mangle)] extern "C" fn _start` 入口标注，真正的 unsafe 集中在 `service.rs` 的 `wal_region` / `store_volume` / `switch_control`（把固定 VA 转成 `&'static mut [u8]`）与 `smp_stress.rs` 一处；`fs/redoxfs` 在堆实现（`GlobalAlloc`/`Allocator`/`Arena::initialize`）与上游 `unsafe fn read_at` trait 适配；`libos/*` 仅入口标注。

---

## 3. 建议一：类型层不变量——把文档契约变成"写不出来的错"

### 3.1 Theseus 的对应机制

Theseus 的 intralingual design 主张：OS 的职责应当尽量用实现语言本身的机制表达，让编译器而不是运行时或人来做检查。落到工程上就是两句话：**能用类型表达的约束不要写成注释**；**危险操作只允许出现在受信核心，其余代码接触不到**。PrimaOS 已经做到了第二句的内核部分（零 unsafe 内核 + 唯一 `prima-x86_64-ostd`），第一句还没有开始。

### 3.2 为什么 PrimaOS 需要它

O1–O3、O5 描述的是同一件事的三面：PrimaOS 的安全论证目前**集中在形式化一侧**（Lean 模型与源码细化），而**类型系统一侧几乎未被使用**——内核传给 `vspace`/`frames` 的参数全是裸 `u64`，`prima-x86_64-ostd` 的 safe API 需要调用方自行遵守文档契约。这带来三个后果：

1. `prima-x86_64-ostd` 无法宣称 sound，因为 safe `fn` 的误用可导致 UB（例如把物理直映射地址当用户 VA 传给 `mm::read_u64`，或两次调用 `bytes_mut_at` 得到别名 `&'static mut`）。
2. 每一条要靠 Aeneas/Lean 兜住的契约都要付出"分片提取 + 蒸馏 + 证明 + 工具链锁定"的高成本（O5），而绝大多数契约**不值得上证明**，只值得让错误的调用写不出来。
3. 用户态与服务层（`prima-user`、`libos`、`fs`）在 Lean 映照边界之外，目前完全靠测试；类型层是唯一能低成本覆盖它们的机制。

定位：类型层不是 Lean 的替代品。类型管**形状**（谁能拿到什么、能否重复、先后次序），Lean 管**语义**（状态机转移、表示不变量）。三层投入应为：**类型（零证明成本，覆盖全量）→ 测试 → 源码级细化（高成本，只用于核心不变量）**。

### 3.3 设计

以下四项按"代价从低到高"排，可以独立落地。

#### A. 透明 newtype 先行

用 `#[repr(transparent)]` 包出区分性类型，先消除"参数按位置传错"这一整类缺陷：

| 新类型 | 取代 | 说明 |
|---|---|---|
| `PhysAddr` / `FramePhys` | 裸 `u64` 物理地址 / 帧号 | 物理地址与虚拟地址不可互换 |
| `RootPhys` | 页表根物理地址 | 只能由分配器或 syscall 解码点从外部值构造 |
| `UserVa` / `KernelVa` | 裸 `u64` 虚拟地址 | 用户区间与内核区间分离；`MappedRegion` 的构造参数 |
| `SlotIdx` / `TaskId` / `NameCookie` | 裸 `u64` / `u32` 标识 | 都是"小整数"，类型不同 |
| `OwnerDomain` / `Epoch` | 裸 `u32` / `u64` | 配额域与实例代次 |

这些 newtype 到 MIR 就是整型，无运行时成本，也不应妨碍 Charon/Aeneas 现有的提取（newtype 是透明的，提取后仍按 `u64` 处理，只需小验证一次；若某处提取不认，保持该处旧签名即可，不阻塞全局）。

#### B. `MappedRegion`：让"已映射"成为类型前提

把 `mm.rs` 的裸访问器改为只能通过一个由**成功映射**产生的值来调用：

```rust
/// 只由成功的映射操作构造；构造器私有。
/// 存在值 => 该 [va, va+len) 在内核视角下已映射且权限符合类型参数。
pub struct MappedRegion<const WRITABLE: bool> {
    va: u64,
    len: u64,
}

impl MappedRegion<false> {
    pub fn read_u64(&self, off: u64) -> Result<u64, RegionError> { /* 边界检查 */ }
    pub fn read_bytes(&self, off: u64, out: &mut [u8]) -> Result<(), RegionError> { /* ... */ }
}

impl MappedRegion<true> {
    pub fn write_u64(&mut self, off: u64, value: u64) -> Result<(), RegionError> { /* ... */ }
    /// 独占借用；不复存在两个可同时使用的 &'static mut。
    pub fn bytes_mut(&mut self, off: u64, len: u64) -> Result<&mut [u8], RegionError> { /* ... */ }
}
```

效果：

- 拿不到 `MappedRegion` 就没有可读的 VA——"va 必须已映射"从注释变成前提，**传错地址在 safe 代码里不可表达**（要传错得先构造出另一个已映射区，那就真的是另一个合法区域，不产生 UB，只产生错误数据）。
- `bytes_mut_at` 的 `&'static mut [u8]` 二次别名为 UB 的问题被 `&mut self` 独占借用替代。
- `fill_zero` 的"独占且非 MMIO"契约用 `&mut MappedRegion<true, Kind = Ram>` 之类的第二个类型参数表达（`Mmio` 与 `Ram` 分开），访问 MMIO 的权限由类型区分。
- 物理直映射区通过 `KernelDirectMap` 类型提供 `region(phys: PhysAddr, len) -> Option<MappedRegion<true>>`，越出直映射边界（O1 里最容易错的场景）返回 `None`。

#### C. `VSpaceRoot`：页表根的所有权

```rust
/// 不可 Copy / Clone；构造仅来自 allocate_root_frame / 受审计的解码点。
pub struct VSpaceRoot {
    phys: RootPhys,
    _private: (),
}

impl VSpaceRoot {
    pub fn map_4k(&mut self, va: UserVa, frame: FramePhys, flags: LeafFlags) -> Result<(), VspaceError>;
    pub fn unmap_4k(&mut self, va: UserVa) -> Result<FramePhys, VspaceError>;
    pub fn clone_cow(&self, ...) -> Result<VSpaceRoot, VspaceError>;
}

impl Drop for VSpaceRoot { /* 归还/记账 root 帧，由审计断言兜底 */ }
```

效果：

- `map_4k(root_phys, ...)` 的 `root_phys` 只能从活的 `VSpaceRoot` 借出；"向已释放的根写页表项""把 A 任务的根映射进 B 任务"在 safe 代码里写不出来，只能写 `unsafe` 并显式过审。
- 与 7-D 报告里"Store 替换未销毁旧栈/数据段导致泄露"这类孤儿问题形成结构上的预防：根有所有者，Drop 与 `FrameRegistry` 对账。
- 需要按模块分批迁移：先在 `vspace.rs`/`frames.rs` 内部改造，调用方逐片替换，旧签名保留为 `#[deprecated]` 或仅 `pub(crate)`，避免一次性大改触碰 6 万行内核与现有 QEMU 见证。

#### D. 锁层级：把 DG-0 的锁序表变成类型

给 `StaticCell<T>` 增加层号参数，按 DG-0 记录的全局锁序为每把锁标注层级，持低层 guard 才能取高层锁：

```rust
pub struct StaticCell<T, const LAYER: u8> { /* ... */ }

// 约定层号（与 DG-0 单向锁序一致）
// COW = 1, State = 2, Frames / Arena / Audit = 3
// 仅当当前已持 guard 的层号 < 目标层号时，才提供 lock()/with_mut() 入口。
```

若实现上不想改动 `with` 的闭包签名（guard 不跨调用传递），可以只做静态检查的近似：把 `StaticCell` 改成 `StaticCell<T, const LAYER: u8>` 并用一个编译期公式（如按层号排序的 `LockToken` 类型）约束"在持某层的闭包内只能访问更高层的单元"。最简起步：先在 `cow.rs` 与 `mem.rs` 的 COW↔State 这一对锁上做一层 `LockedAt<State, 2>` / `LockedAt<Cow, 1>` 标记，证明机制可行再铺开。

### 3.4 边界与不宣称

- 类型不"证明"unsafe 内部 sound。`MappedRegion` 内部仍调用 `ptr::read_volatile`，其正确性依赖构造器与页表维护逻辑——区别是**误用面从全体调用者缩小到少数构造器**，可以为每个封好的 API 单独声明"仅使用 safe 代码时不会触发 UB"，把 `prima-x86_64-ostd` 的"不宣称 sound"逐项收窄。
- Rust 没有线性类型：`mem::forget` 可泄漏 token，`Drop` 不保证执行（abort 路径）。所以类型层保证的是"**至多一次**"（affine）而非"恰好一次"；"恰好一次"的完成语义仍归 Lean/测试。
- 不要追求"把 36 个 Right 全参数化到 `Capability<R>`"：位集组合会爆炸。能力句柄先做 newtype 区分（`HandleId`/`TaskId`/`SlotIdx`），再对 2~3 条最高频路径（如 `TaskSend`、`SegMapR`）试用 typestate 即可。

### 3.5 验收与工作量

- 负例测试：用 `trybuild`（或项目现有宿主测试设施）写 `compile_fail` 用例——两次 `bytes_mut`、把 `PhysAddr` 当 `UserVa`、丢弃 `VSpaceRoot` 后使用、低层 guard 内取同层锁——全部必须编译失败。
- 回归：`cargo test --workspace`、`cargo xtask lint`；涉及内核签名变化的片加跑 `cargo xtask test` 或对应 `test-*`。
- 首批目标（S~M）：`MappedRegion`（改 `mm.rs` 加 `vspace.rs` 的关键调用点）+ `VSpaceRoot`（`frames.rs` 分配器返回类型）+ `service.rs` 的 WAL slot 句柄（E）。`StaticCell` 层号（D）单列为后继片。

---

## 4. 建议二：服务清单与依赖图——把"逐 feature 的重启顺序"变成图计算

### 4.1 Theseus 的对应机制

Theseus 的 `LoadedCrate` / `LoadedSection` 为每个组件保存逐 section 的双向依赖（出边：我调谁；入边：谁调我），来源是编译产物中的 `.rela.*`。因此当某个 cell 要被替换或卸载时，系统**已经知道**影响集，`CrateNamespace` 据此重新解析符号、重链。关键不是"依赖图"这个词，而是：**依赖是构建产物的派生数据，不是人手写的清单；替换前先算影响集**。

### 4.2 PrimaOS 的现状与代价

O4 所示：服务拓扑活在编译期常量与 `#[cfg(feature = ...)]` 里。具体表现：

- `SERVICE_TABLE` 只有名字与行为码两列；**谁依赖谁的端点、谁会因为某服务重启而失效，没有任何数据结构描述**，只存在于 `servicemgr.rs` 与 `supervisor.rs` 的人写控制流（"Store 就绪后撤销旧 `fs`/`svc` 并重绑"）。
- 结果就是 [recovery 主题](../../architecture/topics/recovery.md)里那一长串范围声明：每种恢复场景一个 feature 镜像、一套标记位、一份 QEMU 见证；"驱动/LibOS 恢复未做"不是不想做，而是每加一种就要改一遍常量、分支和镜像。

代价会随服务数量线性增长，且无法回答两个恢复必需的问题：**这个组件挂了，哪些客户端会失败？重启后它必须先跟谁重新协商？**

### 4.3 清单格式（草案）

把"服务组声明"从代码常量提升为构建期生成的只读数据，随镜像下发。字段建议：

| 字段 | 含义 | 示例 | 来源 |
|---|---|---|---|
| `name` | 服务名（协议里的 `u64` 名标签） | `store` | 现有 `SERVICE_TABLE` 第一列 |
| `behavior` | 行为码 | `SERVICE_BEHAVIOR_STORE` | 现有第二列 |
| `provides[]` | 对外提供的名字/端点 + 协议版本 | `{ "endpoint": "fs", "proto": "vfs@2" }` | 服务入口协商用到的 tag/protocol |
| `consumes[]` | 依赖的端点、协议版本、是否必需 | `{ "endpoint": "blk", "proto": "block@1", "required": true }` | 服务发出请求用到的 `SERVICE_*_TAG` |
| `resources.stack_pages` 等 | 栈/段/卷配额 | `40`、`128` | 现有 `STORE_STACK_PAGES` 等常量 |
| `roots[]` | 需要监督者或者父级持有的持久段根 | `["control", "volume"]` | 现有 `create_store_roots` 的四段 |
| `persona / adapter` | ELF note 已有的 persona 与适配版本 | `native`, `adapter 1.0` | `prima-abi/src/program_contract.rs` |

示例（Store）：

```json
{
  "name": "store",
  "behavior": "store",
  "provides": [{ "endpoint": "fs", "proto": "vfs@2" }],
  "consumes": [],
  "roots": ["control", "volume"],
  "resources": { "stack_pages": 40, "volume_chunks": 3, "volume_chunk_pages": 128 },
  "persona": "native"
}
```

### 4.4 怎么生成、怎么用

**生成（构建期，单一事实来源）**：由 `xtask` 或 `prima-initgen` 在打包镜像时生成；能从代码/ELF 自动导出的尽量自动导出：

- `persona`/`adapter` 直接取自 `program_contract` 的 ELF note；
- 端点与协议版本从各服务入口协商与 `protocol.rs` 的 `SERVICE_*_TAG` 表归类；
- 栈与段常量从现有代码迁出到清单，代码反过来读清单生成（`const` 由生成代码提供），消灭"清单与代码两处漂移"；
- 清单与二进制一起打包进服务映像，`cargo xtask lint` 校验清单条目与实际 ELF/常量一致（类似现在 `docs.py check` 对 catalog 的新鲜度检查）。

**消费（运行期，只读）**：

1. `servicemgr` 不再线性扫描 6 项常量，而是读清单建注册表；
2. `supervisor` 在某组死亡时：取反向边（谁的 `consumes` 指向该组的 `provides`）→ 得**影响集**与**再授权义务** → 拓扑排出重启顺序（被依赖者先起）→ 对影响集内的客户端按协议版本决定"重连"还是 `ESTALE` → 自动生成要交给新实例的根与 cap 清单（现在 `create_store_roots` 手写"四段根"的地方由 `roots[]` 驱动）；
3. `init` 的移交清单同样由清单展开，顺带补上 `SERVICE_TABLE` 注释里"init 零改动尚未做到"的缺口。

**粒度边界**：不需要 Theseus 的 section 级或符号级链接，也不在核内做动态链接。PrimaOS 只需要**服务组 / 端点 / 能力**粒度的静态图；内核不读清单（内核保持不理解服务名，`kernel/src/user.rs` 里"服务叫什么不再进入内核目录生成路径"的边界不能破）。

### 4.5 验收与风险

- 等价回归：`test-restart`（14 用例×2）、`test-manager-recovery`、`test-supervisor-store-restart` 等现有场景全部照旧通过——清单只是把同一顺序算出来，不应改变语义。
- 新增 host 单测：构造含假节点（如 `A consumes B`）的清单，断言杀死 B 后的影响集、重启顺序与 `ESTALE` 集合；再断言删除一条 `consumes` 后结果按预期变化。
- 风险：清单成为新的手写文档而漂移——用"生成 + lint 一致性校验"把漂移变成门禁失败；不要把策略搬进内核。

---

## 5. 建议三：状态归属账本——资源视角之外补一个"状态视角"

### 5.1 Theseus 的对应机制：state spill

定义：组件 A 在处理组件 B 的交互后留存了 B 的变更状态，使双方后续正确性都依赖这份状态。后果一是**命运绑定**（B 换掉或崩掉，A 手里的状态变脏，无法单独重启），二是**替换困难**（新实例起不来或起来后与旧副本冲突）。

PrimaOS 的 DG-0 是一张高质量的**资源**生命周期表：能力、页帧、会话、OFD、设备、DMA、审计，每种都有所有者、身份代次、准入、回收与失败语义。但它回答的是"资源归谁、怎么算、怎么退"；Theseus 的问题回答的是"**状态**归谁、替换时怎么交接"。两者不重合，也不冲突。

### 5.2 正面样例与缺口

正面样例（已经做对，值得显式化）：Store 的控制段与卷块根**不由 Store 进程自己持有**，而由监督者在重启时持有、移交仅映射副本、新 epoch 从同一根再派生（[recovery 主题](../../architecture/topics/recovery.md)的 supervisor-store / store-restart 链）。这正是"状态不驻留在使用它的组件里"——没有 spill，所以进程崩溃不等于状态丢失，替换只需换执行者。

缺口：没有一份按服务组列出的状态归属表，于是"哪些状态需要这样处理"依赖每次设计的即兴判断。**候选审计项**（仅列位置供逐项核实，本文不作断言）：

- `prima-user/src/servicemgr.rs` 的 `registry[]`、在途请求/引用计数、会话与 OFD 关联；
- LibOS Linux 侧的 fd 表、OFD、socket 状态与 `libos/linux` 代理会话映射；
- Namespace 绑定与名字缓存（谁持有旧名字的解析结果，重绑后何时失效）；
- `prima-user/src/store.rs` 除 WAL 水位与卷根之外的会话/缓存状态；
- `service.rs` 的 WAL 两槽切换窗口与在途确认（与监督者移交窗口重叠的部分）。

### 5.3 账本格式与规则

按 DG-0 同一体例（同样的表头风格、同样的"契约+实现+限制"三列），按服务组逐项填写：

| 状态项 | 权威副本 | 副本/缓存持有者 | 组替换时动作 | 现契约出处 |
|---|---|---|---|---|
| 例：Store 控制段（WAL 两槽、切换头） | 监督者持有段根；Store 仅映射副本 | Store 进程地址空间 | 移交：监督者向新 epoch 再派生 | DG-5 恢复协议、supervisor-store-restart 报告 |
| 例：fd 表 / OFD 引用 | 待核实 | 待核实 | 待核实 | 待核实 |

**规则（写入评审清单）**：凡"组件 A 持有属于 B 的状态"且没有明确移交协议者，必须二选一——移回所有者，或登记为显式 spill 并写明失效/重建语义（例如"重启后该缓存一律作废，客户端须重新 OPEN 并收到 ESTALE"）。前者优先。

### 5.4 产出与验收

- 一份 `state ownership` 账本（可作为 DG-0 的后继冻结件或独立 spec），每个服务组一节；
- 对账方法：为每个状态项找出对应代码位置与现有测试（没有测试的标缺口）；
- 评审验收：新增或修改服务组时，PR 必须更新本表，否则不过评审——与项目现有"改协议必须更新 compat 台账"的纪律同构。

这条建议几乎不花工程成本，但它同时是建议四的输入：热替换要交接什么，全在表里。

---

## 6. 建议四：计划内热替换——DG-5 的推广目标

### 6.1 Theseus 的对应机制

Theseus 的终极主张是"任意组件运行时替换不重启"，且**各层共用同一条替换路径**：定位组件边界与依赖 → 停流 → 装入新件 → 重链/重绑 → 退役旧件。它的可移植部分不是动态链接器，而是这条流程的抽象。

### 6.2 PrimaOS 已有零件与缺口

| 机制 | 今天用途 | 热替换还需要补什么 |
|---|---|---|
| `epoch` / `incarnation` 不复用（`Formal.Incarnation` 已证） | 重启后旧 cookie 不复活 | 无需改动，直接复用 |
| Namespace 重绑（`test-manager-recovery` 中 `fs` 重绑到新实例） | 崩溃恢复后重建路由 | 活进程主动发起的重绑时序 |
| 受管组与 `GroupDestroy`（G1） | 杀死旧组全部成员 | 新旧实例共存窗口的组成员/能力归属（现在是"全杀"） |
| WAL 请求身份、去重、确认水位 | 崩溃后重连不重放 | **活进程上**的排空：停止受理 → 确认水位 → 交接 |
| 监督者持段根、向新 epoch 再派生 | Store 崩溃重启 | 计划内升级时的移交窗口与旧实例退役 |
| 端点协商（`negotiation_word`、adapter major/minor） | 装载期兼容检查 | 替换时的版本兼容判定与新端点重新公告 |

### 6.3 第一切片建议

只做"**同组、同二进制（或仅构建号/小版本不同）的实例替换**"，选 Store 或 tty 均可，**不动内核**：

1. 管理员/自触发路径向监督者请求替换组 G；
2. 旧实例停止受理新请求，WAL 与确认水位排空；
3. 监督者按现有"四段根"路径向新实例移交（复用 `supervisor-store-restart` 已验证的动作）；
4. Namespace 把该组的名字重绑到新实例（复用 manager-recovery 的动作），新实例宣布就绪；
5. 旧实例退役、旧 epoch 句柄统一失效；客户端要么透明重连（同协议版本），要么收到 `ESTALE`（协议版本不兼容）。

验收：现有 `test-restart` / `test-manager-recovery` 作为回归；新增一个 `test-live-replace` 类 QEMU 场景（计划内、非崩溃触发），观察旧 epoch 句柄失效、已打开 fd 的明确语义、确认水位不丢不重、以及客户端重连结果。

### 6.4 价值与重审触发

这一步做成，H2/H4 关于"可替换 personality"的主张就从"崩了能起来"推进到"能在线替换"；而且带着页表隔离与能力校验做在线替换，比 Theseus 在单地址空间里做更可辩护。**重审触发**：建议二、三落地后；或有真实需求（如驱动/LibOS 升级不能停机）出现时，再决定是否纳入阶段 8 候选。

---

## 7. 建议五：unsafe 边界的两处小修

核对代码后需要修正一个常见初判：unsafe 在 `prima-user`、`fs`、`libos` 里**不是大面积问题**。`prima-user` 的 `#[allow(unsafe_code)]` 绝大多数只为 `#[unsafe(no_mangle)] extern "C" fn _start` 入口标注（新 edition 语法要求）；真正的 unsafe 只在 `prima-user/src/service.rs`（`wal_region(slot)`、`store_volume()`、`switch_control()` 把固定 VA 转成 `&'static mut [u8]`，同一 slot 二次调用即别名）与 `smp_stress.rs` 一处；`fs/redoxfs` 在堆实现与上游 `unsafe fn read_at` trait 适配；`libos/*` 仅入口。因此只保留两个小动作：

1. **`service.rs` 固定映射句柄**：把 `wal_region(slot) -> &'static mut [u8]` 改为由受审小模块（如 `fixed_map.rs`）发出的单例 token（`WalSlot`、`VolumeRegion`、`SwitchHeader`，同一 slot 只能构造一次，借用检查器保证不重叠），函数签名保持内部可见；这与建议一的 B 项同源，可合并实施。
2. **unsafe 台账**：在 `cargo xtask lint` 里维护一份机器可读清单（文件、行/项目、原因、契约文档、复审条件、目标失效时间）；新增 `#[allow(unsafe_code)]` 或 `unsafe` 块未登记即 lint 失败。原则："未接触不可信输入的代码应零 unsafe；必须 unsafe 处收敛在有契约与测试的小壳里。"

---

## 8. 不拟吸收的部分

| Theseus 的做法 | 不吸收的理由 |
|---|---|
| 单地址空间（SAS）+ 单特权级（SPL）、语言级隔离替代硬件隔离 | 与 H2/H3 冲突（互不信任的多 LibOS 共享内核必须有页表级隔离）；会让 TCB 变成整个 rustc + 全部代码；Lean 细化失去可指对象 |
| cell ≈ crate 的逐 crate 运行期装载、逐 section 动态链接、核内符号解析 | 这是 Theseus 为"核内组件热替换"付的代价；PrimaOS 的方向是缩小 TCB 与可验证性，核内再养一个动态链接器是逆向而行。服务级可替换性已在用户态以能力/名字/清单实现 |
| 用"cell"重构内核源码本身 | 无必要。内核的分层按 COSIR 抽象层与模块组织已经服务于形式化与审计；强行拆 crate 只增加边界成本 |
| Theseus 的代码、构建系统与评估数字 | 仓库近两年停更、仍是原型；其仓库/文档/证据纪律远不如 PrimaOS 现有体系，且其性能评估绑定在 SAS 假设上，不可迁移 |

---

## 9. 落地路线与验收总表

| 顺序 | 建议 | 形态 | 前置 | 最小验收证据 |
|---|---|---|---|---|
| 1 | 一（B/C/E）：`MappedRegion` + `VSpaceRoot` + `service.rs` 固定映射句柄 | 代码分片 + 负例测试 | 无 | 编译失败负例齐备；`cargo test --workspace`、`cargo xtask lint`；内核签名变动片跑对应 `cargo xtask test` |
| 2 | 一（D）：`StaticCell` 层号 / COW↔State 锁序类型化 | 代码分片 | 1 的 newtype 习惯 | 同层嵌套取锁编译失败；现有 QEMU 不回归 |
| 3 | 三：state spill 账本 | 文档（spec 或 DG-0 后继） | 无（可与 1 并行） | 每个服务组一节；候选状态项逐项定位到代码/测试或标缺口 |
| 4 | 二：服务清单与依赖图 | spec + 构建生成 + 运行期只读查询 | 无（可与 1/3 并行） | 清单与 ELF/常量一致性 lint；host 图算法单测；现有恢复场景 QEMU 等价回归 |
| 5 | 四：计划内热替换第一切片 | spec + QEMU 见证 | 2、3、4 | `test-live-replace` 类场景两轮一致；旧 epoch 句柄失效、fd 语义明确、确认水位不丢不重 |
| 6 | 五（2）：unsafe 台账 | lint 门禁 | 无 | 未登记 allow 即失败 |

> 以上任何一项都**不改变**阶段 7 的九轨勾选状态；是否立项、挂在哪个 DG/STAB 编号下、是否进入阶段 8，由作者按现有阶段裁决流程决定。

## 10. 适用范围与重审触发

- **适用**：PrimaOS 仓库（HexArc 内核、`prima-x86_64-ostd`、`prima-user` 服务、`prima-abi`、`prima-initgen`、`xtask`）的架构与工程实践评审。
- **不适用**：不构成对 Theseus 的完整技术评价（未审计其全部源码与评估）；不覆盖 `cosir/`、`lean/` 模型的修改建议；不构成性能主张。
- **重审触发**：PrimaOS 内核签名或 `prima-x86_64-ostd` 重写；服务清单落地或服务数超过现有 6 个；DG-5 范围扩张到驱动/LibOS 恢复；计划内热替换立项；Theseus 仓库恢复活跃并发布新版本。

## 11. 参考与代码定位（2026-12-20 快照）

**外部**
- Boos, Liyanage, Ijaz, Zhong. *Theseus: an Experiment in Operating System Structure and State Management.* OSDI 2020.
- The Theseus OS Book（`theseus-os.com/Theseus/book`）：设计与结构、intralingual design、状态管理章节。
- OSDI 2020 论文 §1、§3–§5；KISV 2023（轻量级正确性）；EuroSys 2017（state spill 实证）。

**仓库内（符号优先，行号仅供定位）**
- `prima-x86_64-ostd/src/lib.rs`（"不宣称 sound"的自我限定）、`mm.rs`（`read_u64`/`bytes_mut_at`）、`arch.rs`（`write_cr3`/`wrmsr`/`ltr`）、`sync.rs`（`StaticCell`）、`sync/lock.rs`（IRQ-safe 锁与 guard）。
- `kernel/src/vspace.rs`（`map_4k`/`read_leaf`/`clone_root_cow`）、`frames.rs`（`FrameRegistry`/`allocate_root_frame`/`allocate_table_frame`）、`cow.rs`（`offset_cached` 与锁序注释）、`handle.rs`（Aeneas 切片的两个入口）。
- `prima-user/src/servicemgr.rs`（`SERVICE_TABLE`、`SERVICES`、`STORE_SLOT`、`STORE_STACK_PAGES`）、`supervisor.rs`（`#[cfg(feature = "store-restart")]` 等、`create_store_roots`）、`service.rs`（`wal_region`/`store_volume`/`switch_control`）。
- `prima-abi/src/program_contract.rs`（ELF note 契约）、`prima-initgen/src/code.rs`（服务/收据/常量布局）、`xtask/src/lint.rs`（lint 门禁）。
- [Rust 句柄源码细化切片](2026-10-31-rust-handle-refinement-design.md)（Aeneas 细化范围）、[DG-0 资源生命周期总表](2026-12-03-dg0-resource-lifecycle.md)（资源生命周期与锁序）、[recovery 主题](../../architecture/topics/recovery.md)（DG-5 证据链与限制）、[Redox 工程资产与架构借鉴评估](2026-12-06-redox-engineering-adoption.md)（同体例的借鉴评估先例）。
