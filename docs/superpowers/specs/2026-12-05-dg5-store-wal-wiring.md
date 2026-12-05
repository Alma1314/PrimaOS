---
id: design-dg5-store-wal-wiring
kind: specification
authority: scoped-design-contract
status: accepted-scoped
lifecycle: current
updated: 2026-12-05
---

# DG-5-2d-3g：Store WAL 双槽接线与重连续发水位（opt-in）

## 范围与上位关系

本文件冻结把 [确认水位持久化与段切换](2026-12-05-dg5-wal-ack-switch.md) 接入 Store
服务的**服务侧契约**：双 WAL 槽布局、按控制块选择活动槽、接近满时压实切换、
`OPEN_RECOVERY` 回复中的续发水位。它修订
[Store WAL 段访问](2026-12-04-dg5-wal-segment-access.md) 冻结的单段 81920 B 布局，
仅影响恢复路径；普通会话与默认镜像不发送 `ASYNC_OPEN_RECOVERY`/`ASYNC_CONFIRM`，
也不写 WAL。

恢复路径是显式 opt-in。DG-5 不关闭、7-G 不勾选；外部监督者、跨整机重启与断电
持久化不在本文件范围。

## Store 持久段布局（26 页，106496 B）

| 区域 | 偏移 | 大小 | 用途 |
|---|---|---|---|
| 状态字 + PVFS | 0..4096 | 4096 B | 既有 |
| 会话 staging | 4096..23680 | 19584 B | 既有，`18 × 1088` |
| **PWSW 控制块** | 23680..23712 | 32 B | 两个 16 B 银行（提交/上一提交） |
| 对齐空洞（其余） | 23712..24576 | 864 B | 保留，不写 |
| **WAL 槽 0** | 24576..65536 | 40960 B | 主段 |
| **WAL 槽 1** | 65536..106496 | 40960 B | 压实目标 |

- 两个槽各 10 页；单槽容量从 81920 降为 40960（约 4–5 条完整 bulk 批）。
  容量不足由压实/显式 `Full` 处理，不覆盖未确认记录。
- 编译期断言：`SWITCH_OFFSET + 32 ≤ WAL_OFFSET` 且
  `WAL_OFFSET + 2×SLOT_BYTES ≤ 26×4096`。控制块不与 staging、VFS 或任一槽重叠。
- 单线程独占；源槽与目标槽是互不重叠的两个切片，可同时存在。

## 活动槽选择与重启

1. 段映射并挂载 VFS 后读取控制块：
   - `Empty`（全零，从未切换）→ 槽 0；
   - `Valid` → 代次最新有效银行的 `active` 槽；
   - `Torn`（非零但无可读银行）→ **fail-closed**，不猜槽、不硬编码槽 0。
2. 选中槽全零：仅槽 0 且控制块为空时允许格式化；控制块有效（含指向槽 1）却为空
   说明目标丢失，**fail-closed**（返回“无 WAL”），不静默回退旧槽——回退会复活
   已确认身份。
3. 选中槽非零：`RequestLog::open` 重开并发布**单调**实例代次（`max(请求值, 上一
   实例+1)`）；确认水位由 `Ack` 记录重建。
4. 段由管理器持有：同一启动内服务进程重启可继续读控制块与活动槽；管理器重建段
   或整机断电会丢失，属 7-F。

## 压实与切换触发

- **接近满**：执行恢复批前若 `used + RESERVE > capacity`，先压实到非活动槽。
  `RESERVE` 是 `Admit + Effect + Result` 的保守上界（当前 `2×(40+4116)+128`）。
- **满回退**：若 `execute_version_2` 以 `Request(Wal(Full))` 失败（受理或 `Effect`
  追加失败、副作用与请求页都未变），压实切换后以**同一序号重试一次**；这是首次
  执行，不是重放。`ResultNotRecorded` 不重试，按 `Unknown`（`EAGAIN`）出口。
- 压实写目标槽并重扫校验后才发布控制块；失败保持旧槽可见。
- **代次单调**：已有有效控制块时，发布要求新 `generation` 严格大于旧代次；相等或
  回退返回 `BadSequence` 且不改目标段。全零（空）控制块写银行 0 并从新代次开始；
  非零但无可读银行（撕裂且无上一提交）拒绝发布（fail-closed）。读取本身无状态，
  不消费代次。
- 压实保留仍在请求表中的 `Admit`/`Effect`/`Result` 与各结果原写入代次，并写入
  当前确认水位（`Ack`）。已确认旧序号在切换后仍 `Retired`/`NotFound`。
- 压实后若目标仍容不下单个批（表内大项过多），显式 `EAGAIN`，不静默降级。

## `OPEN_RECOVERY` 续发水位

- 会话仍只在 `OPEN_RECOVERY` 时 `recover=true`；普通 `OPEN` 行为不变。
- `OPEN_RECOVERY` 成功时，ACK 负载在**位 16..47** 携带水位低 32 位：
  `reply = ASYNC_ACK | slot<<8 | (watermark_low32 << 16)`。
  - 位 0..7 仍是 errno 状态（成功为 0），位 8..15 仍是会话槽；既有解析
    `raw & 0xff` / `(raw>>8)&0xff` 不受影响。
  - 水位含义是“该 cookie 已受理/已确认的最大序号 + 1”，客户端从这里续发。
- 没有 WAL 时 `OPEN_RECOVERY` 返回 `ENOSYS`，不把缺少续接点装作成功。
- 编码/解码由 `encode_open_watermark`/`decode_open_watermark` 提供；序号超过
  `u32::MAX` 无法在线上表达，属已登记限制（与 `ASYNC_CONFIRM` 一致）。

## 确认

`ASYNC_CONFIRM` 仍只接受活动、非 reset 的 opt-in 恢复会话；服务端先做水位校验，
再由 `RequestLog::acknowledge` **先落 `Ack` 记录、后改内存**。追加失败（`Full`）
不回收任何表项并返回 `EINVAL`；拒绝半回收时同样不改状态。

## 非目标与限制

- 不接监督者、不做跨进程重启预算、不承诺整机断电。
- 不自动触发压实以外的清理；旧槽不物理擦除。
- 不改变默认会话/普通 `OPEN`/无恢复标记镜像的事件；WAL 布局字节变化不作为默认
  可观察行为，但需 QEMU 复核。
- 没有请求稳定 id 的 Gate 投递线仍排除。
