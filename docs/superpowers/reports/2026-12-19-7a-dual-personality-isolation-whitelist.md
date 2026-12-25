---
id: report-7a-dual-personality-isolation-whitelist
kind: report
authority: scoped-implementation-and-validation
status: evidence-complete-review-pending
lifecycle: current
updated: 2026-12-26
---

# 7-A 双 personality 并存：真实白名单、单侧故障与额度耗尽隔离（QEMU/宿主）

## 结论与范围

本片补齐 7-A 的剩余机器观察：同一 QEMU 镜像内运行两条真实冻结白名单
（Linux D12 `busybox cat-shared` 与原生/POSIX sbase `cat /shared/note`），各自
经独立的 Store 策略视图读取显式共享资源；并新增隔离矩阵，验证原生侧占满 Store
每 owner OFD 额度时 Linux 侧继续完成真实白名单用例，以及管理器显式销毁 Linux
任务后原生侧仍能读取共享资源。同时修复代理 v2 异步 tag 与直连 tag 的冲突，并
为 Linux 代理引入不嵌入进程内 RedoxFS/Local 的 lean 构建以守住既有 1024 页
boot service 镜像预算。

**本报告不勾选 7-A、不构成阶段出口签署。** 7-A 仍需组织级独立复核与 P2/P3
遗留评审；默认启动镜像/默认 LibOS 客户端未切换为双路径场景，7-E/7-F 依赖不在
本片范围。范围化契约见
[双 personality profile、视图与隔离契约](../specs/2026-12-19-stage7-7a-dual-personality-profile.md)。

## 基线、输入与实现

- 基线：`0cc955c` 加本片工作树。
- QEMU 输入：`PRIMA_LINUX_ELF=/usr/bin/busybox`（sha256
  `dbac288c29ba568459550a2da9e7ae0ded6b1fc728ee9fad3044c44e62d6ac14`，D12）；
  原生/POSIX sbase `cat` 由锁定 commit
  `c546c3a5724c81cee9a11d816a38ccdf17472129` 源快照按既有冻结编译路径构建。
- `prima-runtime/src/bulk.rs`：修正 `ASYNC_PROXY_OFFSET` 从 `0x0006` 到 `0x0030`，
  使代理 v2 tag 块为 `0x5f60..0x5f68`，不再与直连 `ASYNC_CONFIRM`/
  `ASYNC_OPEN_RECOVERY`/`ASYNC_QUERY` 重叠；新增 host 测试断言 18 个直连/代理 tag
  两两不相交。
- `libos/linux`：拆分 `local-store` feature（主差分二进制与测试使用），代理二进制
  不再链接进程内 RedoxFS/Local/ROOTFS 种子；`entry.rs` 按 feature 裁剪 Local
  分支。lean `prima-linux-proxy` 为 770 页（原 846 页），加上最小服务集/tty/
  sbase C 探针后 boot manifest 共约 968 页，低于既有 `MAX_BOOT_SERVICE_FRAMES=1024`。
- `prima-runtime/src/protocol.rs`：新增 7-A 隔离 kind（`ABI_ISOLATION_QUOTA=0x109`、
  `ABI_ISOLATION_FAULT=0x10A`）、探针/管理器 tag、`TASK` cookie 传递；新增
  `SERVICE_NAME_LINUX_SHARED="lxsh"` 单用例场景名；新增 `SERVICE_SESSION_POLICY_SHIFT=40`。
- `prima-user/src/native_probe.rs`：按任务运行名进入隔离模式——配额模式打开 8 个
  OFD 并记录第 9 个 `EMFILE=24`，保持后等待管理器放行、释放并读 `/shared/note`；
  故障模式等待管理器确认销毁 Linux 后读取 `/shared/note`。
- `prima-user/src/servicemgr.rs`：隔离场景编排（配额释放需 Linux 完成、故障注入
  销毁 Linux 任务并核验 cookie）、双白名单最小服务集下创建带 C 栈/参数的 sbase
  `cat` 任务并把该会话绑定 `SERVICE_ROOT_NATIVE`、输出 `ECHO|`/`S7WHL` 见证。
- `prima-user/src/service.rs`：直接会话按管理器下发的 policy 选择并缓存视图（legacy
  默认 0 = 服务根），直接 `STAGE5_VFS_*` 路径解析使用策略视图。
- `xtask`：新增 `test-abi-isolation`（`--features linux-proxy-lean` 或
  `linux-probe`）与 `test-abi-whitelist`（`--features linux-proxy-lean`）；新增
  `linux-proxy-lean` feature 与最小服务集镜像 builder。既有默认 feature 组合与
  旧 QEMU 事件未改；`test-linux-proxy` 在修复 tag 冲突与 lean 构建后恢复通过。

## 命令与结果

| 命令/输入 | 本次实跑或引用 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `cargo test --workspace` | 本次 | PASS（workspace 全 target，0 failed；含新增 `bulk.rs` 代理/直连 tag 不相交测试） | host |
| `cargo xtask lint` | 本次 | PASS：fmt、clippy `-D warnings`、裸机构建、内核零 unsafe、S6-X3 边界 | host/静态 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-proxy-lean -- test-abi-isolation` | 本次 | PASS：`S7ISOLATION quota=1 fault=1 runs=2`；配额日志 `S7QEX|side=native;errno=24;held=8;status=0`，管理器 `S7ISOQ|case=quota;exhausted=native;other=linux;progress=1;status=0`，Linux `S7LX|read=1;proxy=1;status=0`，原生释放后 `S7QOK|read=1;status=0`、`S7ISO|mode=quota;…;status=0`；故障日志 `S7FOK|side=native;read=1;status=0`、`S7ISO|mode=fault;fault=linux;survivor=native;progress=1;status=0` | QEMU（专用镜像） |
| 同上 `--features linux-proxy-lean -- test-abi-whitelist` | 本次 | PASS：`S7WHITELIST linux=cat-shared native=sbase_cat shared=1 runs=2`；两轮均含 `S6EXIT|case=cat-shared;status=0`、Linux `S7LX|read=1;proxy=1;status=0`、sbase stdout `shared\n`、`ECHO|status=0;len=7;hash=2429839738`、`S7WHL|linux=1;native=1;shared=1;proxy=1;status=0` | QEMU（双白名单） |
| 同上 `--features linux-proxy-lean -- test-linux-proxy` | 本次 | PASS：`S7PROXY abi=2 boots=2 linux=cat,fork,shared,limit native=/README proxy=1 shared_store=1 negatives=7` | QEMU（双 ABI 代理矩阵） |
| `python3 scripts/docs.py self-test` / `build` / `check` / `check --base 0cc955c` | 本次 | PASS | 文档 |

## 失败、反例与限制

- **代理 v2 tag 冲突（已修，保留发现过程）**：新隔离测试首跑时 Linux 代理停于
  `S7LXP|phase=session`；诊断发现 `ASYNC_PROXY_OFFSET=6` 使代理 `ASYNC_OPEN`
  等同于直连 `ASYNC_CONFIRM`，Store 直接分支误收代理消息。改为 `0x30` 后代理
  v2、隔离与双白名单均通过；旧 `test-linux-proxy` 也因此从假死恢复通过。未修改
  直连 tag，未放宽协议校验。
- **能力配额耗尽尝试的失败教训（保留）**：曾尝试在原生探针内派生 56 个能力耗尽
  每空间 64 配额；该做法同时触及全局 192 槽上限，导致 Linux 侧访客 Task 创建
  `ENOSPC`（`S7ERR|stage=guest;code=28`）。这不是单域隔离证据，故改为 Store 每
  owner OFD 配额（8/全局 9），全片不提高全局槽位、任务或页预算。
- **Linux 代理镜像页数（已修）**：RedoxFS `Local` 使代理 ELF 达 846 页，与最小
  服务集/ttys/sbase 相加超过 1024 页 boot service 帧预算，启动在
  `install_boot_image` 拒绝（panic exit 35）。通过 `local-store` feature 裁剪
  代理二进制，未扩大 boot 预算；Linux 代理仍经共享 Store/RedoxFS 访问数据。
- **任务槽与最小集合**：完整 stage5 服务集叠加 Linux 代理会使 Linux 访客 applet
  Task 创建失败；双白名单镜像使用最小服务集与单用例 `lxsh`（仅 `cat-shared`），
  保留两条真实白名单与共享读取，但不声称覆盖 fork/exec 并发或完整 6 applet
  双路径矩阵。
- **范围与限制**：内存/OFD/页帧之外的额度维度、多客户端并发耗尽/崩溃、恢复期限、
  默认 LibOS/Gate 客户端、动态应用（7-E）、驱动/IOMMU/持久化（7-F）、整机断电
  持久及组织级独立复核未做。`test-abi-whitelist` 需要 `linux-proxy-lean` 构建，
  与 `linux-probe` 的本地差分二进制分工；P2/P3 组织级复核状态不变。

## 阶段与证据影响

- 更新阶段跟踪证据索引与 7-A 行链接；**7-A 仍为 `[ ]`**，不改变 7-G 待签署状态。
- 更新 [LibOS 主题](../../architecture/topics/libos.md)、
  [reports/README](../reports/README.md) 与本报告契约链接。

## 2026-12-20 合并后复测

收紧双白名单与故障、耗尽的验收。此前 ECHO 只查到哈希前缀，未核对最终
`S7WHL`。现在逐行核对 Linux stdout 十六进制、原生 stdout、ECHO 长度与哈希、
两侧结果和管理器签认。隔离场景按顺序核对耗尽、Linux 读取和原生恢复，拒绝重复或
冲突的进展记录。保留 Linux 退出行的 requests/unsupported 统计。

在独立构建目录用 `PRIMA_LINUX_ELF=/usr/bin/busybox` 和 LLVM 18 运行
`cargo run -q -p xtask --features linux-proxy-lean -- test-abi-isolation`
及同特性 `test-abi-whitelist`，均退出 0。quota、fault、双白名单各两轮通过。
同环境 `cargo test -p xtask --features linux-proxy-lean` 退出 0，242 项通过。
本轮未扩大白名单或改变默认镜像。

## 后续静态检查与复测

见[双人格路由与四核直投竞态](2026-12-20-fuchsia-routes-smp.md)。后续证据保留本报告的原始失败与验证范围。

## 2026-12-26 运行时授权复核与连续进展

以 fe8851d 为基线。12-20 静态检查指出原耗尽场景执行的是私有 cat 和 M4-fork。
旧结果只能证明私有读取。此前管理器检查策略非零，没有核对所请求的视图是否属于发送方。
此次保留旧代理矩阵，给耗尽窗口单独分配 lxqt 场景名，静态路由同步改为共享 note。

- 管理器在创建时记录完整内核 cookie，按该身份下发直连策略并核对代理请求和完成消息。
  Store 在预留 owner 前比对会话策略、代理 cookie、主体 TaskSend 目标和存活世代。
  两种场景均以真实原生会话、有效主体与回信能力请求 Linux 视图。探针核对管理器来源和
  EACCES，输出 `S7AUTH|caller=native;view=linux;errno=13` 后再注册合法原生代理。
  该反例测到管理器拒绝，未绕开管理器直接向 Store 注入错误策略。
- 两轮配额场景分别记录持有 8 个 OFD、第九次 EMFILE，随后两次 Linux stdout
  `7368617265640a` 和两次 cat-shared 成功退出。收到成功放行后逐一关闭 8 个句柄，
  原生侧重新打开、读取、关闭共享文件。没有提高全局 9 个 OFD 的预算。
- 两轮故障场景均要求销毁成功及旧任务查询 NotFound。管理器清除 Linux 授权身份，
  原生侧确认放行后连续三次打开、核对共享内容、关闭，输出 `S7FOK|side=native;reads=3;status=0`。
  隔离串口按模式与轮次分别保存。以上只证明指定窗口内有限次进展，不推导长期公平、
  反向耗尽、任意崩溃恢复或组织级独立复核结论。

### 本地回归

PATH 前置 /usr/lib/llvm-18/bin，PRIMA_LINUX_ELF 使用 ci-inputs 锁定的 BusyBox。
`cargo test -p xtask --features linux-proxy-lean`、`cargo test --workspace`、
`cargo test --workspace --manifest-path arch/x86_64/Cargo.toml`、
`python3 scripts/check_workspaces.py`、`cargo xtask lint` 退出 0。
Linux CI 增加四步后原三步计数断言失败，更新顺序与输入检查后
`python3 scripts/test_ci.py` 16 项通过。尚未运行 GitHub Actions。

`cargo run -q -p xtask --features linux-proxy-lean -- <命令>` 逐项执行。
`test-abi-routes` 三种 manifest 重建一致，`test-abi-isolation` 配额和故障各两轮、
`test-abi-whitelist` 双白名单两轮均退出 0。未执行默认全量 BIOS 套件。
`test-linux-proxy` 两个镜像退出 0，既有私有读取、fork、共享、限额与七个反例通过。
文档工具 self-test、build、check、check --base fe8851d 退出 0。
