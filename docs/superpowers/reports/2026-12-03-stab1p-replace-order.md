---
id: report-stab1p-replace-order
kind: report
authority: scoped-host-and-qemu-regression
status: verified-scoped
lifecycle: current
updated: 2026-12-03
---

# STAB-1p：叶替换与目标集之间的并发激活

## 结论与范围

STAB-1 的第十六片：把“先替换叶、后取目标集”的顺序从论证变成受控反例。

- 输出 COW 换叶后，`shootdown_range` 先走查目标集，再发布确认。探针在
  “目标集已取、确认未发”处开窗：此时才激活该根的 CPU 不在目标集内，必须
  靠激活自身的装填语义看到替换后的新叶，而不是依赖远程失效。
- AP 在窗口内离开根（不在目标集）、激活、读取：读到新帧内容；
  `prepare_task_output` 返回并写入区分值后，AP 仍以新翻译读到该值。
- 把 `prepare_user_write` 的失效调用临时移到写叶之前（模拟“先发布后写叶”），
  同一矩阵以 `SMP|FAIL|shootdown-replace-stale` 失败；恢复后四轮全过。

## 缺口来源与反例设计

1e/1l 保留的缺口是：映射、保护与 COW 改叶没有 `MutationGuard`，依赖
“替换后激活必见新叶”。该论证此前没有并发激活反例。

矩阵把窗口放在**目标集走查之后**，覆盖论证最薄弱的一点：后激活的 CPU 不会
被列入目标集。正确顺序下窗口开在叶替换之后，`activate_current` 的 CR3 装载与
屏障保证激活方读取新叶；若实现把目标集/发布提前到写叶之前，窗口就会开在旧叶
上，激活方缓存旧帧，随后写叶也不会再覆盖它。

## 基线与输入

- 代码基线：`c234139`（STAB-1o）。
- 上位：[STAB-1 路线](../plans/2026-12-01-usable-system-roadmap.md)、
  [1e 激活窗口](2026-12-02-stab1e-activation-window.md)、
  [1l 输出 COW 远程失效](2026-12-03-stab1l-output-cow-shootdown.md)。

## 实现内容

| 路径 | 内容 |
|---|---|
| `kernel/src/tlb.rs` | 探针窗口：`shootdown_range` 在 `targets_range` 之后、`issue` 之前等待全部 AP 激活（`probe_arm_replace`/`probe_replace_*`）；仅 `shootdown-probe` 编译 |
| `kernel/src/shootdown_probe.rs` | 新阶段：输出叶改 COW 只读、AP 离开根、窗口内激活并读取、操作后读区分值；`AP_REPLACE_LEFT/WINDOW/RESULT`；见证 `replace_order` |
| `kernel/src/protocol.rs`、`xtask/src/protocol.rs`、`xtask/src/qemu.rs` | `SMP|shootdown=` 行新增 `replace_order`，校验等于 AP 数 |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS | host |
| `cargo test -p xtask` | PASS：235 | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机、零 `unsafe`、S6-X3 | host + 构建 |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：`-smp 2/4` 各两轮，`replace_order=1/3` | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features tlb-probe -- test-tlb` | PASS | QEMU BIOS |
| `cargo run -q -p xtask -- test-net` | PASS：双轮 | QEMU BIOS，默认镜像 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test` | PASS：`full BIOS suite: 36 programs, 72 runs`、`stage1 boot slice` | QEMU BIOS，完整套件 |

本机 `/usr/bin/busybox` 为 v1.36.1 静态 ELF，`sha256=dbac288c…6ac14`，与
[D12 冻结值](../compat/stage6-static-whitelist.md)一致；此前切片仅未设置
`PRIMA_LINUX_ELF`，本轮补齐输入后完整 72 轮在本地通过。

反例敏感性：临时把 `prepare_user_write` 的 `invalidate` 调用移到
`write_raw` 之前后，矩阵以
`SMP|FAIL|shootdown-replace-stale` 失败；恢复写叶在前后四轮全过。

## 失败、反例与限制

1. **代表路径是映射替换**：反例走真实 `prepare_task_output` 的 COW 换叶
   （帧替换）。`memseg_map` 的写叶-取目标集顺序在同一个 `shootdown_range`
   入口上，但新映射没有旧翻译可陈旧，未单独构造反例。
2. **保护只有权限变化**：`memseg_protect`/`vspace_access_enable` 改的是
   可写/可执行/隐藏位，没有非故障的取值可观察；陈旧翻译的后果是 #PF 而非
   读回旧值，未在探针内注入用户态故障。顺序契约由共享的
   `shootdown_range` 入口覆盖。
3. **窗口是受控停顿**：只在 `shootdown-probe` 镜像内武装一次；普通镜像与
   其它探针不编译该钩子。
4. **`-smp 4` 只有 CPU0/CPU1 承载本阶段**；同一基线的完整 72 轮已单独通过。
5. **管理放置仍限制用户可达性**：同一 root 的跨 CPU 成员仍由探针构造。

## 阶段/profile 影响与后继

不勾选 7-B 或任何阶段退出条件；不改变 profile、默认事件与默认 `-smp 1`。
后继：管理放置允许跨 CPU 共享 root 后，用用户可达路径重测；P5-3c 统一期限
时间域与 AP 预抢占仍属 P5 的独立工作，不在 STAB-1 已登记切片内。当前结论以
[阶段跟踪](../../authority/implementation-stages.md)为准。
