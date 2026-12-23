---
id: report-redoxfs-preflight
kind: report
authority: scoped-host-and-build-evidence
status: verified-with-limits
lifecycle: current
updated: 2026-12-01
---

# FS-R0 RedoxFS 上游前置验证与裸机编译修补

## 结论与范围

已落实作者“近期 RedoxFS 替换 PVFS、长期考虑 Btrfs”的路线记录，并完成首个独立实验：
固定 RedoxFS 提交，4 项宿主迁移见证通过；发现上游 no_std 缺少 alloc 导入，保存
3 处导入的最小补丁后，`x86_64-unknown-none` 核心编译与同一组宿主见证通过。

这是[迁移路线](../specs/2026-12-01-redoxfs-migration.md) FS-R0 的有界前置证据。
默认 Store 仍运行 PVFS，未接入 Prima 服务堆、RedoxFS RAM 镜像或真实磁盘，
没有 QEMU、断电一致性、Linux/Windows 新兼容或阶段 7 退出证据；R1–R4 未完成。

## 基线与输入

- Prima 基线 `ce5cee2001ad045c88a93eec3ac397c89227324b`；工作树含本次讨论此前的
  Linux/Windows/COSMIC 路线文档，未提交。新增探针独立于根 workspace 和启动镜像。
- 工具链：仓库 `nightly-2026-07-30`；宿主 Linux x86_64，Python 3.12.3。
- 上游：`https://github.com/redox-os/redoxfs.git`，提交
  `c2d3d048a3dfb873c666f2e22fa0bf2c987b774f`；包 `0.9.1`、格式 `8`、4096 B 块。
  上游 MIT，未改 Cargo Git cache 或上游检出；补丁只施加于 ignored target 临时快照。
- [独立 manifest](../../../archive/tools/redoxfs-probe/Cargo.toml)固定 Git rev；
  [Cargo.lock](../../../archive/tools/redoxfs-probe/Cargo.lock) SHA-256
  `4efdecb549b3826cf854df21695d0aade16751a148afe19047aba6751854d0ef`。
  锁包含非当前目标的 Redox 条件依赖，不代表它们被链接到探针或 Prima 镜像。
- [alloc 补丁](../../../archive/tools/redoxfs-probe/no-std-alloc.patch) SHA-256
  `bf5b75ca6d1e83f4e033f7cf45f17f83b38e8f6ebd496a1804d14195866b3a38`。
- 所有镜像是进程内 16 MiB RAM；没有调用真实磁盘，也不据 RAM 完成声明持久化。

## 实验与发现

[migration.rs](../../../archive/tools/redoxfs-probe/migration.rs)实现有边界检查的宿主 RAM Disk，
调用上游文件系统接口；未建立可被误用为已授权服务的公共包装层。

| 见证 | 实际检查 | 限制 |
|---|---|---|
| 大于 PVFS 的目录与文件 | 40 个文件、65536 B 模式数据、rename、丢弃实例后重新打开；目录数量与每字节内容一致 | 不是容量极限或吞吐测试 |
| 打开后删除 | open 通知、unlink 后路径不存在而旧对象可读、close 后对象不可读 | 不含 Store owner/fork 或并发 |
| 拒绝/失败不发布名字 | 回调返回 EIO 丢弃事务；首个提交写入返回 EIO；丢弃实例后重新打开，两个名字都不存在 | 不含提交中途部分写入、撕裂头或失败实例原地重试 |
| 无效镜像拒绝 | 零头 open 返回错误且镜像字节未变，块偏移溢出被拒 | 不是任意恶意镜像全面验证 |

未修改上游时裸机核心编译有 4 个 E0425：`disk/mod.rs` 缺少 `Box`，
`filesystem.rs` 两处 `Vec` 类型不可见，`record.rs` 缺少 `Vec`。
补丁仅增加 `alloc::boxed::Box` 和两处 `alloc::vec::Vec` 导入。

[check.py](../../../archive/tools/redoxfs-probe/check.py)验证传入检出的 HEAD，使用 Git archive
提取固定提交到临时目录，检查并应用补丁；用复制的探针 manifest/lock 进行离线
裸机编译和宿主测试，并核对除替换为本地补丁源码的 redoxfs 外，全部依赖身份未变。
它不修改默认依赖、上游检出或 Cargo cache；临时源码退出时清理。

## 命令与结果

从仓库根运行；首次获取固定 Git 依赖需联网，后续命令离线重放。
`/tmp/prima-redoxfs-upstream` 是本次固定 HEAD 的干净检出，可换成同提交的本地检出。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --manifest-path archive/tools/redoxfs-probe/Cargo.toml --features host --locked --offline` | PASS，4 passed，exit=0 | 未修改上游，host/std，无 FUSE |
| `cargo check --manifest-path archive/tools/redoxfs-probe/Cargo.toml -p redoxfs --lib --target x86_64-unknown-none --locked --offline` | FAIL，4 个 E0425，exit=101 | 原版 no_std；保留失败 |
| `python3 archive/tools/redoxfs-probe/check.py --upstream /tmp/prima-redoxfs-upstream` | PASS，exit=0；补丁核心裸机编译 + 4 项 host 通过，依赖身份比较一致 | 编译/host，不是裸机执行 |
| `cargo fmt --manifest-path archive/tools/redoxfs-probe/Cargo.toml --all` | PASS，exit=0 | 独立探针格式 |
| `cargo clippy --manifest-path archive/tools/redoxfs-probe/Cargo.toml --features host --tests --locked --offline -- -D warnings` | PASS，exit=0 | 原版 Git 依赖的探针检查 |
| `cargo test --workspace --locked --offline` | PASS，1258 passed、0 failed、1 ignored，exit=0 | 既有 host 回归；不包含独立探针 |
| `CARGO_NET_OFFLINE=true cargo xtask lint` | PASS，exit=0；fmt、Clippy、裸机内核、51 文件零 unsafe、S6-X3 | 既有静态/构建检查；独立实验另检 |
| `python3 scripts/docs.py self-test` / `build` / `check` / `check --base ce5cee2001ad045c88a93eec3ac397c89227324b`（分别运行） | PASS，各 exit=0，461 文档；`git diff --check` 与探针 fmt check 通过 | 文档与变更守卫 |

补丁裸机编译仍有上游 `BlockLevel` 未使用导入和 `err` 未使用变量两个 warning，
补丁 host 编译有 `err` warning；这些未屏蔽，也未宣称补丁依赖在 `-D warnings` 下通过。

原始输出在 `/tmp/prima-redoxfs-{host,bare,patched,clippy,workspace,lint}.log`；
依赖及编译制品在 Cargo cache 和 ignored target，不提交完整日志或源码快照。
首次网络读取在沙箱内因 DNS 失败，获准网络访问后固定 Git rev 获取成功。
首轮探针另有 crate 名称与 child_nodes 参数不匹配，修正为 `syscall` 和输出 Vec 后通过。
首轮补丁脚本因外层 Git 路径前缀未实际应用补丁，隔离临时 Git 根后复验通过；
上述失败不计入成功测试。

## 迁移前仍须解决

1. `OpenFiles` 直接访问 PVFS 节点及 `open_refs`；`NodeId=u8`、根视图和协议身份需映照。
2. Store 没有可直接复用为 RedoxFS 服务堆的生产分配器；缓存、OOM 与服务映像预算待验。
3. `Disk` 无显式 flush，需明确数据块→新代次头的持久化顺序与设备完成语义；
   当前 host RAM 测试不覆盖。上游的 COW 和错误返回不能代替这项验收。
4. FS-R0 没有参数/恶意镜像 fuzz、内存安全证明、故障中途回滚或全上游测试覆盖。
5. 镜像生成、版本探测、显式升级/导入和默认切换尚未接线；旧 PVFS 数据不能直接 mount 为 RedoxFS。

## 阶段与后继

选型与本报告已登记阶段跟踪，默认文件系统未变，G2/7-F 与其他阶段退出均未勾选，
兼容 profile 和两表无新增 supported 行。后续按 FS-R1 的接口/权限契约、FS-R2 的
Prima RAM 机器见证、FS-R3 的块设备与恢复、FS-R4 的默认切换推进。
Btrfs 仅长期考虑，不在本片新增依赖、接口或格式转换承诺。
