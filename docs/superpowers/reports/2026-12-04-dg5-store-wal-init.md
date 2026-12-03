---
id: report-dg5-store-wal-init
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-5-2d-2b：Store 段扩容与 WAL 初始化

## 结论与范围

把 Store 持久段从 6 页扩到 26 页，并在 VFS 挂载成功后初始化 WAL 段：

- 会话 staging 实际占用 4096..23680（18 × 1088 B），此前设计稿把 WAL 放在 4096
  是错的；WAL 改到 24576..106496（20 页、81920 B）。
- 全零 WAL 区域用当前服务名/实例代次格式化；已有段按当前实例代次重开并发布新
  `Instance`。损坏段不覆盖。
- 服务内用一个审计过的 unsafe 函数取得 WAL 映射切片；编译期断言保证 staging、
  WAL 与段大小不重叠。

本片**不记录任何请求**：bulk v2 路径仍走原 `bulk_exec`；无确认回收/压实，长运行
容量未解决。管理器仍不重启 Store，WAL 只在单次启动内存活。DG-5 不关闭。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-user/src/servicemgr.rs` | Store 段 `memseg_create(26)` |
| `prima-user/src/service.rs` | 26 页映射；`SERVICE_STAGING_BASE`/`SERVICE_WAL_OFFSET`/`SERVICE_WAL_BYTES`；`wal_region`（unsafe，附不变量）；`store_wal_init`；编译期重叠断言 |

### 段访问不变量

1. Store 26 页段已成功映射到 `SERVICE_DATA_VA`；
2. 切片起点 `SERVICE_DATA_VA + 24576`、长度 81920，完全落在映射内；
3. 服务单线程独占；不与 VFS（8..4096）或 staging（4096..23680）重叠；
4. 生命周期不超过段映射；段内容按不可信字节经校验解析。

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo check -p prima-user --bins` | PASS | 构建 |
| `cargo test --workspace` | PASS：1330 passed / 0 failed / 1 ignored | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`（56 文件）、S6-X3 | host + 构建 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test` | PASS：`full BIOS suite: 36 programs, 72 runs`、stage1 boot slice；exit=0 | QEMU BIOS |

QEMU 全量套件在 Store 段扩容与 WAL 初始化后逐字节事件无回归；本证据只覆盖启动
与既有路径，**不证明 WAL 内容/恢复行为**（尚未记录请求）。

## 限制

1. **未记录请求**：WAL 只有初始化与实例记录；批量路径未接入。
2. **无回收/压实**：80 KiB 仅约 9 条完整批记录；确认水位与压实未实现。
3. **无重启**：管理器不重启 Store，WAL 不跨服务重启，更不跨 QEMU 重启。
4. **初始化失败被忽略**：损坏段不会覆盖，但服务继续以无 WAL 状态运行；接线时
   必须把可恢复操作变成确定错误。
5. **服务内 unsafe**：仅此一处，host 测试不覆盖；由代码审计与 QEMU 启动分别举证。
6. **段扩容**：26 页来自管理器域配额；未做容量压力负例。

## 阶段/profile 影响

DG-5 首次在真实服务里初始化 WAL 段，但尚未产生恢复行为；DG-5 不关闭、不勾选 7-G。

## 后继关系

- DG-5-2d-2c：bulk v2 路径接入 `execute_version_2`（含水位与 OPEN 回复）。
- 确认回收/压实与大段容量决策。
- DG-5-4b：管理器/监督者重启后重新移交同一段。
