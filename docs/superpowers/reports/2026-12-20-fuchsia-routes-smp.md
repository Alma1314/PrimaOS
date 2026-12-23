---
id: report-fuchsia-routes-smp
kind: report
authority: scoped-implementation-and-validation
status: validated-with-limits
lifecycle: current
updated: 2026-12-21
---

# Fuchsia 借鉴 A 与 B2，双人格静态授权及四核直投竞态

本次执行[计划 A 和 B2](../plans/2026-12-20-fuchsia-adoption-roadmap.md)，基线为 `2ab271e`。
保留[7-A 原始见证](2026-12-19-7a-dual-personality-isolation-whitelist.md)与
[7-B 失败史](2026-12-20-stage7-7b-smp-runtime.md)。没有增加人格、系统调用、默认特性或阶段签署。

## 7-B 停滞与修复

- 原四核压力 BIOS（SHA-256 `8497e1227a587a9f5456848736177f50482d86f5036f4a344ee6385c0d64b7cb`）单独运行，MTTCG、qemu64、128 MiB。前五次退出 33，第六次最后串口为 `seq=11|event=cow_ready`，约 180 秒后由宿主终止。30 秒后用 QEMU HMP 逐核执行 `info registers`，隔约 5 秒再取一次。按当轮内核重定位基址还原，首次四核均落在 `idle_for`（偏移 0x1076b2），第二次 BSP 仍在此处，其余三核在 `queues::peek_matching`（0x10c9c4）。因此已经放行 AP，不能用最后一条串口推断建根挂死。后续尝试从第二条监控连接读取队列未成功，没有原轮消息内容。
- [发送路径](../../../arch/x86_64/kernel/src/syscall.rs)在锁外读到接收者未阻塞，跳过输出预检。若其间接收者完成 `recv_call` 登记并阻塞，[锁内发送](../../../arch/x86_64/kernel/src/bootstrap.rs)仍会直投。旧发送者此时取走 pending、清空输出登记、只写 payload。[运行库](../../../prima-runtime/src/ipc.rs)拒收 id 为零的消息。[压力驱动](../../../user/probes/src/smp_stress.rs)忽略接收错误，四个 worker 各只发送一次汇总后阻塞，少一个汇总就无法收尾。先前修正的保存帧覆盖和漏入队都无法补齐这次缺失的元数据。
- 专用镜像模式 4 仅对四个汇总 payload 模拟过期的未阻塞观察，保留真实的锁内判定。修复前用 `timeout 180` 执行同样四核配置，退出 124，串口同样停于 seq11。四核均已恢复任务，末次发起的 ticket 分别为 245、248、243、249，目标均已确认。修复后在同一注入下成功，要求至少一次汇总走延迟写回，且完整通过压力协议。这个对照验证了一个可导致该症状的竞态，不能追认此前每次超时的唯一原因。
- 修复在实际直投且预检错过已登记接收时保留完整 pending，按原 owner 入队。接收者恢复时由 `complete_pending_recv` 用本次缓冲完成句柄、发送方、世代、消息 id 和 payload，清理登记一次，避免重复计为内核消息。无接收缓冲的异常等待保留原路径。未改变 TLB 确认规则或 180 秒压力上限。另将 `bench-smp-runtime` 纳入既有镜像锁，避免并跑覆盖共享工件。

## 普通 SMP 的独立自毁竞态

首轮 `test-smp-runtime` 前三次通过，第 2 组四核已输出 boot_complete，验收仍退出 1。task 4 的自报与根清理最终都成功，但 `task4_map_dead` 为 EACCES。父任务在收到子任务 ID 后固定让出一次就验证销毁，另一 CPU 可能尚未完成自毁。旧注释称发送者死亡撤回排队消息，与 COSIR 的 FromTask 语义和 `IpcQueue::remove_task` 仅删除接收者消息的实现不符，已纠正。

[SMP 专用 init](../../../arch/x86_64/init/src/code.rs)在创建者阻塞时发布子任务，先接收 ID，再让出并通过 SYS_TASK_INFO 等到该任务返回 ENOENT。其他错误触发非法指令，未结束仍受原宿主截止约束。保留独立的 SYS_MEMSEG_MAP 和 ENOENT 校验。并发映射额外核对任务存活，覆盖销毁已提交但调度根尚未清除的窗口。默认生成器输出不变，单测检查 SMP 替换仅限 2769..2834。此失败有完整启动记录，单列处理。

## B2 快照与反例

`cargo run -p xtask --features smp-diagnostics -- test-smp-diagnostics` 使用独立压力镜像。
[内核记录](../../../arch/x86_64/kernel/src/progress.rs)占一个 4 KiB 对齐静态页。每核八个 64 位字依次为序号、累计阶段位、恢复数、最后发起批次、目标、已确认、最后应答批次及 TSC。CPU 由槽号给出，建根前 TSC 标识本轮。位 1/2/4/8/16/32 分别为开始建根、完成建根、放行、进入调度、已尝试恢复和 AP 到达等待点。序号零或奇数均不可采信，跨核时间戳独立。写入不分配、不加锁、不打印。确认掩码只在变化时记录。
[宿主](../../../xtask/src/qemu/diagnostics.rs)用 debugcon 的 readback 选择模式，待退出或超时清理后从本地 QEMU 共享内存文件查找唯一标记页。Unix 新文件权限 0600，正常返回及错误退出均由 Drop 清理。宿主有整机内存读取权，禁用于不受信任的宿主。强杀宿主进程可能留下文件。缺页、重复、世代缺失、模式不符或不完整只报失败。没有来宾读取 API。

| 模式 | 验收条件 | 初轮观测 |
|---|---|---|
| 0 正常 | 全核恢复、末批确认、完整压力见证 | 236 批，16 fork、16 exec |
| 1 放行前停住 | 30 秒负例超时，BSP 仅有建根两位 | BSP 0x03，AP 均 0x20 |
| 2 AP1 未调度 | 30 秒负例超时，BSP 已放行，其余 AP 进入调度 | AP1 0x20，AP2/3 0x28 |
| 3 目标延迟 | 目标失效后停在 ACK 前，原有截止触发 panic 退出 35 | CPU1 ticket 1，目标 0x1，确认 0 |
| 4 汇总直投 | 至少一次漏预检仍完成全套压力校验 | 两次延迟交付，250 批 |

初轮正常与模式 4 部分时间和旧版强制停滞试验重叠，耗时不能用于性能比较。负例宿主超时与来宾 panic 均为预期结果，不能算普通启动成功。

## A1 授权来源和三个场景

[镜像清单](../../../xtask/src/image.rs)和[隔离构建](../../../xtask/src/linux_proxy.rs)拥有实例身份。
[initgen](../../../arch/x86_64/init/src/lib.rs)依据 alpha、管理器索引生成 init。
[管理器](../../../user/services/src/servicemgr.rs)按 kind 建立 log、ns、Store，Store 完成挂载探针后建立场景客户。白名单另有 tty、参数块与 C 客户。参数块是输入，不执行。管理器以自身 Task 根派生 TaskSend，以程序段派生 SegMapR，初始 namespace 为 NsResolve，Linux 另有 Derive。Store 创建返回的管理能力只建模相关的 Derive 和 TaskSend 两位，向会话派生 TaskSend，不能据此获得文件写权限。
[会话表](../../../prima-user/src/sessions.rs)以真实 cookie 和进程区分 owner。静态 owner 1/2 分别标记 Linux 与原生域，不预测实际槽号。直接 C 会话由管理器指定策略，代理会话须绑定主体能力。[Store](../../../user/services/src/service.rs)执行视图和 OFD 约束。所有场景禁止跨域私有读取、服务根替代、共享写和借用另一 owner。

| 实例与时序 | 必需操作及峰值 OFD | 实际串口判据节选 |
|---|---|---|
| 0x107 Linux + 0x101 原生 POSIX | 各以独立 owner 打开、读取、关闭共享视图 3 的 /shared/note，各 1 | `S6EXIT|case=cat-shared;status=0`、`S7WHL|linux=1;native=1;shared=1;proxy=1;status=0` |
| 0x109 先耗尽，之后创建 0x105 | 原生视图 2 的 /README 占 8，第九次 EMFILE。Linux 视图 1 读 /fixture.txt 占 1。原生释放后读 /shared/note | `S7QEX|side=native;errno=24;held=8;status=0`、`S6EXIT|case=cat;status=0`、S7LX、S7ISOQ、S7QOK、S7ISO 依序 |
| 0x105 先创建，0x10a 就绪后销毁 Linux | Linux 无必需成功读，原生收到放行后读取 /shared/note，占 1 | `S7FOK|side=native;read=1;status=0`、`S7ISO|mode=fault;fault=linux;survivor=native;progress=1;status=0` |

**契约偏差**　[7-A 规格](../specs/2026-12-19-stage7-7a-dual-personality-profile.md)要求耗尽窗口运行 cat-shared，实际[代理入口](../../../libos/linux/src/entry.rs)选择 cat 与 M4-fork。该轮只证明 Linux 私有读取进展，不能把独立白名单的共享读取移入耗尽窗口。此处维持现有行为。代理注册处检查主体与非服务根，静态视图表不能证明运行时拒绝所有非零错域策略。留给 C1 核对。

## A2 与 A3 检查边界

[检查器](../../../xtask/src/routes.rs)复用 manifest kind，不另建 Theseus 服务身份库。显式输入按键排序，启动依赖做深度优先排序并返回完整环，运行期互发只检查端点存在。先检查初始授予与逐跳减权，再检查各 owner 的请求和编译期 OFD 容量。只在全部通过后返回计划。策略及管理器行为是按源码整理的预期值，未从机器码反推授权。程序契约只适用于已有 POSIX note 的 cat。
常规构建默认关闭观察，设置 `PRIMA_OBSERVE_ROUTES=1` 后只打印结果。独立入口两次组装各场景，比较带头、对齐填充、服务顺序、程序及 init 的完整 ramdisk，无归一化。逐个删除组件，破坏 init 和客户 ELF，变异 cat persona。移除 Store 必须在写出前报缺失，并验证专用输出路径前后均不存在。未比较 BIOS/UEFI 容器。检查器不替代运行期授权，也未成为默认门禁。

## 验证记录

复测延续至 2026-12-21。使用仓库 nightly，PATH 加入 /usr/lib/llvm-18/bin，Cargo 离线。Linux 输入为 /usr/bin/busybox，SHA-256 `dbac288c29ba568459550a2da9e7ae0ded6b1fc728ee9fad3044c44e62d6ac14`。下表的 feature 和子命令均通过 `cargo run -p xtask --features <feature> -- <command>` 执行。各 QEMU 镜像串行构建运行。

| 命令或配置 | 结果及边界 |
|---|---|
| `cargo test --workspace`、`cargo xtask lint` | 退出 0，1533 通过、1 忽略，机制层零 unsafe |
| `cargo test -p xtask --features linux-proxy-lean`、`--features smp-diagnostics` | 退出 0，258 和 257 通过。专用配置 Clippy 初次报循环、闭包、取模及分块告警，整理后 `cargo clippy -p xtask --features smp-diagnostics --all-targets -- -D warnings` 退出 0 |
| linux-proxy-lean / test-abi-routes | 退出 0，0x107、0x109、0x10a 均 bytes=identical、invalid_published=0 |
| smp-runtime / test-smp-runtime | 自毁修正后退出 0，2/4 核各两轮，四次均为 `task4_map_dead=0xfffffffffffffffe` |
| smp-diagnostics / test-smp-diagnostics | 最终版退出 0。模式 0、4 均通过四核真实压力校验，分别 264、250 批。模式 4 有两次汇总延迟交付。模式 1、2 分别收到预期的 30 秒宿主超时。模式 3 在 ticket 1 等待 CPU0 时触发预期 fail-stop |
| smp-stress / test-smp-stress | 退出 0，2/4 核各两轮，四核两次均完成 16 次 fork、16 次 exec、250 批 shootdown |
| smp-stress / bench-smp-runtime | 两轮独立命令均退出 0，各 15/15。首轮在自毁修正前，部分时段与 host 编译重叠。最终配置 1/2/4 核各 5 次均通过 |
| shootdown-probe / test-shootdown | 退出 0，2/4 核各两轮，含延迟应答、重复、超时与退休根反例 |

最终 4 核压力镜像关闭诊断时，5 个来宾周期样本范围为 6,802,947,354 至 7,948,272,087，中位数 7,642,448,667。开启诊断且无注入的 1 个样本为 7,196,794,710，耗时 16.07 秒（含宿主采集）。粗差 −5.8% 落在未插桩波动范围内，不能据此宣称加速或零开销。两边均使用原有压力期限，未测硬件或长期故障率。

### 普通镜像回归与保留失败

- `linux-proxy-lean` 的 `test-abi-whitelist` 首轮退出 0。`test-abi-isolation` 首轮退出 1，配额双轮、故障第一轮成功，故障第二轮 30 秒超时，最后 seq11。当时宿主还在编译，未证明因果。独立启用 `PRIMA_OBSERVE_ROUTES=1` 复跑两条命令均退出 0，四轮隔离和两轮白名单各有静态计划及真实串口见证。
- `cargo xtask test` 退出 1，71/72 通过。仅 E6 第二轮 30 秒超时，stdout 和 stderr 为空，未获得来宾进度。Linux R3 的 UDP 参考程序在沙箱内返回 EPERM，获准在沙箱外执行参考和套件后，R3 的参考与两轮 BIOS 都通过。E6 另用临时单测入口 `cargo test -p xtask isolated_e6_replay -- --nocapture` 退出 0，沿用镜像锁、`check_stage5_linux_echo`、`ECHO_CASES` 中的 E6、`build_images_for_echo` 与 `test_program_twice`，验证两轮 `echo -- -n`，未保留临时入口。此结果没有覆盖原失败，也未确认空输出的原因。
- 文档自测、构建、检查和基于 `2ab271e` 的变更检查均通过。没有新增 COSIR 抽象操作或 Lean 证明。
