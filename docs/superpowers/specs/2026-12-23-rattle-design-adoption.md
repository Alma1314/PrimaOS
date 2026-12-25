---
id: proposal-rattle-design-adoption
kind: specification
authority: scoped-design-proposal
status: proposal
lifecycle: current
updated: 2026-12-25
---

# Rattle 设计借鉴提案：契约分层、信任边界账本与面向 Agent 的证明纪律

作者在 2026-12-23 要求评估参考 Rattle 的设计。本提案只记录可以借鉴的方法与边界：先把
现有“Rust 实现—Lean 参考语义—host/QEMU 证据”的信任边界写清楚，再考虑源码级契约和无
panic 义务。它不引入新语言、新工具或上游代码，不改变原语语义、ABI、阶段状态或任何退出
勾选。

**排期更新（2026-12-25）**　[阶段 7 执行计划](../plans/2026-11-06-stage7-execution.md)和[综合路线图](../plans/2026-12-21-post-stage7-roadmap.md)已纳入分阶段试点。下文保留原提案范围，排期不代表已完成重放或批准新增 CI 门禁。

**建议先批准的工作范围**是为一个已有源码细化的函数补齐证据索引，并验证审阅者能发现过期或越界的结论。第二步才扩展到有状态的能力操作。引入实验性语法、扩大 CI 阻断范围和更换工具链分别决策。本提案中的“采纳”均指建议，尚无新增验收结果。

判断试点是否有用，可以从两个具体问题入手。

1. 如果句柄代次耗尽后错误地回到 1，哪条定理会拒绝该变化？能否确认失败来自证明义务，而非工具缺失？
2. 如果一次失败的 `cap_drop` 已经改写了 Rust 状态，仅比较返回值能否发现？需要额外观察哪些字段？

## 1. 适用范围与提案效力

- 上位依据为[架构白皮书](../../authority/prima-os.md)、[原语规范](../../authority/cosir-primitives.md)
  与[当前阶段](../../authority/implementation-stages.md)。证据分类与结论边界沿用
  [证据规则](../../architecture/evidence.md)；Lean 模型与 Rust 模型的逐字段映照以
  [Lean 映照契约](../../../lean/README.md)为准。
- 现有源码细化链见[S6 句柄源码到 Lean 的首个细化切片](2026-10-31-rust-handle-refinement-design.md)：
  `kernel/src/handle.rs` 的两个方法经 Charon/Aeneas 提取后与 `Formal.KernelHandle` 对接，
  证明依赖的 TCB 已在[细化定理](../../../lean/refinement/Refinement/Handle.lean)头部声明。
- 外部观察来自 [anthropics/rattle](https://github.com/anthropics/rattle) 仓库 README、
  [THREAT_MODEL](https://github.com/anthropics/rattle/blob/main/rattle/docs/THREAT_MODEL.md)、
  `docs/GUIDE.md` 与 `antt/` 说明，查阅日期 2026-12-23。该仓库是 2026-12-17 以 Apache-2.0
  发布的研究预览，官方标注不维护、未安全审计、不得用于生产或验证不可信代码；本文只把它
  当设计观察，不采信其未经核实的性能与正确性宣称，链接指向可变内容，不作为构建输入或证据。
- 提案不改变任何 profile、白名单、冻结契约与 `docs/authority/` 下的权威文本；后续若采纳
  某项，须各自另立 spec/plan/report 并遵守文档治理。

## 2. 现状与借鉴映射

| Rattle 的机制 | PrimaOS 现有对应物 | 差距 | 本提案建议 |
|---|---|---|---|
| 函数级 `requires`/`ensures` 契约随源码书写 | 契约主要写在 `docs/authority/cosir-primitives.md` 与 `lean/Formal/*.lean` 的参考函数中；性质定理分散（如 [Drop.lean](../../../lean/Formal/Drop.lean)） | 源码与 Lean 之间没有可检索的逐操作契约清单；规范条款与定理无一一对应 | **改造采纳**：源码契约作为轻量断言，Lean 侧补 `*_spec` 契约定理（§3.1） |
| `#[total]` 标注函数终止、不 panic | 内核零 `unsafe` 规则、`cargo xtask lint`、`cargo xtask tcb`；部分模型用可判定 `Bool` 链 | 无“核心路径无 panic”统一子集与清单；终止性/panic 义务散落在评审里 | **采纳**：定义核心路径 no-panic 子集与记录方式（§3.2） |
| 威胁模型列出 TCB、环境假设、已知漏洞与不传递项 | [证据规则](../../architecture/evidence.md)覆盖证据等级；[Lean README](../../../lean/README.md) 有“不覆盖”段；`lean/refinement` TCB 写在文件头；TCB 行数由 `cargo xtask tcb` 量 | 信息分散，切片级“这条定理到哪一层为止”需要读者跨多份文档拼 | **优先采纳**：切片级信任边界账本（§3.3） |
| MIR 上有完整语义，前端源码→MIR 受信任，后端经验证 | Lean 语义在 cosir 参考模型与 `Formal.*` 层；Rust 源码细化仅有 `Handle` 两个方法；无自己的编译器后端 | 无编译链验证；模型 → 真实二进制的传递靠 host 对拍、QEMU 与人工评审 | **不照搬**：沿用分层证据，不追求端到端证明（§4） |
| 规范写成可执行参考实现（解释器/参考库）再证一致 | cosir host 参考模型、`cosir/tests/lean_backtrace.rs` 对拍、[7-H](../../superpowers/reports/2026-12-22-stage7-7h-aarch64-mechanisms.md) 的 61 行参考观察与 QEMU 逐行比对 | 已是既有做法，但并非每片新机制都明确写为前置要求 | **制度化**（§3.5） |
| 面向 Agent 的证明工程：可预测显式证明、声明级并行与缓存、禁止削弱契约 | Lean 固定版本、`autoImplicit=false`、`warningAsError=true`；`AGENTS.md` 与阶段维护规则要求证据充分才可勾选；`check_handle_refinement.py` 含公理审计与 mutation | 缺少成文的“不得为过检查削弱契约/定理/负例”硬规则；超大模块影响增量检查 | **吸收纪律，不换证明器**（§3.4） |
| 编译性能目标（debug 快 10 倍、增量 <100ms、O3 对标 LLVM） | 项目不设语言/编译器性能目标，关注 OS 机制与验证 | 不适用 | **不采纳**为承诺或指标 |

## 3. 采纳项与边界

### 3.1 契约分层：源码断言与语义规范分开

每条契约先写清输入域、允许调用者、可观察状态、结果和未建模字段。为可变状态定义投影 `π`，只比较双方都表达的字段。返回值相同而状态不同也应判为分歧。对并发操作还需指定观察时点和允许的交错，单步模型不自动覆盖并发执行。

| 义务 | 最小检查 | 容易遗漏的反例 |
|---|---|---|
| 可达与成功 | 给出合法输入见证，证明满足充分条件时存在结果，再验证结果满足后置条件 | 永远返回失败的实现也能满足“若成功则正确” |
| 拒绝与原子性 | 按上位契约逐类核对错误与失败后状态，列明允许改变的字段 | 返回正确错误码之前已经消耗能力 |
| 状态保持 | 明列允许修改的字段，核对其余可观察字段与不变量 | 操作目标正确，但连带删除子能力 |
| 层间对应 | 声明输入关系、返回值映射和状态投影，逐项标明定理、有限对拍或未覆盖 | Lean 的 `none` 被误读成对具体 errno 的证明 |

源码层优先用现有 Rust 测试和可执行谓词。可单独评估固定工具链上的 `core::contracts`，先用最小正反例核对特性、启用条件、违约行为及对 `const fn` 和提取器的影响。只在隔离的宿主试验中启用，禁止将可能 panic 的断言用于生产输入校验。特性不可用时记录实验失败，继续其余验证。

语义层沿用已有定理，缺失的义务再补 `*_spec`。允许一个条款对应多条定理，也允许一个实现辅助函数没有独立 COSIR 操作。后一种情况应说明它支持的上层不变量。

### 3.2 `#[total]` 的对应物：核心路径 no-panic 子集

- 对内核与 cosir 关键入口，明确“无 panic”子集：禁止 `unwrap`/`expect`/越界索引/未检查算术，
  或要求 checked 操作加错误映射；检查入口并入 `cargo xtask lint`，清单按 crate 逐个评估。
- Lean 侧维持既有原则：模型函数保持可执行（`#eval` 锚是冒烟，不是定理），能用可判定 `Bool`
  链就不用经典存在性（`Formal.Revoke` 的 `descB` 已是例子）；`native_decide` 只作实例锚，
  不冒充普适结论。
- 边界：no-panic 子集是代码规则与测试对象，不等于内存安全或功能正确证明。

建议先在宿主报告中列出入口、目标、feature、构建配置、可达调用和未分析调用。检查直接 panic、断言、索引、除零、溢出以及依赖调用中的失败路径。对每个风险记录处理方式、依据、复核人和失效条件。调用图不完整时只声明已检查的范围。终止性、资源耗尽和中断上下文另列义务。

先以非阻断方式运行。只有在正例稳定、已知违规样例能触发对应诊断、例外可逐项复核后，才提议对清单内新增违规阻断 CI。工具故障单列为“未验证”。禁止用全局允许规则消除告警。

### 3.3 信任边界账本（纯文档，优先做）

- 每个验证切片产出一张账本，条目固定回答：结论/定理 → 依赖的 TCB（nightly rustc、Charon/
  Aeneas 及其 Rust core model、Lean 内核、QEMU/固件）→ 有效层级（Lean 参考模型 / cosir
  host / QEMU / 实机）→ 明确的不传递项 → 重放命令。
- 已有素材可直接引用：[Lean README](../../../lean/README.md) 的映照限制与“不覆盖”段、
  [证据规则](../../architecture/evidence.md) 的证据等级表、`lean/refinement` 文件的 TCB 声明、
  [句柄细化报告](../../../archive/reports/2026-10-31-rust-handle-source-refinement.md) 的限制段。
- 典型不传递项应显式登记：`Formal.*` 定理不自动传递到内核二进制；Aeneas 抽取的 Rust core
  模型在 TCB 内；静态链接进来的组件是否可信；QEMU 见证不等于实机保证。
- 该账本是对现有证据规则的切片化展开，不新增证据等级，也不改写冻结报告。

#### 账本的最小记录与失效规则

首轮将记录放在所属报告中，复用[源码清单](../../../lean/refinement/source-manifest.json)和[报告模板](../../architecture/templates/report.md)。暂不创建独立目录或复制工具链锁。下表以现有工件为例，仅示范声明边界。

| 字段 | 示例记录 |
|---|---|
| 标识与结论 | `handle.next_generation`，提取函数的返回值与 32 位受检加一相符 |
| 输入与契约 | [Handle](../../../kernel/src/handle.rs) 的代次字段，最大值返回 `None`。构造器有效性和槽位释放条件分开记录 |
| 直接依据 | [细化定理](../../../lean/refinement/Refinement/Handle.lean)中的 `source_successor_refines`，以及连接抽象释放的 `source_release_generation_refines`。后者以抽象释放成功为前提 |
| 信任假设 | 提取所用 Rust 前端、Charon/Aeneas、Rust core 模型、Lean 内核及公理审计范围。QEMU 不参与这条定理 |
| 未覆盖 | 具体槽位表的所有调用点、并发回收、机器码和硬件行为。辅助函数无独立 COSIR 调用号 |
| 重放与时效 | 按 §5.1 记录候选提交、输入摘要、工具链锁、命令、退出状态及反例。未重放前只引用原报告的历史结论 |

变更者负责列出受影响的条目，评审者核对假设、反例和证据范围。源码、生成物、抽取入口、锁文件、模型或定理变化时，相关结论对新版本标为“待复验”。投影或规范变化还需重新评审条款。历史记录保留原范围。哈希一致只能说明输入匹配，不能代替证明检查。重复维护出现后再评估机器可读清单，检查标识唯一、路径存在、声明可解析及过期记录。

### 3.4 面向 AI 的证明与协作纪律

- 成文硬规则：不得为了通过检查而削弱契约、定理、负例、检查脚本或阶段退出条件；证明与实现
  冲突时按既有规则登记偏差，而不是修改规范去迁就实现。
- 维持 Lean 现有严格设置（固定版本、`autoImplicit=false`、`warningAsError=true`、公理审计），
  证明以显式为主，控制重型 tactic 脚本带来的脆弱性。
- 超大模块（如 `Formal/RecoveryWAL.lean`，约 2.3 万行）建议在后续切片评估拆分，以利于声明级
  并行检查与增量构建；本提案不直接移动文件或改变模块身份。
- 不引入上游仓库自带的 Agent Skills 文件；项目已有 `AGENTS.md` 与文档/主题检索协议，足够承载
  上述规则。

评审时并列展示修改前后的前提、结论、量化范围、错误分支和负例。若规范确需修订，另行记录动机与受影响证据，保留原失败输入。禁止通过增加不可满足的前提、缩小输入生成范围、跳过测试或过滤差异取得通过。变异测试须核对预期失败位置，编译失败、缺工具和超时不能替代反例被拒绝。

### 3.5 可执行参考规范制度化

新机制先给出可执行参考语义或观察生成器，再实现并由 QEMU 输出与参考逐行对拍（7-H 已有先例）；
报告中同时注明参考模型范围（例如其非 POSIX/Linux 兼容模型）。这只是把既有做法写成新切片的
前置要求，不改现有语义。

对拍前固定输入、观察字段、顺序、结束标记及允许的归一化规则。参考结果从语义模型独立产生，避免直接复用被测实现计算期望值。缺行、多行、重复结束、超时或进程异常均需留证。对非确定行为先定义允许的结果集合或偏序。若无法独立生成期望值，报告须注明共同依赖。纯模型与辅助函数试点无需为凑齐层级制造 QEMU 用例。

## 4. 不采纳项与理由

- **不自制语言、不换证明器**：AnTT 未审计、不维护、生态空白；本项目资产是 Rust 工具链、Lean 4
  与 Charon/Aeneas 细化链。修改 Rust 语法也不可行——项目不拥有前端。
- **不建经验证的编译器或机器码级后端**：成本量级远超一个 OS 项目阶段目标；且 Rattle 的 x86/Linux
  模型与真机一致性按其自述也只是测试过、未证明，并不给出比本项目现有“模型 + host 对拍 + QEMU
  见证”更高的证据等级。
- **不把上游性能目标当承诺**：10 倍 debug 构建、<100ms 增量、O3 对标 LLVM 是上游 README 的远期
  目标，未作为实测采纳。
- **不引入上游代码、技能文件或依赖**：不改许可证与来源台账；如未来需要参考其实现细节，另立
  来源与许可评估。

## 5. 试点与验收（待安排）

### 5.1 先复用句柄细化链

首轮只检查 `Handle::next_generation`。沿用[现有检查脚本](../../../scripts/check_handle_refinement.py)，不要求改动生产函数或新增同义定理。以下为拟重放命令，需先按[原报告](../../../archive/reports/2026-10-31-rust-handle-source-refinement.md)准备提取与证明环境。重新生成会写入生成物，应在隔离工作树核对差异。

```sh
cargo test --locked -p prima-kernel-core next_generation_stops_at_exhaustion
python3 scripts/check_handle_refinement.py --regenerate
python3 scripts/check_handle_refinement.py --mutation-test
```

- 宿主检查须实际命中目标测试，核对 `1 → Some(2)`、`MAX−1 → Some(MAX)`、`MAX → None`。这里的 `MAX` 为 `u32::MAX`。
- 正例须记录生成物差异、源码新鲜度、证明和公理审计结果。若输入未变而生成物漂移，先解释差异再接受新清单。
- 负例须确认重置代次为 1 的变异进入证明步骤并被拒绝。外层检查脚本应返回成功，同时记录实际拒绝变异的证明。另用过期输入检查账本能否标记待复验。
- 验收产物为一张可重放的账本和一份报告。独立审阅者应能仅凭记录定位输入、结论、失败原因和未覆盖项。

### 5.2 再试有状态的 cap_drop

按 COSIR §4.5 核对 [Rust 操作](../../../cosir/src/authority.rs) 与 [Lean 参考语义](../../../lean/Formal/Drop.lean)。先用单一失败原因构造下表，再补同时违反多项条件的样例。具体 Rust 错误优先级单独核对，不能从 Lean 的 `Option` 推导。

| 输入 | 必须观察的结果 | 现有 Lean 依据 |
|---|---|---|
| 调用者持有非结构能力，另有派生子能力 | 仅目标持有位置清除，子能力位置与能力记录保持 | `drop_clears`、`drop_keeps_other`、`drop_keeps_caps`、`drop_does_not_propagate` |
| 调用者持有结构能力 | Rust 返回 `StructuralCap`，模型拒绝，比较调用前后状态 | `drop_structural_fails` |
| 调用者并非持有者 | Rust 拒绝，模型拒绝，原持有关系保持 | `drop_wrong_holder_fails` |

Rust 侧在调用前后分别保存位置、能力记录和结构标记，列出投影遗漏字段。Lean 的 `none` 不携带失败后快照，Rust 失败原子性须独立检查。故意引入“误删子位置”和“先删除再返回错误”两类变异，要求分别由保持性检查与失败快照检查捕获。仅有有限样例时，结论限定为对拍。

选择性撤销按 §4.7 单列。先定位实际 Rust 调用路径并与 [Formal.Revoke](../../../lean/Formal/Revoke.lean) 核对对象域、传播边界及失败条件。映射未确认前，不把 `revoke` 记为已存在的同名入口或已覆盖操作。

### 5.3 推进与停止条件

| 决策 | 通过条件 | 未通过时 |
|---|---|---|
| 扩到有状态操作 | 句柄正例可复现、变异被正确拒绝、过期输入可识别 | 保留原账本和失败原因，修复重放链 |
| 扩到更多原语 | 成功、拒绝和状态保持均有独立观察，已知错误能被捕获 | 标出缺失的投影或定理，保留最小反例 |
| 升级为 CI 门禁 | 固定环境比较引入前后的冷构建、增量耗时、误报与维护成本，另行批准预算与范围 | 保持非阻断，撤回新增门禁，保留既有检查 |

每一行单独评审。试点报告要区分通过、发现反例、环境阻塞与未执行。工具缺失不算语义失败，实验语法失败不阻塞账本工作。任何一项均不直接改变阶段勾选。

## 6. 影响、风险与未决问题

- 不影响阶段 7 九轨、冻结 profile、ABI 与 `docs/authority/` 文本；所有采纳项都是方法层增量。
- 未决：`contracts` 特性稳定时间与工具链升级安排；`*_spec` 定理的命名与覆盖清单粒度；账本的
  维护归属与是否脚本化检查；`deny(clippy::unwrap_used)` 类 lint 是否按 crate 启用。
- 重审触发：固定 nightly 升级或 `contracts` 稳定化；新增源码细化切片；约束或 no-panic 子集首批
  试点报告完成。

## 7. 参考

- 外部：[anthropics/rattle README](https://github.com/anthropics/rattle)、
  [THREAT_MODEL](https://github.com/anthropics/rattle/blob/main/rattle/docs/THREAT_MODEL.md)、
  [Rust `core::contracts`（nightly，issue #128044）](https://doc.rust-lang.org/core/contracts/index.html)。
- 内部：[Lean 映照契约](../../../lean/README.md)、[证据规则](../../architecture/evidence.md)、
  [句柄模型设计](2026-10-24-kernel-handle-model-design.md)、
  [句柄源码细化设计](2026-10-31-rust-handle-refinement-design.md)、
  [7-H 报告](../reports/2026-12-22-stage7-7h-aarch64-mechanisms.md)。
