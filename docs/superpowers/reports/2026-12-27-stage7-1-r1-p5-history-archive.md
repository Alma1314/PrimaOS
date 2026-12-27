---
id: report-stage7-1-r1-p5-history-archive
kind: report
authority: scoped-implementation-and-validation
status: host-tests-pass-qemu-not-run
lifecycle: current
updated: 2026-12-27
---

# 7.1-R R1 P5 实施：能力派生历史与可信密封归档（宿主证据）

## 结论与范围

按用户裁决实现「活动派生关系与历史分离 + 可信归档」，契约见
[P5 历史归档契约](../specs/2026-12-27-stage7-1-r1-p5-history-archive.md)。本片在隔离
副本（基线 `8979254`）中完成 `arch/x86_64/kernel/src/bootstrap.rs` 的 P5 改动并新增
6 项宿主反例；**仅宿主单测证据**，QEMU/W7/默认套件、完整 workspace、lint、docs.py、
Lean 与独立复核均未运行，由 lead 收口后串行执行；不勾选阶段，不改 ABI/syscall/协议
常量/默认镜像冻结事件。

实现要点：

- 活动派生关系（存活 `InitialCapability`/`CapabilityRecord` + parent 链）与累计历史
  分离；`compact_retired_history()` 仅密封满足"完整 Handle 槽非 Live 且不在任何存活
  能力祖先链"的记录，保持顺序压缩活动历史，并写入内核自有静态归档
  `SEALED_HISTORY_ARENA`（`MAX_SEALED_HISTORY = 2*1280 = 2560` 条，每实例独立区段：
  内核 1 段、host 512 段）。
- 归档完整性：逐条 FNV-1a-64 滚动链摘要（含全部字段与完整 Handle/target kind/id/
  设备种类），`verify_sealed_history()` 区分 `Tampered`/`Truncated`，`ArchiveFull`
  由容量判定；仅完整性自检，不是密码学安全。
- `capability_history_record`：活动 → 密封（校验失败拒绝服务）→ GateDelivered；新增
  `sealed_history_len`、`archived_audit_summary`（由密封/活动链与审计重建
  `AuditSummary`）；`capability_history_len` = 活动 + 已密封 + GateDelivered 累计。
- `audit_trace_into` 对存活能力的语义逐字节不变；审计日志/预留/预检（16384、内核
  1024、单域 14336、`reserve`/`release_reservation`）未改；压缩不追加/删除审计事件。
- 触发：显式 `compact_retired_history()`，以及任务/域退出 `destroy_task_body` 末在
  活动历史达到 `HISTORY_COMPACT_WATERMARK = 960` 时机会式内部压缩（不调用 Store/VFS）。
- 归档不可用/已满/损坏：压缩返回错误且不修改活动历史/槽代次/审计；活动历史满时
  仍按原 1280 预检以 `CapacityExceeded` 拒绝且状态逐字段不变。

## 基线与输入

- 隔离副本：`git archive 8979254` → `/tmp/r1-p35-iso`；改动仅
  `arch/x86_64/kernel/src/bootstrap.rs`、新 spec 与本报告（提交/补丁由 lead 在共享树
  收口后合入）。
- BootstrapState 尺寸：`13,200 B`（≤13 KiB = 13,312 B 守卫，仍通过）；`FrameRegistry=
  28,328 B`、`SegmentFrames=1,208 B` 不变。
- 归档内存：`Arena<Option<SealedHistoryRecord>, 2560, 512>` 仅在 host 测试放大区段
  （内核 1 段）；精确字节数未单独打印，记为未测项。

## 新增宿主反例（bootstrap::quota_mapping_tests 中的 P5 组）

| 测试 | 覆盖 |
|---|---|
| `p5_seals_only_retired_chains_and_reconstructs_released_parent_chain` | 只丢弃父项 a / a,b 而子 c 存活 → 不密封且活链 audit_trace 仍 4 节点；全退休 → 密封 3 条、活动清空、累计长度不变、审计长度不变；由归档重建 a→b→c 父指针链与 `archived_audit_summary`(chain_len=4, derived=3)；退休句柄 `audit_trace` 仍 `InvalidCap`；名额释放后可再派生 |
| `p5_slot_reuse_and_old_handles_do_not_resurrect_or_alias_sealed_records` | 槽位复用两代句柄密封后各命中自身完整 Handle；错误 generation 不命中；旧句柄不串位 |
| `p5_repeated_store_rebuild_cycles_exceed_active_history_capacity` | 4 轮 × 400 派生+丢弃（累计 1600 > 1280）每轮压缩释放活动名额，不出现 `CapacityExceeded`；verify Ok(1600)，各轮样本可从归档查询 |
| `p5_archive_full_fallback_preserves_active_history_and_rejection_order` | 填满归档 2560 后额外退休记录压缩返回 `ArchiveFull` 且不删除活动记录；填满活动历史 1280 后原 `DeriveError::CapacityExceeded` 拒绝且 `state == before` |
| `p5_archive_tamper_and_truncation_are_detected_and_refused` | 篡改记录字段/仅篡改链摘要 → `Tampered`、归档查询 `None`、压缩拒绝且活动历史不变；清空槽 → `Truncated`；恢复后校验/查询恢复 |
| `p5_archive_keeps_audit_reservation_and_rejection_semantics` | 压缩不改审计预留计数，不删除事件；`reserve`/`release_reservation` 原语义仍成立 |

## 命令与结果

| 命令 | 本次实跑或引用 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `CARGO_TARGET_DIR=/tmp/r1-p35-target cargo test --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --lib --offline p5_` | 本次实跑（隔离副本） | 退出 0：6 passed / 0 failed | host 单测 |
| `CARGO_TARGET_DIR=/tmp/r1-p35-target cargo test --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --lib --offline` | 本次实跑（隔离副本） | 退出 0：648 passed / 0 failed / 1 ignored（原 642 + 6 P5） | host 单测（x86_64 内核 crate） |
| `... bootstrap_state_stays_within_the_stack_budget registry_stays_within_the_value_size_budget -- --nocapture`（按 budget 过滤） | 本次实跑 | BootstrapState=13,200 B、FrameRegistry=28,328 B、SegmentFrames=1,208 B | 尺寸守卫 |
| QEMU / W7 / 默认套件 / `cargo xtask lint` / 完整 workspace / `docs.py` / Lean | 未运行 | 由 lead 收口后在共享树合入并串行执行 | 限制 |

**QEMU 运行建议（lead 串行）**：合入后运行 `PRIMA_LINUX_ELF=/usr/bin/busybox
cargo run -q -p xtask --features linux-probe -- test-process W7` 两轮与
`PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test`；
核对关键拒绝前后 `audit` 摘要/计数不变、冻结事件逐字节一致、W7 先 6×149 压力段成功
再大映像部分分配失败 ENOSPC 回滚。

## 失败、限制与未覆盖

- 失败记录：首次全量宿主运行 26 项并行测试失败，根因 `SEALED_HISTORY_ARENA` 测试
  `REGIONS=256` 不足（`arena exhausted` panic），提高到 512 后 648 全通过；实现语义未变。
  首次编译因 `AuditSummary` 无 `origin_none` 字段报 E0560，删除该字段后通过（未改
  `AuditSummary` 定义）。
- 限制：FNV-1a 仅完整性自检，不抗主动碰撞/重放；归档在静态内存，掉电丢失，不持久化
  不导出；归档容量 2560 条有限，超过后 `ArchiveFull` 回退为原 1280 活动预检拒绝；
  运行期自动压缩仅在任务销毁且活动历史 ≥960 时机会式触发，非后台线程；归档查询
  `verify_sealed_history()` 每次 O(已密封条数) 校验，成本随归档增长；并发仅由全局
  状态锁串行化，无跨核并行归档；`archived_audit_summary` 为内核/测试接口，不暴露新
  syscall；归档介质权限隔离、持久化恢复与 Lean 细化未覆盖；组织级独立复核未完成。
- 本片未提交/合入共享树；补丁交由 lead 在共享树收口后合入并运行 QEMU/lint/完整
  workspace/docs。R1/P5 保持开放。

## 后继关系

- 契约：[P5 历史归档契约](../specs/2026-12-27-stage7-1-r1-p5-history-archive.md)。
- 前序：[P0 容量审计](2026-12-27-stage7-1-r1-p0-capacity-inventory.md)、
  [P4/P3 后继报告](2026-12-27-stage7-1-r1-p4-domain-billing-and-p3-mask-patch.md)。
- 待办：lead 合入并在干净候选复跑 W7/默认套件；P6 联合场景由 joint 的 `R1P6` 探针
  在单一镜像中核对 `sealed_history_len`/压缩/归档满回退与余额。

## 2026-12-27 semantics 审阅修订（保留初次补丁与失败记录）

按 semantics 审阅（主体通过，23 定理 Lean 草案隔离通过）修订 P5 并重生成隔离补丁
（初次补丁与命令记录仍保留在上文）：

1. **查询结果显式化**：新增
   `history_record_checked(handle) -> Result<Option<CapabilityHistoryRecord>, HistoryArchiveError>`
   （`Ok(Some)` 命中、`Ok(None)` 不存在、`Err(Tampered/Truncated)` 归档损坏，不再与
   不存在折叠）；`archived_audit_summary` 改为
   `Result<Option<AuditSummary>, HistoryArchiveError>`；旧 Option 包装
   `capability_history_record` 标注为兼容便捷接口。测试断言篡改/截断返回 `Err`、
   未知句柄返回 `Ok(None)`。
2. **跨轮顺序限定**：契约明确每轮保持活跃相对顺序；跨轮归档顺序为封存轮次而非全局
   `created_at`/追加顺序，父子链按 `parent` 指针重建、`created_at` 保留。
3. **契约补充**：任务销毁处机会式压缩失败静默忽略；成功压缩不追加审计事件；
   `capability_history_len`/`sealed_history_len` 不校验完整性；长期耗尽上界受
   “活链祖先不可密封”影响；可信归档为本地完整性自检、无外部锚点，可被一致改写
   记录+摘要。
4. **统计规则对拍**：新增
   `p5_live_and_archived_audit_summary_match_and_live_chain_is_protected` 对同一活动链
   比较 `audit_trace` 与 `archived_audit_summary` 的 chain_len 与
   minted/derived/moves/created/destroyed/target_live 一致；父链解析改为单次校验后
   的不重复校验内部查找（压缩入口 verify 一次；`archived_audit_summary` 入口 verify
   一次后使用 `parent_handle_of_unchecked`）。
5. **新增宿主反例**：`p5_history_full_and_audit_domain_full_rejection_order_is_stable`
   （活动历史满 + 审计域满：先 `AuditFull`、解除审计后 `CapacityExceeded`，两者
   `state==before`，满历史压缩返回 `sealed:0` 不变动）；`p5_archive_full_fallback...`
   扩展归档满 + 16 层不可密封活链交织（压缩维持 `ArchiveFull`、活链仍可审计、上界
   说明）；`p5_archive_keeps_audit_reservation...` 扩展 reserve 存在时压缩不改预留
   且 `release_reservation` 成功；`handle_used_by_live_chain` 补充 `MAX_TRACE_CHAIN`
   可达性前提注释并在上界处保守返回受保护（合法链深度 ≤1281，`audit_trace_into`
   对超长链拒绝；循环/损坏状态不误密封）。
6. **性能/成本**：压缩入口只校验归档一次（O(S)，S≤2560），其后不重复校验；每次压缩
   O(S + H·(L·C + H))（H≤1280、L≤192、C≤MAX_TRACE_CHAIN）；显式归档查询 O(S)；
   活动历史命中不校验归档。实测 8 项 P5 单测合计 0.39 s（隔离 debug 宿主）。

修订后实跑（隔离 `/tmp/r1-p35-target`，基线 `8979254` + 修订补丁）：

| 命令 | 结果 |
|---|---|
| `cargo test --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --lib --offline p5_` | 退出 0：8 passed / 0 failed |
| `cargo test --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --lib --offline` | 退出 0：656 passed / 0 failed / 1 ignored（原 642 + P3/arena/P5 新增 14；仅 `r1-p6-probe` 未声明 feature 的 unexpected_cfgs 警告） |

未运行项不变：QEMU/W7/默认套件/lint/完整 workspace/docs.py/Lean；组织级独立复核未完
成。修订后补丁仍位于 `/tmp/r1-p35-patches/code.patch`。
