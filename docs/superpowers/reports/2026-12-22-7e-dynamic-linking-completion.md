---
id: report-7e-dynamic-linking-completion
kind: report
authority: scoped-implementation-and-validation
status: evidence-complete-review-pending
lifecycle: current
updated: 2026-12-26
---

# 7-E 双 personality 有界动态链接：ELF 解释器、共享库绑定、TLS、白名单与正反例

## 结论与范围

本片按[阶段 7 范围裁决](../specs/2026-10-31-stage7-scope-decisions.md)的 7-E
义务交付首个完整垂直切片：Linux 人格执行未修改的 `ET_DYN` 动态 ELF
（真实 `PT_INTERP`/`PT_DYNAMIC`/`DT_NEEDED`、GOT/PLT 重定位、共享库 TLS），
Prima 原生/POSIX 人格以独立解释器/共享库制品执行同源动态装载；两条路径均有
白名单、正例、四类负例与两轮 QEMU 机器证据，Linux 路径另在宿主直接执行同一
解释器字节做 stdout 差分。契约冻结于
[7-E 动态链接契约](../specs/2026-12-22-stage7-7e-dynamic-linking-contract.md)，
白名单与制品哈希见
[动态白名单台账](../compat/2026-12-22-stage7-7e-dynamic-whitelist.md)。

**不勾选 7-E**：组织级独立复核未完成；首片仅冻结自定义的有界 ELF64 动态 ABI
与极小共享库，不覆盖上游 glibc/musl `ld.so`、完整 `_start`/auxv/argc-argv 启动、
任意未知动态程序、文件映射、懒绑定、IFUNC、符号版本、动态 TLS、并发装载及
7-F/7-G/7-H 依赖。范围化实现与证据已闭合到声明边界，阶段跟踪的 7-E 仍为 `[ ]`。

## 实现内容

| 路径 | 内容 |
|---|---|
| `libos/linux/dyn/dyn_core.h`、`dyn_core.c` | freestanding x86_64 ELF64 动态装载核心：ELF/程序头/`PT_DYNAMIC` 边界校验、`PT_LOAD` 固定映射与 W^X 拒绝、`PT_INTERP` 精确匹配 `/lib/prima-ld.so`、依赖表白名单与递归装载、线性全局符号查找、`RELATIVE`/`64`/`GLOB_DAT`/`JUMP_SLOT`/`TPOFF64`/`TPOFF32` 重定位、variant-II initial-exec TLS 映像与 TCB、init array、入口返回及确定性错误码 |
| `libos/linux/dyn/dyn_loader.c` | Linux guest 解释器：仅用标准 x86_64 Linux syscall（`mmap` fixed、`mprotect`、`arch_prctl`、`write`、`exit_group`）驱动共享核心；固定 arena 0x50000000 及独立负例基址；打印并退出 |
| `libos/linux/dyn/dyn_harness.c` | 真实 `execve` 驱动：先断言 `/dyn/unlisted` 返回 `ENOENT`，再 execve `/dyn/dhello` 触发服务替换镜像 |
| `libos/linux/dyn/libdyn.c`、`dynapp.c`、`stage5_dyn.c`、`build.py` | 两套变体动态应用/共享库源与确定性构建脚本；原生探针通过原生 `memseg_create/map/protect` 与适配层 `arch_prctl` 装载同一核心并输出见证 |
| `libos/linux/src/dynamic.rs`、`libos/linux/build.rs` | Linux 侧纯解析/白名单校验（`validate_main`、`authorize_exec`、动态白名单测试）；`linux-probe` 构建生成并嵌入六件制品 |
| `libos/linux/src/linux.rs` | 固定匿名映射路径：`MAP_FIXED|MAP_PRIVATE|MAP_ANONYMOUS` 地址/重叠/上限检查、48 项 allocation 记录、按 149 页切段建段/映射、按请求 prot 转换 `Rights`；`mprotect` 交由内核权限检查；非固定匿名映射保持 profile v1 严格行为 |
| `libos/linux/src/linux_process.rs`、`entry.rs` | `execve` 仅对 `/dyn/dhello` 校验白名单并启动冻结 guest 解释器；`DYN` 场景与 harness 装载；未列路径保持 `ENOENT` |
| `prima-runtime/src/protocol.rs` | 新增 5 字节 `SERVICE_NAME_LINUX_DYN="lxdyn"` 专用场景名 |
| `xtask/src/image.rs`、`main.rs`、`stage6.rs` | `Stage5Program::Dyn` 原生探针构建；`test-dyn` 两轮 QEMU 校验；`test-linux-dyn` 宿主同字节参考 + 两轮 QEMU Linux 差分校验 |

### 两条路径的独立证据

| 项 | Linux 人格 | Prima 原生/POSIX |
|---|---|---|
| 动态 ELF 来源 | `x86_64-linux-gnu` 目标，`-fPIC -nostdlib`，`ld.lld -pie -e entry --dynamic-linker=/lib/prima-ld.so` | `x86_64-unknown-none` 目标，同链接形状；`PRIMA_DYN_VARIANT=2` |
| 共享库 | `libdyn.so`（TLS 初值 3，magic `0x5a17`） | `libdyn.so`（TLS 初值 5，magic `0x4e17`） |
| 装载者 | `/lib/prima-ld.so` 冻结 guest 解释器，经 `execve`/Gate 替换装载 | 同核心编入 C 探针，经原生 memseg 系统调用装载 |
| 正例返回值 | 75（TLS 跨 `dyn_add` 两次调用累积 + `dyn_tag` GLOB_DAT + `dyn_magic` JUMP_SLOT） | 77（独立变体初值与参数） |
| 负例 | 未列 exec 路径 `-2`；坏/截断 ELF `1`；改 `PT_INTERP` `2`；改依赖名 `3`；改导出符号名 `4` | 同四类核心负例（独立 arena，无 Linux exec 路径） |
| 机器观察 | `DYN\|path=linux;entry=75;tls=1;neg_malformed=1;neg_interp=1;neg_dep=1;neg_symbol=1;status=0;ok=1` | `DYN\|path=native;entry=77;tls=1;neg_malformed=1;neg_interp=1;neg_dep=1;neg_symbol=1;status=0;ok=1` |
| 运行入口 | `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test-linux-dyn` | `cargo run -q -p xtask -- test-dyn` |

### 冻结制品身份（确定性构建）

| 制品 | 字节 | SHA-256 |
|---|---:|---|
| Linux 动态应用 `linux-dynapp.elf` | 2952 | `260cdee96d89d0a9d6ac999a871175f32d436687190b47cd128d404ae77a1c37` |
| Linux 共享库 `linux-libdyn.so` | 2512 | `8f700f94acaa3aeb3ae3de150d324b1d7ccd365d7fe10320146b5900da86e4a4` |
| 原生动态应用 `native-dynapp.elf` | 2968 | `6988f8f096e7db5b4a645d8d848a07ee12275292a8f5f9907ef5e58c3f3664bc` |
| 原生共享库 `native-libdyn.so` | 2512 | `f3fea015b9e2fbdba7110e0b3e3c664fc6929b5bc8928bc1786692446900c10f` |
| Linux guest 解释器 `dyn-linux-loader.elf` | 18664 | `8574552d48f678aaa976af2b6563c747819348fbcf98bcd74e58ab97fee78ad2` |
| Linux exec harness `dyn-linux-harness.elf` | 1552 | `aa30f14f06621151deea808d39fcf3cb212a39fbb9428f55cac15e33649a503d` |
| 原生 C 探针 `stage5-dyn.elf`（本机当前构建） | 91160 | `5242d0f88955a90388b3509f42f4300d142061344089e54e98a5fcfae307d2cd` |

构建脚本 `libos/linux/dyn/build.py` 只读仓库 C 源与 pinned clang/ld.lld；重复执行
产生相同字节（多次构建哈希一致）。服务/探针构建将上述制品嵌入二进制，不从宿主
`/lib` 或网络读取任何动态输入。

## 命令与结果

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test -p prima-linux --lib --features linux-probe` | PASS：23 passed / 0 failed（含新增 ELF 解析、白名单、嵌入制品校验；`PRIMA_LINUX_ELF=/usr/bin/busybox`） | host |
| `cargo test -p prima-linux --lib` | PASS：22 passed / 0 failed（默认 feature 不嵌入动态制品） | host |
| `cargo run -q -p xtask -- test-dyn` | PASS：`PASS qemu bios DYN run=1`、`run=2`；`PASS 7EDYN path=native cases=5 runs=2`（每轮含正例+四类负例，无 panic） | QEMU 默认镜像 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test-linux-dyn` | PASS：两轮 `PASS 7ELINUX round=1/2 whitelist=1 dynamic_elf=1 ldso=1 tls=1 negatives=4 host_match=1`；每轮先宿主机直接执行同一 `dyn-linux-loader.elf` 取参考，再解码 QEMU `S6WRITE` 逐字节比对；含 `S6EXIT|case=DYN;status=0` 且两轮 stdout 一致 | 宿主参考 + QEMU |
| 宿主直接执行 `dyn-linux-loader.elf` | 退出 0，stdout `DYN\|path=linux;entry=75;tls=1;neg_malformed=1;neg_interp=1;neg_dep=1;neg_symbol=1;status=0;ok=1\n` | 宿主 Linux |
| 本片触及 Rust 文件的 `rustfmt --edition 2024`（`dynamic.rs`/`entry.rs`/`stage6.rs`） | PASS；末次整仓 `cargo fmt --all --check` 被工作树中无关的未完成 `prima-user/src/iommu_probe.rs` 阻挡，未记为整仓通过 | host/静态 |
| `python3 scripts/docs.py self-test` / `build` / `check` | PASS：self-test 通过；build 生成 675 文档/6287 节（仅 7-E 提交内容，不含并行未提交的 7-F 文档）；check `PASS docs: 675 documents; catalog, IDs, topics, local links and Markdown anchors` | 文档 |

**完整 `cargo test --workspace` / `cargo xtask lint` 说明**：本片收尾时工作树中同时
存在与本片无关的未完成修改（`prima-abi/src/lib.rs` 的 `FROZEN` 数组声明长度 100
与实际 101 项不符；`prima-runtime/src/device/net.rs` 常量断言触发 clippy
`assertions_on_constants`；`prima-user/src/iommu_probe.rs` 尚未 rustfmt）。因此整仓 `cargo test --workspace`、`cargo xtask
lint` 在本次收尾中未全绿，失败点均不在本片文件或本片新增文档；`python3 scripts/docs.py check` 单独通过；
`cargo clippy -p prima-linux --all-targets -- -D warnings`、
`cargo test -p prima-linux --lib`（含/不含 `linux-probe`）与 `python3 scripts/docs.py
check` 单独通过，本片未把这些整仓命令（`cargo test --workspace` / `cargo xtask lint`）
记作 PASS。

## 失败与修复记录

1. **宿主原型阶段（实现内调试，非 QEMU 失败）**：动态重定位目标的 `r_offset`
   需要加模块装载基址；ELF64 `Elf64_Sym` 的 `st_info`/`st_shndx` 位于偏移 4/6
   （不是 32 位结构的 12/14）。修正后宿主执行正例与四类负例通过。
   合成 Rust 单元测试初版把 `PT_INTERP` 放在 0x100 与第 4 个程序头重叠，导致
   解析器按截断拒绝；将测试 ELF 的 interp/dynamic/strtab 移到程序头表之后后
   通过；真实 fixture 无此重叠。
2. **首次 Linux QEMU 运行失败（已修）**：输出
   `DYN|path=linux;entry=4294967295;tls=1;neg_malformed=1;neg_interp=1;neg_dep=0;neg_symbol=0;status=6;ok=0`，
   `status=6` 为 `DYN_ERR_MAP`。临时记录 errno 得 `-22(EINVAL)`；根因是共享核心
   先以 RW 映射 `PT_LOAD` 并复制，再 `mprotect` 为 RX，而 Linux 服务在固定 mmap
   时按请求 prot 创建的 Segment `allowed_access` 仅为 RW，内核对新增 `SegMapX`
   返回 `InvalidAccess`（errno 22）。修复为 Linux 解释器的固定 mmap 以 RWX 构造
   窗口申请，复制后立即 `mprotect` 收缩到最终 R/RX/RW（不放松内核检查、不改变
   非固定匿名映射的 W^X 拒绝）；移除临时诊断字段后两轮 Linux 差分与宿主参考
   逐字节通过。
3. **原生 QEMU 首轮即通过**：`test-dyn` 两轮输出一致；未通过修改断言或超时规避
   失败。`dynapp`/`libdyn` 变体初值与 entry 参数使 Linux=75、原生=77，防止两条
   路径互相替代。

## 限制与未覆盖

- **ABI 范围**：本片是自定义有界动态 ABI；入口 `int entry(int,char**)` 由解释器
  以普通调用执行，不构造 Linux `_start` auxv/argc/argv 栈帧；无 libc 动态装载、
  上游 musl/glibc `ld.so`、任意动态 ELF、`dlopen`/`dlsym`、懒绑定、IFUNC、符号
  版本、复制重定位、动态 TLS/`__tls_get_addr`、`DT_INIT` 全序保证或异常展开。
- **映射范围**：Linux 增量仅覆盖固定匿名映射（`MAP_FIXED|MAP_PRIVATE|
  MAP_ANONYMOUS`，无重叠、单次 ≤1024 页、无文件映射/共享映射/`mremap`）；构造
  窗口短暂 RWX，由单线程解释器立即收缩；不宣称可信并发装载或多线程窗口隔离。
- **原生路径范围**：动态装载仅在 `stage5_dyn` C 探针内验证，未接入通用
  `prima-user` 应用发现、原生 execve、`/proc`、信号、线程或恢复协议；映射使用
  原生 memseg 固定区域，段 cap 在探针生命周期内不回收（有界测试进程退出回收）。
- **隔离/配额/撤销/恢复/SMP**：白名单拒绝覆盖未列路径与坏制品；未测试动态装载
  与 7-C 配额耗尽、7-D 选择性撤销、7-G 组件透明恢复、SMP 2/4 vCPU 执行或整机
  掉电的组合；组织级独立复核未做。
- **与 7-F 边界**：不提供真实驱动/IOMMU/持久化；不改变其它子轨勾选。

## 阶段与证据影响

- 更新[阶段跟踪](../../authority/implementation-stages.md)：7-E 行链接到本报告/契约，
  证据表与验证明细新增条目；**7-E 勾选保持 `[ ]`**，当前阶段 7 仍为进行中。
- 更新[reports/README](../reports/README.md)、[specs/README](../specs/README.md)、
  [compat/README](../compat/README.md) 与架构主题路由；不改变既有 profile v1/静态
  白名单或阶段 6/7 其它范围。

## 2026-12-26 白名单第二版与动态应用恢复

本节补充首版，制品以[第二版台账](../compat/2026-12-22-stage7-7e-dynamic-whitelist.md)
为准。原生和 Linux 的基础应用与库字节不变。先前实现的地址检查仅比较预留区上界，
可能把模块间空洞当成有效数据，且局部符号筛选与契约不符。共享核心现在按最多 8 个
实际加载段核查读取、重定位写入和初始化入口，核对动态表、TLS 模板与文件偏移，
限制全局或弱定义，拒绝缺失的弱 TLS。主程序仅绑定一个直接依赖，库没有传递依赖。
旧实现将第一个依赖放到主程序后 32 MiB，本次恢复契约的 16 MiB 间距。
Linux 预检拒绝歧义程序头、不可执行入口、可写代码和越出声明字符串表的依赖。

- 两条路径保留 4 类负例。最后一次符号绑定失败后用原制品在独立基址重试，
  核对新 TLS 得到的 75 / 77 与返回时原 FS。Linux 失败区域在退出时回收，不能无限重试。原生路径在确认 FS 已恢复后逐次回收。
- 受信任原生变体 3 在第一次共享库调用得到 70 后进入既有管理器恢复流程，
  恢复期间保存应用 FS 并使用适配器 TCB。重连、文件读回及管理器换代成功后，
  同一动态入口继续调用共享库，第二次返回 7，最终核验 77、导出数据、magic 与 FS。
  `manager_restart_dynamic_tls` 替代原静态用例，保留监督者、任务数及跨轮断言。
- Linux 仅测试装载失败后的恢复。没有验证 Linux 服务或驱动崩溃对动态客户端透明，
  也未覆盖任意外来 ELF、通用 exec、SMP 并行装载、动态 TLS 或上游 ld.so。
  组织级独立复核仍待完成。

测试从仓库根目录运行，工具路径优先使用 `/usr/lib/llvm-18/bin`。开发期间一次
`test-dyn` 因镜像锁占用未启动，另一次在应用启动前 30 秒超时，均保留原门限。

原生新增重试首次得到 `retry=0`，同时观察 `segment_slots=64;segment_limit=64`。
此前所有映射和能力都持有到进程退出。现以两个模块各最多八个加载段加一个 TLS 区
记录本次所有权，确认 FS 恢复后逆序执行 unmap、destroy、cap_drop，正常返回与部分
失败走同一路径。管理器重启期间保持映射，入口返回后才清理。未扩容或放宽断言。

第二版本机构建使用 `python3 libos/linux/dyn/build.py --out target/7ef/fixtures` 与
下表的原生镜像命令。Linux 解释器 20944 B，SHA-256
`c971983eb3ebe379a11d3dcde575ae653f342a40c59008f86cc1ac605d940d86`；
原生探针 93936 B，`78191f053d43df98d8a4808de4b1a73f8df389f9ff6b3a4e90697ddaba009233`；
恢复应用 2984 B，`3ebc03a8b84ec9c5e5210d4edaf5649a9ba2b1139910305ef2d2b18db10b113c`。

| 本轮命令 | 结果 |
|---|---|
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo test -p prima-linux --lib --features linux-probe` | 退出 0，24 项通过 |
| `cargo run -q -p xtask -- test-dyn` | 退出 0，原容量两轮各 6 项，`entry=77`、`retry=1` |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test-linux-dyn` | 退出 0，两轮 `entry=75`、`retry=1`、`host_match=1` |
| `cargo run -q -p xtask --features manager-recovery -- test-manager-recovery` | 退出 0，两轮各 15 项，`manager=8->10 supervisor=5` |

原生回收修改后首次管理器复测在 `replay` 后、进入动态用例前达到 30 秒超时。
原命令单独重跑两轮成功，未更改超时或降低断言。未据此排除宿主负载下的超时风险。
