---
id: report-dg5-reconcile
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-5-3a：副作用对账首规则（host 片）

## 结论与范围

为“`Effect` 已记录、`Result` 缺失”的请求冻结并实现第一组对账规则：

- 仅处理**单操作批**，且操作是带 `CREATE|EXCLUSIVE`、无 `TRUNCATE` 的 `OPEN`，
  起始目录为服务根。
- 目标对象存在 → `Applied`；`NoEnt` → `NotApplied`；其他错误 → `Unknown`。
- 多操作、按 fd 寻址、非独占创建、截断及读写/close/lseek/stat 一律 `Unknown`。

本片**只提供判定谓词**，不改变协议回复：缺失的完成页无法可靠重建（例如 OPEN 分配
的 fd），`Effect` 无 `Result` 的请求仍按 `Unknown` 回复。DG-5 不关闭、不勾选 7-G。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/recovery/reconcile.rs`（新） | `Reconcile`（`Applied`/`NotApplied`/`Unknown`）、`reconcile_version_2` |
| `prima-runtime/src/recovery.rs` | 导出对账入口 |

### 关键语义

- **可证明才判定**：只有路径可由日志独立解析的独占创建具备存储侧证据。
- **不伪造成功**：对账不是协议结果；`Applied` 也不补写 Result。
- **单一写入者假设**：`NotApplied` 要求服务是路径的唯一写入者；并发外部修改不在
  保证内。
- **fd 身份缺口**：WRITE/READ 等操作的 Effect 未记录 `FileObjectId` 或路径，重启后
  无法定位目标；需扩展 Effect 格式并另行冻结。

## 新增 host 测试

| 测试 | 覆盖 |
|---|---|
| `exclusive_create_is_applied_when_present_and_not_applied_when_absent` | 目标缺失 `NotApplied`、创建后 `Applied` |
| `non_exclusive_truncating_and_multi_op_batches_stay_unknown` | 非独占、截断与多操作批均为 `Unknown` |
| `relative_paths_with_a_handle_and_invalid_sequences_are_not_reconciled` | 非根起始 fd → `Unknown`；序号不符 → `Invalid` |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test -p prima-runtime recovery` | PASS：30 passed / 0 failed | host |
| `cargo test --workspace` | PASS：1325 passed / 0 failed / 1 ignored | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`（56 文件）、S6-X3 | host + 构建 |

**未运行 QEMU**：谓词未被服务调用。

## 限制

1. **未接线**：服务仍在 `EffectPending` 时直接返回 `Unknown`；本谓词未被调用。
2. **覆盖窄**：只有单操作独占创建可判定；读写、截断、多操作均 `Unknown`。
3. **单一写入者**：`NotApplied` 不抵抗并发外部修改。
4. **格式缺口**：按 fd 操作缺少对象身份，无法对账；扩展 Effect 需版本决策。
5. **不重建完成页**：`Applied` 不产生可直接返回的协议结果。

## 阶段/profile 影响

DG-5 对账从契约推进到可执行首规则，但服务回复语义未变；DG-5 不关闭、不勾选 7-G。

## 后继关系

- DG-5-3b：故障窗口注入与对账矩阵；需先决定 Effect 文件身份扩展。
- DG-5-2d-2：段分配与移交。
- 服务接线后把 `Unknown` 出口与审计事件对齐。
