---
id: report-dg5-recovery-probe
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-5-2d-2e：恢复会话去重的首份机器证据

## 结论与范围

在 V5 async 验收镜像中增加 `recovery` 用例：客户端用 `ASYNC_OPEN_RECOVERY`
打开会话，经请求表执行一个 `OPEN(CREATE|EXCLUSIVE)` 批；关闭会话后**重新打开**
（新 generation、同一 Task cookie），以同一序号重发同一请求页。服务返回记录
的完成页（status 0、同一 wire fd），不产生第二次创建。

同一次启动内的会话重连已取得机器证据：

- 首次执行：`/tmp/recdedup` 创建成功，完成页 status=0、count=wire fd。
- 重连重发 seq=1：命中 WAL `Complete`，页面由记录复制；若真正重执行，排他创建
  会得到 `EEXIST`，因此 status=0 是“未二次执行”的判别式。
- `PASS P3ASYNC cases=11 runs=2`，两轮 case 流一致。

**不覆盖**：服务进程重启、回复丢失、确认水位回收、段压实、默认客户端。DG-5 不
关闭、不勾选 7-G。

## 实现

| 路径 | 内容 |
|---|---|
| `libos/linux/c/prima_abi.h` | `PRIMA_ASYNC_OPEN_RECOVERY` |
| `libos/linux/c/prima_bulk.h` | `prima_async_open_tag` 与普通/恢复两个打开入口 |
| `libos/linux/c/prima_async_probe.h` | `prima_async_probe_recovery`：创建、关闭、重开、重发、核对完成页 |
| `libos/linux/c/stage5_async.c` | `recovery` 用例 |
| `xtask/src/main.rs` | 期望用例与 `cases=11` |
| `prima-runtime/src/bulk.rs` | 手工编码 OPEN 描述符与编码器一致的 host 测试 |

## 失败历史与适配

1. 首版探针把 bulk OPEN 的 op 写成 legacy `PRIMA_FILE_OP_OPEN=0`，服务校验返回
   `Invalid::Descriptor`（页面 status 72 的诊断映射）。bulk 描述符的 OPEN 是
   `Request::OPEN=3`；改正后进入执行。
2. 首版路径用 `/recdedup`；PVFS 根目录模式为 `0o555`，创建返回 `EACCES`（13）。
   改用可写的 `/tmp/recdedup`（`/tmp` 为 `0o777`）。
3. 诊断期间在服务页写入签名并在客户端打印；定位后已全部移除，仅保留正式状态映射。

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo xtask test-async` | PASS：`P3ASYNC cases=11 runs=2` | QEMU BIOS（V5） |
| `cargo test --workspace` | PASS：1342 passed / 0 failed / 1 ignored | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`（56 文件）、S6-X3 | host + 构建 |

## 限制

1. **同实例重连**：关闭/重开会话，但 Store 进程未重启；未覆盖 WAL 重开后的请求表
   重建与旧 epoch 结果。
2. **无回复丢失/崩溃注入**：duplicate 由客户端主动重发；未在服务执行后、回复前注入
   故障。
3. **无确认/回收**：探针不发 `ASYNC_CONFIRM`；请求表不回收。
4. **容量有限**：WAL 80 KiB 约 9 条完整批；本用例仅 1 条。
5. **无水位回复**：重连后序号仍从 1 开始；本例故意复用同一序号以测去重，真实客户端
   需要服务返回已受理水位。
6. **仅 V5 验收镜像**：默认镜像不打开恢复会话。
7. **OPEN 的 fd 记录**：完成页中的 fd 在同一进程内仍有效；跨进程重启时由
   `StaleHandle` 处理，本用例未覆盖。

## 阶段/profile 影响

DG-5 的批量恢复路径首次在机器上执行并证明去重；默认镜像与既有事件不变。
DG-5 不关闭、不勾选 7-G。

## 后继关系

- 服务重启后的请求表重建与旧实例 `StaleHandle`。
- 回复丢失/崩溃窗口注入（DG-5-2d-4）。
- 客户端水位续发与确认发送。
