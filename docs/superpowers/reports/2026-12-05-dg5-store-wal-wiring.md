---
id: report-dg5-store-wal-wiring
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-05
---

# DG-5-2d-3g：Store WAL 双槽接线与重连续发水位（host/隔离）

## 结论与范围

把 [确认水位持久化 + 原子段切换](../specs/2026-12-05-dg5-wal-ack-switch.md) 接入
Store 服务（[scoped 契约](../specs/2026-12-05-dg5-store-wal-wiring.md)）：

- Store 26 页段改为“staging + 32 B PWSW 控制块（两银行） + 两个 40960 B WAL 槽”。
- 段初始化按控制块选择活动槽；控制块为双银行，发布撕裂时回到上一已提交槽，
  无可读银行或指向空槽时 fail-closed；实例代次跨重开严格单调。
- 恢复批接近满或遇 `Request(Wal(Full))` 时，压实到非活动槽、原子发布并切换；
  同一序号重试一次（仅执行前失败，请求页未变）。
- `OPEN_RECOVERY` 的 ACK 位 16..47 返回续发水位；无 WAL 返回 `ENOSYS`。
- 新增 host 端到端用例：重连回复携带持久水位、切换后从水位续发、旧序号
  `Retired`/`NotFound`。

本片**未接线监督者/跨进程重启/断电**；QEMU 由 lead 执行，且新探针用例需要
非 owned 文件的配合（见下）。DG-5 不关闭、7-G 不勾选。

## 验证上下文

### A. 干净基线隔离（recovery 证据）

`/tmp/dg5-wal-verify` = `git archive 8168ce4` + 仅下表 recovery/test overlay。

| 文件 | SHA-256 |
|---|---|
| `prima-runtime/src/recovery.rs` | `da72bc8ba4435ef41044a397950dcf461759af624d156f24c5262e6750366178` |
| `prima-runtime/src/recovery/requests.rs` | `09b7eb952e3163a59d4270f77c843161869a1dfb1d43f7ff9195eebb8d488711` |
| `prima-runtime/src/recovery/client.rs` | `6c3b54a7b2c81ca60e8b7a561d87ca428b3b59db3bdb9c7534e1a0c1f221bc60` |
| `prima-runtime/src/recovery/switch.rs` | `0b00d54e1c7fc16b191bb307233d5d78680b528d84d3f3d50f7d562e56c2051b` |
| `prima-runtime/src/recovery/batch.rs` | `fd35dcb3c62f4f008eaba5d385b2c2950ce422191c3a5bbdfcb14ec30bd4ffe5` |
| `prima-runtime/tests/dg5_crash_window.rs` | `1a51233ce84d328769e491a88700ad9acb923aae879be0d5d73fea0eefb4cf71` |

### B. 集成快照（service 编译证据）

`service.rs` 依赖 DG-4 的 `vfs::NodeId` 宽化，无法在 `8168ce4` 上单独编译。故
另取共享工作树快照 `/tmp/dg5-w2-verify`（`rsync` 排除 `target/.git/.lake`，含当时
其他成员在途改动）+ 仅下表 owned overlay，`CARGO_TARGET_DIR=/tmp/dg5-w2-target`。
| 文件 | SHA-256 |
|---|---|
| `prima-user/src/service.rs` | `21d1fa360cb6fcf06254383fee9e99efd51c4816ba3cc4ad693a9e59f6581ea5` |
| `libos/linux/c/stage5_async.c` | `4a16f5c4b00e23b9ad259dab265c1bb085d53587da4482b5eafe799c17c14c19` |
| `libos/linux/c/prima_async_probe.h` | `17069a6045ce871217a5e32e4217b7b8b1a48c2a8403da62ec6250521e3b45df` |

`prima-user/src/store.rs` 无需改动（仍只调用 `service::run`）。

## 实现

| 路径 | 内容 |
|---|---|
| `recovery/client.rs` | `OPEN_WATERMARK_SHIFT/MASK`、`encode_open_watermark`/`decode_open_watermark` |
| `recovery.rs` | 导出上述与切换银行常量；`WalWriter::capacity()` |
| `recovery/requests.rs` | `RequestLog::capacity()`；`open` 发布 `max(请求值, 上一实例+1)`，**绝不复用 epoch** |
| `recovery/switch.rs` | 双 16 B 银行（共 32 B）控制块：发布只写非最新银行，`active/previous/generation` + CRC；读取取最新有效银行；非零无可读银行 fail-closed；`generation` 严格递增 |
| `recovery/batch.rs` | 同实例重复测试改用 `attach`（不发布新 epoch），使 `Duplicate` 与 `StaleHandle` 语义分别有正例 |
| `prima-user/src/service.rs` | 双槽布局常量与编译期断言；`wal_region(slot)`、`switch_control()`；`store_wal_open` 用 `choose_active` 选槽（Torn→无 WAL）；`compact_store_wal`（Torn 不压实）；`recovery_wal_full`；`async_drain` 近满预压实与 `Request(Wal(Full))` 重试一次；`OPEN_RECOVERY` 回复水位/无 WAL `ENOSYS`；运行环持有 `wal_slot` |
| `tests/dg5_crash_window.rs` | 新增重连水位/切换续发/代次回退/双银行撕裂回退/双银行 fail-closed/同启动重启 epoch（共 19 项） |
| `libos/linux/c/prima_async_probe.h`、`stage5_async.c` | 新增 `recovery_reconnect` opt-in 用例与 `prima_async_probe_recovery_page_at`；既有用例与默认镜像不变 |

### 最终独立复核修复（阻断项）

1. **撕裂恒回槽 0（Blocker）**：控制块改为两个 16 B 银行；发布只写非最新银行，
   最新银行保留到新银行完整写入。第二次压实目标为槽 0 时，若新银行撕裂，读者
   回到上一已提交银行（槽 1，保留较新 `Ack` 水位），不再打开半写/空槽 0；两个
   银行都不可读时 fail-closed。负例：
   `torn_newest_bank_falls_back_to_previous_committed_segment`（含双银行撕裂
   `choose_active == None` 与 `attach_active` 报错）。
2. **实例 epoch 复用（Major）**：`RequestLog::open` 发布
   `max(请求值, WAL 最大 Instance + 1)`，同启动内服务重启即使挂载计数器又从 1 起，
   WAL 也不再复用 epoch。负例：
   `same_boot_restart_derives_next_epoch_and_stalehandles_old_open`（`open(..., 1)`
   后 `instance_epoch == 2`，旧 OPEN 返回 `StaleHandle` 而非 `Duplicate`）；
   `reopen_never_reuses_a_published_instance_epoch`（单元）。
3. **证据边界**：`recovery_reconnect` 只证明活动服务进程内的控制面（CONFIRM 退休、
   会话重连不复用、续发），**不重读 WAL**（`store_wal_open` 仅在挂载时运行）。
   “未持久确认会回 COMPLETE”的旧表述已收回；WAL 持久性由 host `attach/open` 与
   同启动重启 epoch 负例证明。

关键语义：确认仍“先落段后改内存”；压实保留结果原代次与确认水位；切换只在目标
段完整并重扫后发布；控制块有效但目标打不开时 fail-closed，不静默回退旧槽。

## QEMU 探针（已落地，未运行）

新增 V5 opt-in 用例 `recovery_reconnect`（`libos/linux/c/prima_async_probe.h` +
`libos/linux/c/stage5_async.c`），验证**活动服务进程内**的确认与重连续发。使用
**专用序号块 client_seq 3/4**（ordinal 2/3），避开前面 `recovery` 用例已完成的 seq 1：

1. 打开恢复会话，`seq 3`（ordinal 2）独占创建 `/tmp/recconn`；
2. 在同一活动会话上发 `ASYNC_CONFIRM`，`watermark=4`（期望 ACK 0）；
3. 关闭并以新 generation、同 Task cookie 重开恢复会话（会话级，非服务重启）；
4. `QUERY seq 3` 期望 `NOT_FOUND`（CONFIRM 已在活动请求表中退休该序号）；
5. 续发：`seq 4` 是 ordinal 3，故 tail=4；ordinal 0/1 是空页，被协议验证判为
   invalid、在任何副作用前拒绝，ordinal 3 携带真实独占创建 `/tmp/recconn2`。

**为什么不是 ordinal 100/101**：bulk 窗口只有 `CREDITS=4` 页且重开后 `head=0`；
`tail-head > 4` 会被发布为 `EAGAIN`，而 ordinal ≥ 4 会与更早的 ordinal 共用页
（`ordinal % 4`），更早的批先执行并覆写该页，目标批随后读到被破坏的请求页。
因此专用块必须落在首个信用窗口内；2/3 是既空闲又安全的两个槽。

实现要点：新增 `prima_async_probe_recovery_page_at(ordinal, path, len)`（按 ordinal
写 `ordinal+1` 作为 client_seq），既有 `prima_async_probe_recovery` 与其
`recovery`/`recovery_controls` 用例未改；`stage5_async.c` 仅新增 extern 与一条 CASE，
位于 `recovery_controls` 之后、`close` 之前。默认镜像不定义 `PRIMA_ASYNC_PROBE`，
不编译该用例。

### 首轮 QEMU 观察与修正

lead 首轮 `test-async`：既有 12 用例全过；初版 `recovery_reconnect` 为 status=5
（seq1 完成页 +56 非 0）。原因是初版复用 seq 1，而前序 `recovery` 已完成同一
`(Task cookie, seq 1)`；新用例以不同 path 重放命中 `Conflict`，失败页非 0。改用
专用 seq 3/4 后此冲突消除。该修正仅改 owned C 探针；脚本、既有用例与默认行未动。

### 未完成的 QEMU 断言

- **未运行 QEMU/test-async**；`recovery_reconnect` 已就绪，断言由 lead 在冻结窗口跑：
  `S9ASYNC|case=recovery_reconnect;status=0` 且 `S9ASYNCDONE|fail=0`，两轮 case 流一致。
- 未新增 `recovery_switch`（容量触发压实）用例；压实/切换仍只有 host 证据。
- 既有 `recovery`/`recovery_controls` 预期不变（未验证，仅推理）：普通路径不写 WAL；
  CONFIRM 在会话准入失败前不访问 WAL；`OPEN_RECOVERY` 新增高位被既有
  `raw & 0xff` / `(raw>>8)&0xff` 解析忽略。
- 默认 36 程序/72 轮与 WAL 布局变更后的事件一致性未验证。

### xtask / Cargo / initgen 接线建议

- **xtask（lead 改）**：在 `xtask/src/main.rs` 的 `test_async_slice` 常量 `CASES`
  （第 559–571 行）中，于第 569 行 `"S9ASYNC|case=recovery_controls;status=0",`
  之后、第 570 行 `"S9ASYNC|case=close;status=0",` 之前插入一行：
  `        "S9ASYNC|case=recovery_reconnect;status=0",`
  该列表按 `contains` 断言并跨两轮比较 case 流，无需其它计数修改。
- **Cargo**：本片无新依赖、无 `Cargo.toml/lock` 改动；三个服务 bin 仍共享
  `service.rs`，无需新增 target。
- **initgen**：Store 仍为 26 页段；WAL 由单个 81920 B 改为两个 40960 B 槽，属段内
  偏移变化，`memseg_create(26)`/映射页数不变，ELF/页预算不变，initgen 无需改动。

## 命令与结果

### A. 干净基线（`8168ce4` + recovery overlay）

| 命令 | 结果 |
|---|---|
| `CARGO_NET_OFFLINE=true cargo test -p prima-runtime` | PASS：lib 137、`dg5_crash_window` 19；exit 0 |
| `cargo clippy -p prima-runtime --all-targets -- -D warnings` | PASS，exit 0 |
| `cargo fmt --all -- --check` | PASS，exit 0 |

### B. 集成快照（共享树 + owned overlay）

| 命令 | 结果 |
|---|---|
| `cargo check -p prima-user` | PASS，exit 0（含 `prima-store`/`prima-log`/`prima-ns` bins） |
| `cargo test -p prima-runtime` | PASS，exit 0（lib 137；`dg5_crash_window` 19；其余 dg3/dg4 套件均 0 failed） |
| `cargo clippy -p prima-user --all-targets --no-deps -- -D warnings` | PASS，exit 0 |
| `rustfmt --edition 2024 --check`（owned 文件） | PASS，exit 0 |
| `clang -target x86_64-unknown-none -O2 -std=c11 -Werror -ffreestanding -fno-stack-protector -DPRIMA_WITH_LIBC -fPIC -nostdlib -nostdinc -mgeneral-regs-only -DPRIMA_ASYNC_PROBE -isystem target/musl-prefix/include -I libos/linux/c -fsyntax-only`（`prima_syscall.c`、`stage5_async.c`） | PASS，两 TU exit 0（与 xtask 编译旗标一致，未链接/QEMU） |
| `cargo test -p prima-user` | **FAIL（他人代码）**：`network::tests::global_network_quota_exhaustion_does_not_lock_unrelated_domains` 与 `per_domain_network_quota_isolates_cross_domain_progress_and_recovers` 失败（42 passed / 2 failed），属网络配额波次的在途代码，不在本片 owned |
| `cargo clippy -p prima-runtime --all-targets -- -D warnings` | **FAIL（他人代码）**：`prima-runtime/src/bulk_exec.rs:247` `u32::from(info.id)` 在 DG-4 宽化后成为 useless conversion |

`bulk_exec.rs` 属 DG-4 在途改动，不在本片 owned；修复建议：删除该处的
`u32::from()`（改为 `info.id.to_le_bytes()`），由 vfs-backend/lead 处理。干净基线的
clippy 已通过，说明本片 recovery 代码本身无告警。

以上结果均为**最终独立复核三项修复之后**重跑：隔离基线 lib 137/`dg5` 19、clippy 与
fmt exit 0；集成快照 `cargo check -p prima-user` exit 0、`cargo test -p prima-runtime`
exit 0（lib 137、`dg5` 19）、`clippy -p prima-user --no-deps` exit 0、owned `rustfmt`
exit 0；C 两 TU `-fsyntax-only` exit 0。快照为复核时刻的静态副本。

## 限制

1. **未 QEMU**：service 行为仅编译与逻辑审查；`recovery_reconnect` 探针已落地并经
   `clang -fsyntax-only`（xtask 旗标），由 lead 在冻结窗口运行 `cargo xtask test-async`。
   该用例是**活动服务进程内**的会话级验证，不重读 WAL；WAL 持久性由 host
   `attach/open` 与同启动重启 epoch 负例证明。
2. **WAL 布局变更**：单槽 81920→2×40960，需 scoped 契约修订；默认会话不写 WAL，
   但默认镜像事件是否逐字节不变需 QEMU 复核。
3. **恢复路径行为变化**：无 WAL 时 `OPEN_RECOVERY` 由“打开成功、批次 ENOSYS”改为
   “打开即 ENOSYS”（仅恢复路径）。
4. **序号宽度**：线上水位低 32 位；`> u32::MAX` 不可表达。
5. **容量**：双槽各 10 页；表内大项过多时压实可能仍 `Full`，显式 `EAGAIN`；不静默
   丢弃未确认请求。
6. **已确认序号重发**：服务映射为通用 `EINVAL`（客户端不应重试已确认序号）；查询
   返回 `NOT_FOUND`。wire 级 `Retired` 错误码未单独冻结。
7. **跨进程/断电**：控制块使同一启动内服务重启可续接；管理器重建段或整机断电丢失
   （7-F）。
8. 旧槽不物理擦除；无自动清理。

## 阶段影响与集成

DG-5 从 host 状态机推进到 Store opt-in 接线，但未 QEMU、未接监督者，DG-5 不关闭、
7-G 不勾选。

lead 集成：① 在 `xtask/src/main.rs:569` 后插入 `recovery_reconnect` 期望行（见上）；
② 运行 `cargo xtask test-async`（cases 12→13）与默认 36 程序/72 轮复核事件；
③ 在共享树处理 `bulk_exec.rs:247` clippy 后重跑 `cargo clippy -p prima-runtime`；
④ `docs.py build/check` 与阶段跟踪登记本 spec/report。

## 后继

- QEMU 运行 `recovery_reconnect`；可选 `recovery_switch`（强制容量触发压实）用例。
- 监督者持有的段所有权与跨服务进程重启预算（DG-5-4b/7-G）。
- 旧槽保留窗口与整机断电持久化（7-F/FS-R3）。
