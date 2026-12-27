---
id: report-stage7-1-boot-disk-beta-stack-overflow-20261227
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: historical
updated: 2026-12-27
---

# 7.1 复验：`test-boot-disk` BETA 块服务栈溢出回归诊断与修复

## 结论与范围

`cargo run -q -p xtask --features disk-test -- test-boot-disk` 在基线 `0fa3510`
起确定性失败（`FSR3DIAG|10`、`Q7C|block=1`、`FSR3DIAG|31`、`FSR3DIAG|20`、
`RDIAG|3`、`FSR3DIAG|22`、`FSR3|mount_error=1`），根因是 **`prima-beta` 块服务
处理首个请求时在 4 页（16 KiB）栈上栈溢出**：

- 3c2cd8b 的旧二进制中 `Device::open_inner` 把 `Device::initialize`（含 4 KiB
  `sector_zero` 与 MBR 读）内联在同一帧（0x1438），激活读路径峰值约
  `0x3f58 = 16216 B < 16384 B`（仅余 168 B，已接近上限）。
- 1253b1b 将初始化拆为 `prepare` + `activate_with_guards`，`open_inner` 帧
  0x468 再嵌套 `activate_with_guards` 帧 0x12c8，比旧路径多 0x2f8（760 B）：
  该读路径峰值 `0x4250 = 16976 B > 16384 B`，溢出约 592 B。首个请求（Store
  `RemoteDisk::attach` 的 `SIZE`）触发 `Device::open` 初始化，BETA 任务栈越界
  后无法回复；Store 的 `RemoteDisk::call` 等待超时返回 EIO（`RDIAG|3`），随后
  `remote_disk=None`，挂载失败（`FSR3|mount_error=1`）。
- 修复（仅 `user/drivers/src/block.rs`）：设备仍把块 0 读入映射的 DMA 数据页
  （`DMA + 4*4096`），但激活路径只读取 512 字节 MBR 头到小局部数组（不再保留
  4 KiB `sector_zero`），并把 MBR/容量校验提取为 `root_partition_from_mbr_header`；
  `Device::transfer` 的 `bytes` 改为 `Option<&mut [u8; BLOCK_BYTES]>`（读不要求
  回拷、写缺缓冲返回 `InvalidInput`）。常规 `execute`/`read_with_budget` 路径
  行为不变（仍传入 `Some(bytes)`）。
- 修复后 `activate_with_guards` 帧从 0x12c8 降至 0x528；激活读路径峰值
  `0x34b0 = 13488 B`，距 16 KiB 栈顶余约 2896 B。**未增大任何栈页数、配额、
  预算或守卫**。

**范围与限制**：本片只做宿主构建、反汇编帧核算与宿主测试；**未运行 QEMU**
（`test-boot-disk` 复跑由 lead 串行执行）。修复针对 owned 文件
`user/drivers/src/block.rs`，未改共享文件；组织级独立复核未做，不勾选阶段/子轨。

## 基线与输入

- 失败基线：`0fa3510`、`bd3b0f6`、`870ccbb`（lead 提供）；失败日志：
  `/tmp/s71-test-boot-disk.log`、`/tmp/s71-test-boot-disk-r2.log`
  （sha256 `e0fdeb8b…c77`）与 `/tmp/bd-bisect-0fa3510.log`
  （`19d2e131…ca7`），共同特征为 `FSR3DIAG|31` 后 `FSR3DIAG|20` → `RDIAG|3` →
  `FSR3DIAG|22` → `FSR3|mount_error=1`，无 `FSR3DIAG|41`/`42`（块服务未到达
  失败/配额诊断）。
- 隔离副本：`/tmp/bd-870ccbb` = `git archive 870ccbb`（sha256
  `8dcc162ed31dafdab533247d22fed0f84cba1b3c30cf2901fd2e19652b94fd65`）+
  `user/drivers/src/block.rs`（修复后 sha256
  `1da076cab3b680fa20920787800bee12201d69003aba529ec964eb3f9701b409`）。
- 对照：`/tmp/bd-3c2cd8b` = `git archive 3c2cd8b`（同命令构建，旧帧核算）。
- `prima-beta` 以 `cargo build -p prima-services --features disk-test
  --target x86_64-unknown-none --bin prima-beta --offline` 构建；BETA 栈由
  `servicemgr.rs` `create_service` 选择 `SERVICE_STACK_PAGES = 4`（disk-test
  不启用 `net-probe`/`iommu-probe`/`driver-death-r4` 8 页分支）。

## 帧核算（`llvm-objdump -d --demangle`，x86_64-unknown-none debug/profile）

BETA 完整栈帧（含 push 与 `subq ..., %rsp`）：

| 函数 | 3c2cd8b（旧） | 870ccbb（坏） | 修复后 |
|---|---:|---:|---:|
| `_start`（`<prima_beta::_start>`） | 0x848 | 0x848 | 0x848 |
| `Server::handle` | 0xf8 | 0xf8 | 0xf8 |
| `Server::handle::{closure#2}`（含 4 KiB `bytes`） | 0x1a48 | 0x1a48 | 0x1a48 |
| `Device::open` | 0x368 | 0x368 | 0x368 |
| `Device::open_inner` | 0x1438（含内联 initialize/4 KiB 缓冲） | 0x468 | 0x468 |
| `Device::activate_with_guards` | —（内联于旧 open_inner） | 0x12c8 | 0x528 |
| `Device::transfer` | 0xb8 | 0xb8 | 0xb8 |
| `VirtQueue::poll` | 0x378 | 0x378 | 0x378 |
| 激活首读路径峰值 | **0x3f58 = 16216 B** | **0x4250 = 16976 B** | **0x34b0 = 13488 B** |
| 距 0x4000（4 页）栈顶余量 | 168 B | **-592 B（溢出）** | 2896 B |

旧 `open_inner` 的 0x1438 包含原 4 KiB `sector_zero`；新嵌套 `open/activate`
两帧合计 0x1730，超过旧帧 0x2f8，正好越过 4 页栈顶；把激活帧内 4 KiB
缓冲降为 0x200 字节 MBR 头后总深度小于旧基线，恢复余量。

## 改动摘要（`user/drivers/src/block.rs`）

- 新增 `root_partition_from_mbr_header(header: &[u8], capacity: u64)`：从 512
  字节 MBR 头解析根分区，并用 checked 算术要求分区末端 `<= capacity`。
- `Device::activate_with_guards`：`transfer(rt, READ, 0, None, POLLS)?` 后从
  `DMA + 4 * 4096` 读 512 字节 MBR 头，调用上述 helper；不再保留 4 KiB
  `sector_zero`。
- `Device::transfer`：`bytes: Option<&mut [u8; BLOCK_BYTES]>`；WRITE 仍需
  `Some(bytes)`（否则 `InvalidInput`），READ 仅当 `Some` 时回拷；`execute`/
  `read_with_budget` 经 `submit` 传入 `Some(bytes)`，行为不变。
- 新宿主测试 `block::tests::root_partition_header_requires_512_byte_mbr_and_fits_device_capacity`：
  合法 512 字节 MBR 头命中根分区；截断头、错误分区类型、分区末端超容量均拒绝，
  边界 `base+part == capacity` 接受。

## 命令与结果（均在 `/tmp/bd-870ccbb` 隔离副本）

| 命令 | 结果 | 证据范围 |
|---|---|---|
| `cargo build -p prima-services --features disk-test --target x86_64-unknown-none --bins --offline` | 退出 0（修复后 `prima-beta` 等全部构建） | 现场编译 |
| `cargo test -p prima-drivers --features driver-death --lib --offline` | 退出 0；8 passed / 0 failed（新增 1 项） | host |
| `cargo test -p prima-drivers --lib --offline` | 退出 0；7 passed / 0 failed | host |
| `cargo test -p prima-user --features driver-death --lib --offline` | 退出 0；97 passed / 0 failed | host |
| `cargo test -p prima-runtime --lib device::block --offline` | 退出 0；2 passed / 0 failed | host |
| `cargo clippy -p prima-drivers --features driver-death --all-targets --offline -- -D warnings` | 退出 0 | 静态 |
| `rustfmt --edition 2024 --check user/drivers/src/block.rs` | 退出 0 | 格式 |
| `cargo run -q -p xtask --features disk-test -- test-boot-disk` | **未运行（QEMU 由 lead 串行）** | QEMU |

## 失败保留与修正

- 首版修复的测试导入写成 `super::super::root_partition_from_mbr_header` 导致
  E0432；改为 `super::` 后通过。
- 初版修复未把 512 字节解析拆为 helper 时 `rustfmt --check` 未通过；格式化后
  通过，未改语义。
- 本片未新增运行时断言/栈守卫；依赖编译产物帧核算与上述宿主测试。未运行
  QEMU 前不宣称 `test-boot-disk` 已恢复。

## QEMU 复跑命令（lead 串行）

```
cargo run -q -p xtask --features disk-test -- test-boot-disk
```

- 期望两轮退出 0：每轮系统盘两次启动；
  - 首启动 `FSR3|` 仅 `FSR3|write=1;bytes=8193;sync=1`，且 `Q7C|` 恰为
    `Q7C|block=1`、`Q7C|space=1`、`Q7C|net=1`（`validate_storage_quota`）；
  - 次启动 `FSR3|` 仅 `FSR3|reopen=1;bytes=8193;rename=1;mode=1`，`Q7C|`
    仅 `Q7C|block=1`；
  - 不应再出现 `FSR3DIAG|10`、`RDIAG|3`、`FSR3DIAG|22`、`FSR3|mount_error=1`
    失败序列。
- 若失败，保留该轮日志并复核 BETA 帧核算是否又被新增嵌套帧抬升；不得靠
  增大 `SERVICE_STACK_PAGES` 或放宽断言替代修复。

## 后续关系

补充 7-F 设备/持久化证据与阶段 7.1 候选复验的失败记录；后续由 lead 在干净
候选上登记 `test-boot-disk` 两轮结果。重审触发：`Device::activate`/BETA 栈页
预算/块服务传输路径变化，或 `test-boot-disk` 仍复现。
