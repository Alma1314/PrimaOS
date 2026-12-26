---
id: spec-stage7-7e-dynamic-linking-contract
kind: specification
authority: scoped-design-contract
status: implemented-with-limits
lifecycle: current
updated: 2026-12-26
---

# 阶段 7 子轨 7-E：双 personality 有界动态链接契约

## 范围与效力

本文件冻结 7-E 的首个可复核有界切片：Linux 人格运行未修改的动态 ELF
（`ET_DYN`、真实 `PT_INTERP`/`PT_DYNAMIC`/`DT_NEEDED`、GOT/PLT 与 TLS 重定位），
Prima 原生/POSIX 人格运行同源的动态 ELF 与共享库。两条路径分别登记解释器、
共享库与应用制品白名单，具有独立固定装载区域、独立错误码与正反例，并保留既有
静态回归与 manifest。

上位为[阶段 7 范围裁决](2026-10-31-stage7-scope-decisions.md)（S7-SCOPE-03/08、
7-E 行）、[D11/D12/D16 裁决](2026-10-28-stage6-7-release-decisions.md)、
[原生 Linux 扩展路线](2026-12-01-native-linux-libos-expansion.md)与
[Linux profile v1](../compat/stage6-linux-profile-v1.md)的已冻结范围。本契约**不**
扩张为任意 glibc/musl 动态程序兼容，不替代 7-F/7-G，也不勾选 7-E；当前状态与
独立复核只查[阶段跟踪](../../authority/implementation-stages.md)。范围化实跑证据见
[报告](../reports/2026-12-22-7e-dynamic-linking-completion.md)，白名单清单见
[动态白名单台账](../compat/2026-12-22-stage7-7e-dynamic-whitelist.md)。

## 动态 ELF 与解释器契约

两条路径复用同一 freestanding ELF64 核心（`libos/linux/dyn/dyn_core.c`），只由
平台层提供固定匿名映射、页保护与 TLS 基址原语。冻结语义：

1. **ELF 形状**：ELF64 小端、x86_64、`ET_DYN` 可执行文件（`e_entry != 0` 且落在可执行段的文件字节范围内）；
   最多 8 个 `PT_LOAD` 段（每段 ≤16 MiB、映射区域 <128 MiB）、段页不重叠、文件范围
   在制品内；拒绝同时要求 `PF_W|PF_X` 的段；`PT_INTERP` 字节必须精确等于
   `/lib/prima-ld.so\0`。
2. **依赖白名单**：主程序只允许一条 `DT_NEEDED=libdyn.so`；库不得再声明
   `PT_INTERP` 或依赖。此处按冻结台账收窄，内部模块数组上限 4 不代表支持传递依赖。
   缺失、越白名单或名字不匹配均在任何入口代码执行前失败。
3. **符号与重定位**：按“主程序优先、随后依赖表顺序”的全局符号作用域做线性
   `DT_STRTAB`/`DT_SYMTAB` 查找（仅全局/弱定义，本地符号不可导出）；支持
   `R_X86_64_RELATIVE`、`R_X86_64_64`、`R_X86_64_GLOB_DAT`、
   `R_X86_64_JUMP_SLOT`、`R_X86_64_TPOFF64`、`R_X86_64_TPOFF32`；弱未定义符号在
   非 TLS 引用上解析为 0。**同步急切绑定**：不存在懒绑定、符号插入优先级、
   版本化符号、IFUNC、复制重定位或 `dlopen`。
4. **TLS**：按依赖顺序为所有带 `PT_TLS` 的模块排布 x86_64 variant II 静态块，
   复制 `p_filesz` 初始化映像并清零 `p_memsz` 尾部，向 TCB 自指针写入 `%fs:0`；
   装载器保存旧 `%fs`，在入口执行前切换到新 `tp`，入口返回后恢复旧 `%fs`。
   仅覆盖 initial-exec 模型与 ≤1 页总 TLS；无动态 TLS/DTPMOD/DTPOFF。
5. **入口与完成点**：重定位及简单 `DT_INIT_ARRAY`/`DT_INIT` 后调用
   `int entry(int argc, char **argv)`；返回值写入结果槽。装载失败返回下列确定性
   错误码且不执行任何程序入口：`1=ELF`、`2=PT_INTERP`、`3=依赖/白名单`、
   `4=未定义符号`、`5=不支持/越界重定位`、`6=映射或保护失败`、`7=TLS`、
   `8=固定区域/参数非法`、`9=init 表失败`。
6. **独立区域**：每次 `dyn_run` 使用独立固定 arena：主程序 `main_base`、依赖
   `main_base+16 MiB` 起、TLS `main_base-16 MiB`；正例与各反例使用不同基址且不
   复用旧映射。固定区域仅在当前单线程装载上下文内用于构造，不提供并发装载或
   任意进程地址空间布局承诺。

## Linux 人格路径

- **服务侧白名单与 exec**：`prima-linux` 仅允许 `execve` 路径 `/dyn/dhello`
  （`dynamic::authorize_exec`）；其他路径（含 `/dyn/unlisted`）保持 `ENOENT`。
  对白名单元数据调用宿主可测的 `dynamic::validate_main`，校验 ELF 头、
  `PT_INTERP` 精确路径、`PT_DYNAMIC` 边界与 `DT_NEEDED` 白名单；任一不符返回
  `ENOEXEC(-8)` 或对应拒绝，不启动解释器。
- **解释器装载**：服务把冻结的 `dyn-linux-loader.elf` 作为 guest 静态镜像交给
  `gate_exec_image`；该镜像只使用标准 x86_64 Linux syscall（`mmap` fixed、
  `mprotect`、`arch_prctl`、`write`、`exit_group`）完成上述动态装载。实际入口
  由 guest 侧小型 harness 先尝试 `execve("/dyn/unlisted")` 断言返回 `-ENOENT`，
  再 `execve("/dyn/dhello")` 触发镜像替换；因此白名单拒绝与成功装载都经过真实
  execve/Gate 路径。
- **内存语义增量**：在 `libos/linux/src/linux.rs` 新增仅对 `MAP_FIXED` 匿名映射
  开放的固定发射路径：地址/长度页对齐与重叠检查、总计 ≤1024 页/次、48 项
  allocation 记录、按 149 页切段创建 Segment；映射权限按请求 `PROT_*` 转换为
  `Rights`（`R=2/W=4/X=8`）并在内核检查下建段/映射，固定映射的构造窗口允许
  `RWX` 并在复制后立即 `mprotect` 收缩到最终 `R/RX/RW`。非 `MAP_FIXED` 匿名映射
  保持 profile v1 严格语义（仅无提示地址、拒绝 `PROT_EXEC`）；因此既有静态行为
  不被静默扩大，新能力只在显式固定映射与 7-E 白名单路径出现。
- **审计/边界**：所有 `mmap`/`mprotect`/`munmap` 仍经 Gate 进入 Linux 前端并
  落到内核 `memseg_*` 授权与审计；不新增内核 personality 名称、syscall 号或
  Linux 专属对象的 Kernal 语义。

## Prima 原生/POSIX 路径

- 以既有 C 探针通道编译 `libos/linux/dyn/stage5_dyn.c` 与共享核心；它不依赖
  Linux 前端，直接使用原生 `SYS_MEMSEG_CREATE(13)`/`SYS_MEMSEG_MAP(14)`/
  `SYS_MEMSEG_PROTECT(41)` 把各段映射进本 Task，创建时授权 `{R,W,X}`、先以
  `{R,W}` 映射并复制，再收缩为最终页权限；TLS 基址经适配层 `arch_prctl`
  包装的原生 `SYS_TASK_SET_FS_BASE(38)` 设置与恢复。
- 原生制品由独立 `PRIMA_DYN_VARIANT=2` 源构建（初始 TLS=5、magic=`0x4e17`），
  与 Linux 变体（TLS=3、magic=`0x5a17`）形成不同哈希与不同可观察返回值
  （原生正例 77、Linux 正例 75），防止两条路径互相顶替。
- 输出/退出复用既有 C 探针 stdout 与 `STAGE5_C_PROBE_TAG` 生命周期，不新增服务
  角色或内核接口；正反例在单一探针内依次执行，反例使用独立 arena。

## 冻结白名单与身份

完整哈希、路径、许可与构建输入见[白名单台账](../compat/2026-12-22-stage7-7e-dynamic-whitelist.md)。
构建脚本 `libos/linux/dyn/build.py` 只读取仓库源文件与 pinned clang/ld.lld，生成
确定性 ELF 与 C 头；服务编译时嵌入六件制品（Linux 解释器/harness/应用/共享库、
原生应用/共享库），不读取宿主 libc、网络或产物目录中的可变输入。

## 验证入口

```sh
cargo test -p prima-linux --lib --features linux-probe
cargo run -q -p xtask -- test-dyn
cargo run -q -p xtask --features manager-recovery -- test-manager-recovery
PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test-linux-dyn
```

`test-dyn` 运行两轮原生 QEMU 探针；`test-linux-dyn` 先在宿主执行与 guest 完全
同一字节的解释器作为参考，再在 QEMU 中两轮运行 Linux 解释器并逐字节比较 stdout。
两者都保留反例（坏 ELF、错误解释器路径/坏 interp、缺失/越白名单依赖、未定义
符号/被改写的导出名）与 panic/退出码校验；不扩大超时或放宽断言。

## 2026-12-26 补充验证

- 动态表和 TLS 初值须与映射的文件区间一致。元数据读取、重定位写入、初始化函数
  分别要求所属模块的可读、可写、可执行段。单凭地址位于预留区内不能授权访问。
- 符号绑定失败后，两条路径用原白名单在独立基址 `0x64000000` 再装载一次。
  必须核对新 TLS 初值产生的返回值和调用者 FS。Linux 失败映射保留至进程退出。原生路径在确认 FS 恢复后逆序解除映射、销毁段和释放能力；未清理完不准再装载。
- 仅管理器恢复与 Store 五窗口镜像允许变体 3，链接原生变体 2 的库。受信任探针通过 `argv[1]` 私有槽
  传入适配器回调，回调期间切换回 musl 的 FS，恢复后切回共享库 TLS。该槽不对外部
  ELF 开放，不属于通用 POSIX 参数约定。管理器变化、重连与文件读回沿用 7-G 的断言。

## 已知限制

- 不是上游 musl/glibc 动态链接器移植：解释器与共享库是 7-E 冻结的极小 ABI 制品，
  入口采用 `int entry(int,char**)` 而非常规 `_start` auxv/libc 启动；不支持任意
  未知动态程序、libc `ld.so`、程序解释器 (`PT_INTERP` 指向外部文件)、`dlopen`、
  懒绑定、IFUNC、符号版本、复制重定位、动态 TLS、构造顺序泛化或 `argc/argv`
  auxv 完整 ABI。
- Linux 固定映射只在 `MAP_FIXED|MAP_PRIVATE|MAP_ANONYMOUS` 且无重叠时开放；无
  文件映射、`MAP_SHARED`、`mremap`、写时复制快照或动态装载文件系统路径。
- 原生/POSIX 动态路径只经专用 C 探针验收，尚未接入默认 `prima-user` 服务/应用
  发现、`/proc`、信号/多线程入口或通用原生 exec；配额/撤销/恢复与 SMP 并发下
  的代码页一致性未作为本片证据。
- 组织级独立复核、完整应用/Shell 白名单、上游动态工具链与 7-F/7-G/7-H 义务
  仍未满足；7-E 勾选保持 `[ ]`。
