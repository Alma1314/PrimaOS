---
id: report-redoxfs-default-replacement
kind: report
authority: scoped-implementation-and-validation
status: partial-validation
lifecycle: current
updated: 2026-12-06
---

# 默认 Store / Linux 切换 RedoxFS 与 PVFS 删除

## 结论与证据边界

承接[稳定发布包与共享路径接线](2026-12-05-redoxfs-stable-backend.md)，落实作者的
[全面替换要求](../plans/2026-12-05-redoxfs-full-replacement.md)。默认 Store、Linux 本地
会话及原生/proxy/bulk/WAL 共同执行器均采用 RedoxFS；删除 PVFS 字节布局、格式化、
压实、搬移、Storage 迁移桥及专属适配层，不提供旧格式运行开关。

V4 专用 bulk 探针从 512 B 扩到 4096 B，跨越旧内容区及 inline 边界；其机器判决与
超时不能仅凭 FILEEXT 自报升级为 PASS。

当前卷仍是进程内的原始 RedoxFS 内存盘，不是 virtio 数据盘。物理设备写入、flush、
跨整机重启、断电一致性、受管 Store 进程重启与 FS-R3 恢复矩阵仍未完成；不关闭
DRV-3/4、DG-4 总门或阶段 7-F。全量机器回归的结果见本报告检查表，不合并不同轮次宣称通过。

## 版本、启动输入与内存布局

继续固定 crates.io **RedoxFS 0.9.1**、磁盘版本 8、4096 B 块及 Prima v1 名称/虚拟设备
配置。正式发布包哈希和 MIT 通知见[前片来源](2026-12-05-redoxfs-stable-backend.md#基线版本与来源)
及 `vendor/redoxfs/prima-provenance.toml`。本片没有换回旧 Git 实验快照。2026-12-06 再核对
[docs.rs latest 的发布列表](https://docs.rs/crate/redoxfs/latest)，最新稳定发布仍为 0.9.1（2026-07-01）。

`prima-initgen::rootfs` 在宿主显式创建卷并植入原 rootfs；Linux 变体另含原来的三个
fixture 文件和目录。构建脚本将原始卷压为 LZ4 block，嵌入服务 ELF；LZ4 只是启动输入
表示，不是新磁盘格式。guest 解压到精确容量的临时私有映射，将各块无损压入固定槽位的 CompactDisk，释放
三个暂存段后按头环/配置校验并挂载；
已有卷重开不会自动格式化，失败实例不能再次加载种子掩盖错误。

| 区域 | 预算与归属 |
|---|---|
| RedoxFS 卷 | 384 块，1,572,864 B 逻辑容量；暂存使用三个 128 页段、地址 `0x00000d0000200000`，挂载前释放；常驻块使用堆内 CompactDisk |
| 分配器 | 128 页，524,288 B；独立映射到 `0x00000d0000000000`；dlmalloc 回收空闲块 |
| Store 栈 | 40 页，163,840 B；按服务角色配置，仍小于公开单段 149 页上限 |
| 控制段 | 保留 26 页状态、staging、切换控制块与 WAL；卷不再位于偏移 8 的单页范围 |

普通段 149 页、域物理/映射 1536 页、全局帧与句柄配额均未放宽。卷/堆映射逐段失败回滚；
`TASK_INFO(5)` 返回既有自能力，Region 清理不得 drop 该借用能力。堆映射有意保留至进程退出，
堆内块可反复回收。宿主测试覆盖对齐、realloc 数据、耗尽返回空指针与释放后大块复用。
上游集合的 infallible allocation 遇到 OOM 仍会终止/停住该服务，不承诺将所有堆耗尽转成 NoSpace。

宿主构建启用 std，裸机依赖始终关闭 std；目标条件隔离了 Cargo artifact 依赖可能统一的
host feature。原生入口只在裸机目标定义 panic handler，host 的 all-targets 检查使用 std，
避免同一检查图中的 panic_impl 重定义。裸机 AES 使用上游提供的 `aes_force_soft`，避免禁 SIMD 目标的 LLVM 降低错误。
日志/命名服务按编译期角色实例化共同入口，不携带 Store 文件系统调用链；轻量优化仅作用于
用户态服务、运行时和文件系统依赖（`opt-level="s"`），不改变内核编译档位、配额或零 unsafe 边界。
CompactDisk 省略全零块，其他块逐块使用已有 LZ4 编解码；原始磁盘字节不变，不是新格式。
固定槽位与压缩负载的 resident_bytes 统计不包含 RedoxFS 对象和分配器开销；两个种子均
有小于 64 KiB 的宿主断言。任意不可压缩大文件仍可能耗尽 512 KiB 堆，不能把逻辑容量当作保证可写容量。

## 保留的语义与明确变更

- 名称 16 B、路径 64 B、六个分量、32 个存活节点（含打开孤儿）、255 个节点打开引用的预算保留。
  原生 owner、能力空间、fork、根视图、symlink、权限、null 与去重策略共用原实现。
- `NodeId` 是后端维护的路径号，RedoxFS 使用 inode-1；`FileObjectId` 保留真实 inode。
  删除 PVFS 专属 `FileObjectId::node()` 投影和节点数据偏移。中性目录字节流仍检查 u16 溢出，
  不截断宽编号，也不把数字当授权。
- 文件大小使用 u64；原 2920 B 共享内容区限制移除。本片逻辑偏移/长度预算取卷容量，
  超限在事务前拒绝且不污染实例；真实事务的 I/O/分配失败仍禁止原地重试。
- 旧 positioned-I/O 的 4095 饱和哨兵继续代表 EOF/NoSpace，不指向新卷里的实际偏移。
- 旧单字 open/stat 元数据字段只有 12 位长度及 8 位节点号；超出字段范围返回 EOVERFLOW，
  open 失败时尝试关闭新分配的 OFD，关闭错误优先返回并遵循失败实例隔离，
  避免长度/节点号静默截断。中性 bulk 的 STAT64 保留 u64。
- Store 常驻一个堆根段及第二个可写 ELF 段，活动 cap 从 134 到 136；暂存卷段已经释放。
  默认镜像实测 peak=150、segment_slots=42、audit_used=1155；
  收尾精确字段及修改计数必须拒绝的反例同步更新，未放宽原任务容量门。

## 发现、失败与整改

1. 初次裸机链接发现所有引用 alloc 的原生二进制都需要分配器定义，改为一个共享裸机全局
   定义，仅动态分配进程初始化私有堆；host 测试继续使用宿主 allocator。
2. 初次未优化依赖使 log/ns/store 各约 292 页；QEMU 追踪发现 log/ns 的大共同帧越过栈底。
   按编译期角色裁剪后 log/ns 各六页，Store 约 189 页（该观察基线）；公开段额度不变。
3. Store 挂载在 `FileSystem::open` 的栈探测指令缺页，实际栈指针低于旧 64 KiB 映射底。
   Store 先改为 256 KiB 栈继续定位；按体积优化后先用 128 KiB；V4 record/压缩调用链仍越过栈底，改为 160 KiB，后续机器判决单独记录。未延长 QEMU 超时掩盖故障。
4. V3 首轮得到 `sparse=0`，其余字段为 1。上游截断后再稀疏写会暴露旧 inline/record
   尾部；inline 空文件扩到大尺寸也可能只改长度，缩小循环遗漏最后一个部分 record。
   本地修补在稀疏写前扩展并补零、正确处理 inline 转换和末块释放。新增测试覆盖 6 B、
   8192 B、131073 B 原内容，截断/再写/再增长及 70003 B 空扩展重开；修复后 V3 双轮通过。
   改动登记在 vendored provenance，不能继续称“仅 no_std 导入修补”。
5. Linux Local 初次没有给 OFD 表绑定真实后端 epoch，回归返回 Stale；在打开请求前绑定，
   19 项 Linux host 测试恢复通过。没有把 epoch 守卫改松。
6. 原代理定向测试在本次路径重构后两次停于 `S7HALF|first=native`。从干净的
   `819fe35b43178992322598eda403d2135cead59a` 导出独立工作树，使用同一个冻结 BusyBox
   与原 30 s 判决也复现相同停点；因此有基线失败证据，但不能宣称代理机器验收通过。
   该比较发生在默认 RedoxFS 切换前；最终树定向结果需另列。
7. 原始卷常驻三个大段的中间版本全量 72 轮得到 48 PASS / 24 失败；失败含 30 s
   超时和 W7 真实 `large=0`，不能全归因于主机速度。W7 原六个 149 页压力段的第六个
   提前得到全局 ENOSPC。改用 CompactDisk、按体积优化用户态和缩减 Store 栈后，
   原压力段数、配额及 exec ENOSPC/回滚断言均保留，两轮语义输出恢复
   `large=1;geometry=1`。随后按新的常驻段数更新精确资源见证，完整判决另列。

8. 体积优化改变栈布局，收尾 task_create 容量见证两轮返回 EFAULT（非 ENOSPC）。
   原因是 runtime 的 88 B 请求块可能跨页，而内核 ABI 明确只接收页内请求。
   普通/held 两入口统一用 128 B 对齐请求，host 传输测试检查实际指针及页边界；
   内核跨页拒绝和收尾 ENOSPC 断言不变。

9. Linux Local 首次机器启动停于 case 前；QEMU 记录 `err=0x7`，写入服务 ELF 的
   `HEAP` 静态区。独立启动器只建立 RX 映像，新增全局分配器需要私有可写区。
   启动器现按 PT_LOAD 的 RW 范围（含 BSS）复制到私有段，先解除原 RX 映射再映射 RW，
   不给予可写区执行权限；源码不再假定 native 服务没有可变静态区。
10. 代理初版同时携带 Local/Remote 路径，超过 1024 页启动段上限。共用 `entry.rs`
    并增加编译期代理入口 `prima-linux-proxy`，裁掉 Local/heap 初始化调用（仍保留部分
    RedoxFS 类型/方法符号，未声称二进制完全剔除它们）；基础端点采用与
    普通启动相同的角色栈预算、保留场景专用 VA，只有场景客户端保留 64 页。
    随后的代理已完成 native 读与七个权限负例，再停于与干净基线一致的
    `S7HALF|first=native`（Linux 已连会话，尚未完成 owner 登记）；不能宣称代理验收通过。

## 测试迁移与历史源码恢复

35 项路径/OFD 测试移到 `fs/redoxfs/tests/shared_paths.rs`，7 项批处理、6 项 WAL
执行器、3 项 reconcile 与 19 项崩溃窗口测试也改用真实 RedoxFS，继续统计块写次数证明
重复请求不重放。另有真实后端 18 项、FileBackend 契约五项、堆一项及 CompactDisk 字节等价测试，共 95 项 host 测试。
新增引用上限测试还捕获并补齐了直接 FileBackend 打开路径的 255 引用准入。

旧测试中依赖 36 B 节点布局、共享内容区精确容量、压实位置、元数据打开引用落盘和失败后
原地重试的断言不再适用。其实际目标由新卷容量预检、邻文件/孤儿数据、补零、短块/部分写、
失败实例隔离、重开清理和旧 epoch 测试承接；不继续声称 RedoxFS 错误意味着底层没有副作用。
普通文件、目录和 symlink 的中立错误形状另由 FileBackend 契约测试直接验证。
另以 384 块真实卷写入 768 KiB 不可压缩内容，触发上游块分配器 NoSpace（非偏移预检或
Disk 错误注入），验证无 OFD 进展、实例锁止及重开原文件长度。

删除前源码可在上述基线精确恢复，历史报告结论保留原范围：

```sh
git show 819fe35b43178992322598eda403d2135cead59a:prima-runtime/src/vfs.rs
git show 819fe35b43178992322598eda403d2135cead59a:prima-runtime/src/vfs/pvfs.rs
git show 819fe35b43178992322598eda403d2135cead59a:prima-runtime/src/vfs/tests.rs
git show 819fe35b43178992322598eda403d2135cead59a:prima-runtime/tests/dg4_pvfs_backend.rs
git show 819fe35b43178992322598eda403d2135cead59a:prima-runtime/tests/dg5_crash_window.rs
```

旧独立 `archive/tools/redoxfs-probe` 仅保留原固定 Git 快照实验；历史字节适配 trait 改为局部定义，
不再依赖已经删除的 runtime Storage。它不是默认镜像的版本或验收入口。

## 本次检查

日志仅留 `/tmp/prima-redox-*.log`，不提交日志附件。下列命令使用 pinned nightly、LLVM bin
与 Cargo，离线约束同时传给 bootloader 的子 Cargo。

| 命令 | 结果与适用范围 |
|---|---|
| `CARGO_NET_OFFLINE=true cargo test -p prima-redoxfs --features host --offline` | PASS，95 passed / 0 failed；真实后端、迁移语义及故障测试 |
| `cargo test -p prima-initgen --features rootfs --offline` | PASS，三个测试；含两个种子的精确解压、挂载与损坏拒绝 |
| `CARGO_NET_OFFLINE=true cargo test --workspace --offline` | PASS，1482 passed / 0 failed / 1 ignored |
| `CARGO_NET_OFFLINE=true cargo xtask lint` | PASS；fmt、Clippy、裸机 kernel、57 文件零 unsafe 与 S6-X3 |
| `CARGO_BUILD_JOBS=2 CARGO_NET_OFFLINE=true cargo xtask test` | PASS，最后一次完整调用 36 程序 / 72 轮，退出 0；第一次调用 68/72 轮、W7/W7b 各双轮 30 s 超时，退出 1，保留失败范围；最后完整调用未改超时 |
| `cargo xtask test` 中 V1–V4 | 最终全量中 V1/V2/V3/V4 各双轮通过；包括 4 KiB record 路径与 EOVERFLOW 见证 |
| `CARGO_NET_OFFLINE=true cargo xtask test-async` | PASS，13 用例 × 2 轮；重放、取消、公平、死亡、恢复控制/重连与关闭 |
| `cargo xtask test-process W7` / `W7b` | W7 对齐修复后已定向双轮 PASS；全量超时后 W7/W7b 分别定向双轮 PASS，未延长 30 s 限制 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -p xtask --features linux-probe -- test-linux` | PASS，11 用例 × 2 轮，stdout/stderr/退出码/审计逐项差分；使用冻结 SHA-256 输入 |
| 同上 `test-linux-proxy` | FAIL，退出 1；修复启动容量/全局帧压力后仍在 `S7HALF\|first=native` 超时；native 正例与七个权限负例已输出，与独立基线同停点 |
| `cargo clippy -p prima-redoxfs --features host --all-targets --offline -- -D warnings` | PASS |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo clippy -p prima-linux --features linux-probe --all-targets --offline -- -D warnings` | PASS |
| 文档 self-test/build/check/check --base 与 `git diff --check` | PASS，598 文档；self-test、build、check、check --base 819fe35 与 diff --check |

本报告不外推宿主 sync_all、RAM 写入或 QEMU 冻结用例到块设备持久化、安全审计、任意恶意
磁盘、长期运行预算或完整 POSIX/Linux 兼容。当前阶段与退出勾选只由[阶段跟踪](../../authority/implementation-stages.md)维护。
