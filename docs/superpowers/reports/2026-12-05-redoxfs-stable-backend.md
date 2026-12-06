---
id: report-redoxfs-stable-backend
kind: report
authority: scoped-implementation-and-validation
status: partial-validation
lifecycle: current
updated: 2026-12-06
---

# RedoxFS 稳定版、共享路径/OFD 接线与磁盘镜像工具

> 后继：[2026-12-06 默认 Store/Linux 替换与 PVFS 删除](2026-12-06-redoxfs-default-replacement.md)。
> 下列“默认仍用旧后端”及测试计数描述本片 2026-12-05 的验证基线，不能覆盖后继实现。

## 结论与范围

新增根 workspace 的 `prima-redoxfs`，直接用 RedoxFS 实现 `FileBackend`，
并把现有路径、受限根、OFD、proxy/bulk/WAL 共同执行器接到节点接口，
提供显式空盘/rootfs 创建与只读检查磁盘镜像头的工具。这是[全面替换计划](../plans/2026-12-05-redoxfs-full-replacement.md)
的核心前置片，**尚未完成 PVFS 移除**：默认 Store 与 Linux 本地 fixture 仍创建旧字节后端；
同一套路径/OFD 已在真实 RedoxFS 上取得 host 接线证据。
无默认 RedoxFS 镜像切换或 RedoxFS guest 证据，不关闭 DG-4/7-F。

## 基线、版本与来源

- Prima 基线 `819fe35b43178992322598eda403d2135cead59a`，开始时工作树干净。
- 仓库 pinned nightly-2026-07-30；Linux x86_64 host。
- 2026-12-05 查询 crates.io API 的非撤回、非预发布版本，最新为 **0.9.1**，
  发布时间 `2026-07-01T14:33:09.127303Z`；[官方发布文档](https://docs.rs/crate/redoxfs/0.9.1)。
- [发布包](https://crates.io/api/v1/crates/redoxfs/0.9.1/download) SHA-256：
  `a66d0c043a5768739851a7e5775192a70fdffdbf3418c22fd7927415d41a87c3`，
  与 crates.io API checksum 比较一致；包内 VCS 为 `473b4baeb041ebe14504f30693393b1cae52558c`。
- `third-party/redoxfs` 保留发布包源码、原 `LICENSE` 与 `prima-provenance.toml`；
  no_std 修补只增加两处 `Vec` 导入，将 BlockLevel 导入限制为 std，并修复 cfg(log)
  关闭时的未使用变量；其余本地源码变化为 pinned cargo fmt。
- 格式版本 8、块 4096 B，与旧 FS-R0 的同名 Git 包源码身份不同；旧探针与报告保留
  `c2d3d04…` 原范围，不把旧结果当作稳定发布包验证。根 Cargo.lock 固定本次传递依赖图。

## 实现与命令

`RedoxBackend` 绑定实例 epoch，拒绝 0/超 u32 对象号、非法单分量名字、目录文件数据
操作与旧代次引用；路径授权仍由调用方负责，不接受全局路径。内部 ExactDisk 在
每次 I/O 检查块偏移乘法/长度溢出、容量及精确完成量，拒绝短块传输。
普通文件 create/lookup/read/write/truncate/rename/unlink/open/close 使用上游事务。
上游通知修改非事务内存，因此 I/O 或空间失败后锁住实例，后续操作不得原地重试。

镜像命令（尺寸为字节，最小 `(256+4)*4096=1064960`）：

```sh
cargo run -p prima-redoxfs --features host --bin prima-redoxfs-image -- create /tmp/prima-redoxfs.img 16777216
cargo run -p prima-redoxfs --features host --bin prima-redoxfs-image -- create-rootfs /tmp/prima-redoxfs-root.img 2097152
cargo run -p prima-redoxfs --features host --bin prima-redoxfs-image -- check /tmp/prima-redoxfs.img
```

create 使用 create_new，不覆盖既有文件、设备或符号链接；完成后宿主 sync_all，失败
保留部分文件，不自动重试/格式化。check 用只读描述符扫描 256 项提交头环，验证
签名/版本/哈希/代次槽位置/容量/UUID 一致性，拒绝加密、可识别的未知版本与全无效头。
损坏旧头可跳过，有效头按最高代次选择。**check 只检查头，不是 fsck**，不遍历文件树。

## 路径/OFD 后继接线

`prima-runtime::vfs::NodeBackend` 只提供实际需要的节点/目录/引用/数据操作，
原路径、共享视图、权限和 owner/能力域/fork 算法共用。`legacy_nodes` 是待移除的字节
后端迁移桥；`prima-redoxfs/src/nodes.rs` 实现真实 RedoxFS 操作，不保存嵌套 PVFS 镜像。

- `Node` 增加编号、size 改为 u64，PVFS 旧 36 B 节点编码仍维持原范围；
  RedoxFS 的目录 metadata size 转为原 Prima 的 0，文件实际长度不截断。
- 路径号 `inode-1` 与原 root=0/初始 fixture 号一致，OFD 身份记录真实 inode；
  用有界 32 项父/名称索引支持 `..` 与 unlink 孤儿，不把 inode 当授权。
  名称仍 16 B、路径 64 B，32 项预算包含未关闭孤儿，未扩大 profile。
- OFD 在副作用前检查表/owner/能力域预算，acquire/release 交给后端；
  带实例后端即使调用者忘记给表重绑 epoch，读写仍拒绝旧引用，close 只清本地槽位。
- 数据操作借用当前节点快照，旧后端搬移数据后仍更新同一快照，避免旧偏移被继续使用；
  成功写入后不做可能失败的元数据刷新，以免隐藏完成量。
- 主动构建 `populate_root`/create-rootfs 生成原 13 项 fixture（含 tiny.elf 和 Null 标记），
  镜像重开检查 ELF magic。已有目录项拒绝 populate，不在挂载时自动初始化。
- 旧 positioned-I/O 哨兵 4095 在大后端中不能命中真实偏移：保留句柄/epoch/权限检查，
  读 EOF、非空写 NoSpace、空写 0，且不改游标/内容。源码契约见
  [节点接口后继](../specs/2026-12-05-dg4-backend-interface.md#r2-路径与-ofd-的节点接口2026-12-05-后继)。

16 项 host 测试包含原 7 项、提交头环选择/版本拒绝、字节名称往返、外来配置拒绝、预置失败根权限及受限根/链接/null、owner/fork/unlink、配额与 epoch、
rename 保留旧 OFD/70 KB 稀疏文件/饱和哨兵，以及真实 proxy/bulk/WAL 去重执行器。
Null 的 `0x2000` 类型在 Prima 中解释为虚拟设备；上游 FUSE 设备行为未验。
挂载与 CLI 共用 `inspect_headers`，从最高有效代次槽进入上游 open；零槽损坏仍可读取后续
有效提交，发现可识别的未知版本拒绝挂载且不改镜像。首片直接固定槽 0 的限制已由此修复。
该头检查不是完整 fsck；索引只面向受控构建的有界镜像，不是任意恶意镜像的预算/安全验证器。

### Prima 磁盘配置与名称映射

上游 0.9.1 的路径 API 使用 UTF-8 `str` 并拒绝 `:`，直接调用会收窄原 Prima 字节名契约。
适配层把可打印 ASCII（除 `%`、`:`）原样存储，其余字节用大写 `%HH` 表示；
逻辑 16 B 名称最多占 48 B 物理名。`%` 自身编码，解码后重新编码验证规范拼写，
因此 `:`、`%3A`、非 UTF-8、UTF-8 与控制字节不相互别名；测试覆盖重开、rename 和 unlink。

为避免误解释外来上游卷中的字面 `%3A`，显式创建时在提交头 padding 起点（块内
偏移 3168、8 B，受原头哈希保护）登记 `PRIMAv1\0`。有编译期 Header 偏移守卫。
此标记说明同一 v8 中的 Prima 名称/虚拟节点使用配置，不是 RedoxFS 官方新版本。
挂载在上游 cleanup 前检查最高有效头的配置，无/未知标记返回 Unformatted 且不改镜像。
`check` 仍只检查头，另打印 `profile=prima-v1` 或 `unsupported`；原生上游工具看到编码后的
物理名。正式导入外来卷、早期本片无标记镜像的升级均未实现，不能隐式采用编码解释。

## 本次检查

均为本次实跑；命令从仓库根运行，PATH 包含 `/home/alma/.cargo/bin`。

| 命令 | 结果与范围 |
|---|---|
| `CARGO_NET_OFFLINE=true cargo test -p prima-redoxfs --features host --locked --offline` | PASS，16 passed / 0 failed；真实后端、共享路径/OFD/proxy/bulk/WAL、重开、短读/部分块写与 rootfs CLI |
| `CARGO_NET_OFFLINE=true cargo check -p prima-redoxfs --target x86_64-unknown-none --locked --offline` | PASS；no_std 核心编译，不是裸机执行 |
| `CARGO_NET_OFFLINE=true cargo clippy -p prima-redoxfs --features host --all-targets --locked --offline -- -D warnings` | PASS；覆盖 host 工具与新增测试 |
| `CARGO_NET_OFFLINE=true cargo test --workspace --locked --offline` | PASS，1476 passed / 0 failed / 1 ignored；默认 feature，不含上述 16 项 host 测试 |
| `CARGO_NET_OFFLINE=true cargo xtask lint` | PASS；fmt、workspace Clippy、裸机 kernel、57 文件零 unsafe 与 S6-X3 |
| `python3 scripts/docs.py self-test` / `build` / `check` / `check --base 819fe35b43178992322598eda403d2135cead59a` | PASS，各 exit=0；597 文档 |
| `git diff --check` | PASS |

QEMU 回归正在验证共用策略对旧默认镜像的影响；不把它记为 RedoxFS guest 见证。完整日志仅在 `/tmp/prima-redoxfs-*.log`，不提交。

## 失败与限制

首轮宿主 PATH 缺少 cargo，改用 `/home/alma/.cargo/bin`。原快照初版验证通过后，
按作者“最新稳定版”指示替换基线并重跑，不复用快照结果。首次离线稳定版解析缺少
env_logger 的 jiff 依赖，联网取得正式依赖后重跑。首次 workspace 编译的 bootloader
子 Cargo 尝试联网失败，后续以 `CARGO_NET_OFFLINE=true` 约束子进程并通过。
初次 host Clippy 拒绝手写取模判整除，改为标准库 `is_multiple_of` 后通过。
初次文档检查拒绝未登记 status 和缺失计划索引，改用已有 `in-progress`/
`partial-validation` 并补索引后通过。

块短写/事务错误可能已改变底层字节；返回 Io 不代表回滚或副作用不存在，须丢弃实例。
没有断电模型、fsync、受管堆、任意恶意镜像安全证明或长时运行预算。
稳定版上游没有 batched-write 方法，不能把旧 Git 探针的 Disk 形状外推到正式包。

### 后继接线的失败与整改

- 新测试首次把 symlink 的 target/path 参数写反，修正测试调用后，受限根拒绝仍保持原断言。
- 共享节点写入若不保留可变快照，会在旧后端搬移后留下旧 data 偏移；接口改为借用快照，
  不通过写入后刷新元数据掩盖已完成字节。旧回归继续保留。
- 加强饱和哨兵时既有空写断言捕获 `NoSpace`/`0` 差异，恢复空写 0；
  RedoxFS 负例同时检查错误句柄与真实偏移内容不变，没有删除旧断言。
- 原先将非 UTF-8 名当作 Invalid 的测试已改为字节名正例，保留空名、NUL、slash 与点名
  拒绝；通过可逆编码保留旧语义，未以“上游只接受 UTF-8”收窄现有契约。
- 故障负例复现代理预置的实际权限偏差：临时 chmod 根并提交后，拒绝后续磁盘写，
  新实例重开得到 0755（493），预期 0555（365）。改为服务控制路径在固定、已解析目录上
  调用底层创建，不再临时 chmod 根；同一负例现通过。客户端仍走路径授权检查。
- bulk 的 `DIRFD_ROOT` 原先错误返回全局 ROOT，私有视图中的相对 OPEN 返回错误；
  改用 view.root，并同步 WAL reconcile，新增私有根相对 OPEN 与创建状态对账断言。
- 完整 QEMU 初次因缺 musl/sbase 快照及沙箱拒绝宿主 UDP 网络调用失败；从同一基线
  的本机 `/home/alma/projects/PrimaOS/target` 恢复干净源码并核验 Git 身份，musl 原归档
  SHA-256 与锁一致。第二次缺 llvm-ar，补 pinned nightly 的 rustlib LLVM bin 到 PATH。
- 恢复环境后首个默认镜像 run=1 空 stdout/stderr，30 秒超时；同镜像 run=2 通过。
  W7 run=1 也超时（已到 BIOS boot 输出，同镜像 run=2 通过）；该套 2 项失败，
  其余轮次通过。默认轮为空输出，W7 非空，不能笼统当作相同根因。
  第二套（不并行其他 host 检查，CARGO_BUILD_JOBS=2）默认/W7 双轮通过，但 L1 双轮
  均空 stdout/stderr 超时，整套仍失败，其余轮次通过。两套分别 70/72 通过，不能合并宣称
  一套完整 72 轮 PASS。上述全量发生于最后的预置/相对 dirfd 修复前；最终树仍须完整重跑。
  根因未单独证明，不能据其他轮次通过抹去失败。

WAL 接线 host 见证覆盖正常读取与重复批不重放，以及视图内创建状态对账；
RedoxFS 不确定提交写的完整恢复分类/故障矩阵仍留 FS-R3，不能外推该保证。

## 后继关系

补强 [FS-R0](2026-12-01-redoxfs-preflight.md) 与 [Disk 适配见证](2026-12-04-dg4-redoxfs-adapter.md)，
在正式发布包上实现中立文件后端；不替代原报告历史结果。
按全面替换计划继续迁移策略/OFD/分配器/启动输入/块服务并删除旧实现。
版本、格式、堆、提交顺序或共享模型变化触发复核。
