---
id: spec-stage7-7a-dual-personality-profile
kind: specification
authority: scoped-design-contract
status: accepted-scoped
lifecycle: current
updated: 2027-01-01
---

# 阶段 7 子轨 7-A：双 personality profile、视图与隔离契约

## 范围与效力

本文件冻结 7-A 的范围化验收口径：Linux ABI 与 Prima 原生/POSIX ABI 在同一
QEMU 镜像中并存时的两条真实白名单、独立语义状态/根/能力视图、显式共享服务授权、
未授权跨域拒绝，以及单侧故障或额度耗尽后的另一侧进展。上位为
[阶段 7 范围裁决](2026-10-31-stage7-scope-decisions.md) 与
[旧阶段 6–7 计划](../plans/2026-10-27-stage6-7-refinement.md)。

本契约不新增内核可见 personality 域类型，不替代既有 profile/白名单冻结，也不
勾选 7-A。组织和独立复核状态以[阶段跟踪](../../authority/implementation-stages.md)为准。

## 双路径 profile 与真实白名单

| 路径 | ABI / profile | 冻结白名单 | 7-A 机器见证 |
|---|---|---|---|
| Linux | [Linux profile v1](../compat/stage6-linux-profile-v1.md)；内核只做通用装载/Gate/授权 | [D12 静态 ELF 白名单](../compat/stage6-static-whitelist.md)：`busybox-static 1.36.1`（sha256 `dbac288c…6ac14`）6 applet + 2 探针 | 既有 `test-linux` 11 项两轮；双路径镜像运行冻结 busybox `cat-shared` 读取 `/shared/note`（`test-linux-proxy` 与 `test-abi-whitelist`） |
| Prima 原生/POSIX | [POSIX profile v2](2026-10-25-stage5-profile-v2.md)；原生 1–72 号在 `prima-abi`，Linux 号只在用户态适配层 | [sbase 锁定快照](../compat/compat-state.md) `c546c3a5724c81cee9a11d816a38ccdf17472129` 的 `echo`/`cat`/`ls` 冻结集 | 既有阶段 5 全量套件（echo E1–E6、cat C1、ls L1–L3）；双路径镜像运行未修改 sbase `cat /shared/note`（`test-abi-whitelist`）；`test-linux-proxy` 的原生 Rust 探针验证策略负例 |

两条路径均使用真实冻结白名单成员，不以自定义探针冒充白名单程序。7-A 的双路径
镜像组合只选择两条白名单的已冻结成员，不扩展 D12 或 profile v2 的支持面。

## 独立语义状态、根与能力视图

- **根视图由 Store 固定**：`SERVICE_ROOT_LINUX`（`/linux` + 挂载 `shared`）与
  `SERVICE_ROOT_NATIVE`（`/native` + 挂载 `shared`）由 Store 懒创建，客户端不能
  传 NodeId 或策略号选择服务根；代理策略拒绝 `SERVICE_ROOT_SERVICE`。
- **直接文件会话的策略**：管理器在 `SERVICE_SESSION_ADD` 的 bits 40..46 下发
  Store 策略（0 = 服务根，1 = Linux，2 = 原生，3 = 共享）；该字段只由管理器填写，
  客户端请求不携带 policy。`STAGE5_VFS_*` 路径解析按会话策略绑定视图，legacy C
  探针默认 0 保持服务根语义不变。
- **能力视图**：每个 personality 任务/Process 使用自身内核 Task 能力空间与根
  Namespace 权限；Linux 代理根保留 `Derive|NsResolve`，原生/POSIX C 任务由管理器
  创建且不持代理选择权。两者的 Store 会话由管理器签发、Store 按内核 cookie/Process
  绑定 owner，旧 incarnation/伪造槽位/重放序号被拒绝。
- **语义状态分离**：Linux 前端维护自己的 Process/线程/fd/OFD 会话状态；原生/POSIX
  C 任务的 musl/适配层维护自己的 fd/cwd 表与 OFD owner；不存在共享可写兼容状态。
  共享写入仍经 Store owner/OFD 与视图检查。
- **视图语义**：绝对路径从视图根开始，`..` 在根处停留，符号链接绝对目标从视图根
  重开、相对目标不得越界；`shared` 只匹配根的第一段。私有根互不可见，越界/猜 fd/
  重放/伪造槽位均返回各自契约的确定错误。

## 显式共享服务与跨域拒绝

显式共享对象是 Store 服务本身及受控的 `/shared` 子树（当前为只读 `note` 文件，内容
`shared\n`）。Linux 与原生/POSIX 各自经自己的授权会话/owner 打开该路径，不能互相
读取对方的 `/linux` 或 `/native` 私有根。管理器的授权检查只接受已登记会话与匹配
发送者 cookie，路径策略与 owner 隔离由 Store 统一执行，不在 personality 前端单独
做字符串前缀判断。

## 运行时视图复核（2026-12-26）

管理器按创建时的完整 Task cookie 为 Linux、原生代理和隔离探针指定直连视图。
代理注册必须来自同一世代的已登记会话，带有效主体 TaskSend 和指向发送方的回信能力，
请求策略与固定视图一致且无保留位。错误视图经有效回信能力返回管理器 EACCES，
成功必须由已绑定的 Store 回应。Store 再次核对代理会话策略与主体任务。
两种隔离场景都用原生探针携真实主体和回信能力请求 Linux 视图，要求拒绝后仍能登记原生代理。

[专用诊断复验](../reports/2026-12-29-stage7-1-joint-validation.md#7-a-store-主体与策略复验)在 `abi-joint` 下分别改变命名主体和请求策略，要求 Store 分项拒绝，代理、客户端及 owner 槽不变，随后合法注册并读取。诊断选择位和回执标记不纳入普通配置 ABI。

## 单侧故障与额度耗尽隔离

- **额度耗尽**：原生侧占满其 Store OFD owner 配额（每 owner 8，全局 9），第 9 个
  打开得到 `EMFILE=24`，此时保持 8 个句柄不放；管理器随后才创建 Linux 侧，要求
  Linux 真实白名单用例 `cat-shared` 连续执行两次，每次输出 `shared\n` 并成功退出（`S7LX|read=1;proxy=1;status=0`）并由
  管理器签认 `S7ISOQ`，再放行原生侧释放句柄并完成 `/shared/note` 读取。
- **单侧故障**：管理器在原生侧探针就绪后销毁 Linux 任务并确认其 cookie 失效；
  销毁调用须成功，旧 Task 查询须返回 NotFound。原生侧收到成功放行后建立自己的 `/native` 会话，连续三次打开、读取并关闭 `/shared/note`。
- **全局预算不放宽**：本契约不提高 64 Segment、1280 能力历史、149 页单段、
  1024 页 boot service 镜像等既有预算。Linux 代理镜像以 `local-store` feature
  裁剪掉仅主差分二进制与测试需要的进程内 RedoxFS/Local 实现，代理仍使用共享
  Store/RedoxFS；既有两个 v1/v2 会话 tag 块保持互不相交（代理 v2 使用
  `0x5f60..0x5f68` 区块）。

## 明确限制

- 双路径镜像为专用 QEMU 场景构建；默认启动镜像、默认 LibOS 客户端和未改动的
  stage5/6 回归范围不被本契约扩展。
- 额度耗尽只验证 Store 每 owner OFD 维度；CPU/设备/物理帧等维度与多客户端并发
  耗尽、恢复期限不在本契约范围。
- 单侧故障是管理器对一个存活 Linux 场景任务的显式销毁注入，不是任意指令级崩溃。
- 组织级独立复核、7-E 动态应用、7-F 驱动/持久化与整机断电持久仍是 7-A/阶段 7
  的独立义务；本契约不据实现证据自签阶段。
