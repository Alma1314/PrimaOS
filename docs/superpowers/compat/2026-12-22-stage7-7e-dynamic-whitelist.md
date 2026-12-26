---
id: compat-stage7-7e-dynamic-whitelist
kind: compatibility
authority: frozen-bounded-artifact-whitelist
status: implemented-with-limits
lifecycle: current
updated: 2026-12-26
---

# 7-E 双 personality 动态链接冻结白名单（有界）

本台账登记 7-E 首个有界动态链接切片的解释器、依赖库与应用制品身份。契约见
[7-E 动态链接契约](../specs/2026-12-22-stage7-7e-dynamic-linking-contract.md)，
证据见[完成报告](../reports/2026-12-22-7e-dynamic-linking-completion.md)。
**白名单外程序不支持；本表不扩张 Linux profile v1 的静态范围，也不声称任意
glibc/musl 动态程序、Shell/工具链或 7-F/7-G 能力。**

## Linux 人格白名单

| 角色 | 路径/身份 | 制品来源 | 字节与 SHA-256 |
|---|---|---|---|
| 解释器 | `/lib/prima-ld.so`（宿主 guest 镜像实际作为 `dyn-linux-loader.elf` 装载） | `libos/linux/dyn/dyn_loader.c` + `dyn_core.c`，`clang --target=x86_64-unknown-none -nostdlib -static -no-pie` | 20944 B；`c971983eb3ebe379a11d3dcde575ae653f342a40c59008f86cc1ac605d940d86` |
| exec harness | 仅测试驱动，不是 guest 可见白名单路径 | `libos/linux/dyn/dyn_harness.c` | 1552 B；`aa30f14f06621151deea808d39fcf3cb212a39fbb9428f55cac15e33649a503d` |
| 动态应用 | `/dyn/dhello` | `libos/linux/dyn/dynapp.c`，`clang --target=x86_64-linux-gnu -fPIC -nostdlib`，`ld.lld -pie -e entry --dynamic-linker=/lib/prima-ld.so`，变体 1 | 2952 B；`260cdee96d89d0a9d6ac999a871175f32d436687190b47cd128d404ae77a1c37` |
| 共享库 | DT_NEEDED `libdyn.so`（不得自身带 `PT_INTERP`） | `libos/linux/dyn/libdyn.c`，`ld.lld -shared -soname libdyn.so --hash-style=both`，变体 1 | 2512 B；`8f700f94acaa3aeb3ae3de150d324b1d7ccd365d7fe10320146b5900da86e4a4` |

- **动态 ELF 约束**：ELF64 LE x86_64、`ET_DYN`、`PT_INTERP` 精确为
  `/lib/prima-ld.so\0`、唯一 `DT_NEEDED=libdyn.so`、无 `W|X` 段。
- **正例判据**：`DYN|path=linux;entry=75;tls=1;neg_malformed=1;neg_interp=1;neg_dep=1;neg_symbol=1;retry=1;status=0;ok=1\n`。
- **反例/拒绝**：未列路径 `/dyn/unlisted` 经真实 `execve` 返回 `ENOENT(-2)`；
  坏 ELF/截断返回 `DYN_ERR_ELF=1`；`PT_INTERP` 被改返回 `2`；依赖被改返回 `3`；
  导出符号被改返回 `4`；这些路径均不执行动态入口。
- **冻结源码身份**：`libos/linux/dyn/{dyn_core.h,dyn_core.c,libdyn.c,dynapp.c,
  dyn_loader.c,dyn_harness.c}` 与 `build.py`；运行时不读取宿主 `/lib`、`ld.so`
  或网络输入。

## Prima 原生/POSIX 白名单

| 角色 | 路径/身份 | 制品来源 | 字节与 SHA-256 |
|---|---|---|---|
| 解释器/核心 | 编译进探针的同一 `dyn_core.c`；原生契约解释器路径仍为 `/lib/prima-ld.so` | `stage5_dyn.c` + `dyn_core.c`，C 探针通道（static musl + Prima adapter） | 93936 B 探针（stage5-dyn.elf）；`78191f053d43df98d8a4808de4b1a73f8df389f9ff6b3a4e90697ddaba009233`（本机当前构建） |
| 动态应用 | 嵌入探针的 `dynapp`（`PRIMA_DYN_VARIANT=2`） | `clang --target=x86_64-unknown-none -fPIC -nostdlib`，`ld.lld -pie -e entry --dynamic-linker=/lib/prima-ld.so` | 2968 B；`6988f8f096e7db5b4a645d8d848a07ee12275292a8f5f9907ef5e58c3f3664bc` |
| 共享库 | `libdyn.so`（变体 2，初始 TLS=5、magic=`0x4e17`） | 同上 `ld.lld -shared -soname libdyn.so --hash-style=both` | 2512 B；`f3fea015b9e2fbdba7110e0b3e3c664fc6929b5bc8928bc1786692446900c10f` |

- **正例判据**：`DYN|path=native;entry=77;tls=1;neg_malformed=1;neg_interp=1;neg_dep=1;neg_symbol=1;retry=1;status=0;ok=1\n`。
- **反例**：与 Linux 同一组坏 ELF/坏解释器/缺失依赖/未定义符号，且使用独立固定
  arena 与独立返回码；不受支持的原生动态入口不会执行。
- **白名单边界**：原生路径无 VFS 文件查找或通用服务发现；只验证探针嵌入的冻结
  制品及其内嵌依赖表。静态 phase 5/6 白名单与 profile v2 条目保持不变。

## 2026-12-26 白名单第二版

`test-manager-recovery` 额外嵌入 `recovery-dynapp.elf`（变体 3，2984 B，
SHA-256 `3ebc03a8b84ec9c5e5210d4edaf5649a9ba2b1139910305ef2d2b18db10b113c`），
仅绑定上述原生库。它在两次 TLS 累加间调用受信任恢复回调。Linux 可执行路径与原
两对应用和库的哈希保持不变。新版解释器检查段权限与文件偏移，并在负例后要求
`retry=1`。首版哈希及判据留在原报告。

## 维护规则

解释器/库/应用字节、依赖名、解释器路径、入口 ABI 或固定区域任一变更，视为
新白名单版本：必须更新源码与 `build.py`、重算本表与完成报告哈希、重跑
`cargo test -p prima-linux --lib --features linux-probe`、`test-dyn` 与
`test-linux-dyn`，并在报告中说明影响。既有限制与未勾选状态不因本表存在而改变。
