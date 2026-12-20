---
id: docs/superpowers/plans/2026-08-17-physmem-discovery.md
kind: plan
authority: historical
status: execution-record
lifecycle: historical
updated: 2026-12-20
---

# 物理内存发现（S1-D3，切片 A）历史计划

[原设计](../specs/2026-08-17-physmem-discovery-design.md) · [原模板与恢复方法](../reports/2026-12-20-documentation-consolidation.md) · [当前开发手册](../../architecture/development.md)

本页保留当时的切片顺序、验证目标与自审。旧内联代码和逐步提交脚本已移除。现行内核禁止 unsafe，特权操作归 prima-ostd。

## 执行顺序与验收边界

1. 保持 `prima-kernel` 二进制及 Cargo artifact 名不变，拆出可在 host 测试的安全 lib。历史工具链为 nightly-2026-07-30、Rust 2024、bootloader_api 0.11.17。
2. `build_inventory` 只统计 Usable 区中完整的 4 KiB 页，镜像覆盖范围向外取整。早期目标中的“保留”指核对镜像占用。镜像已在非 Usable 区，不能重复扣减。原十项 host 目标覆盖单区、边界截断、忽略非 Usable、镜像不扣减、镜像取整、空镜像、镜像与 Usable 相交、区域重叠、多区求和及镜像位于 Bootloader 区。
3. 协议 v2 在 boot_start、serial_ready 后插入 memory_ready，再到 boot_complete。拒绝缺字段、错序、计数矛盾、错误事件和非法行尾。只断言 free 与 usable 相等且为正、image 为正、kstart/kend 页对齐且递增，不硬编码机器帧数。
4. 原计划在格式、Clippy、host 与 BIOS 两轮（退出码 33）通过后登记 SPEC-017。旧模板中的勾选和计数占位不构成实测。范围不含帧分配器、页表、物理内存读写、COW 端到端轨迹或细化证明。

## Self-Review 记录（计划作者）

- **Spec 覆盖**：§2 目标（lib+bin 拆分→Task 1；帧清单→Task 2；协议→Task 3；双证据→Task 2/3/4）；§3 非目标（无分配器/页表/物理读写/unsafe——计划未引入）；§4 架构（Task 1/2）；§5 协议（Task 3）；§6 错误处理（Task 3 `main.rs` 分支）；§7 测试（Task 2 单测 + Task 3 xtask + Task 4 验收）；§8 证据边界（Task 4 SPEC-017 措辞）；§9 提交划分（Task 1-4 一一对应）。
- **占位符**：Task 4 的 `<K>/<X>/<W>` 是"实测值回填"标记（验收数无法先验得知），非逻辑占位；其余步骤无 TBD。
- **类型一致性**：`FrameInventory`/`MemError`/`build_inventory` 在 Task 2 定义、Task 3 内核与 Task 4 文档引用一致；`FRAME_SIZE` 在 Task 1 定义、Task 2 沿用。
