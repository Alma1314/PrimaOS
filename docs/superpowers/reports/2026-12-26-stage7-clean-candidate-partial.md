---
id: report-stage7-clean-candidate-partial-20261226
kind: report
authority: scoped-ci-and-candidate-validation
status: validated-with-limits
lifecycle: historical
updated: 2026-12-26
---

# 阶段 7 干净候选 3c2cd8b 部分 CI 组验收

## 结论与范围

候选提交 `3c2cd8b9b5b5992d1ff7ecb4f5edc38cdc60dcd5`（工作树干净，`source.dirty=false`）
上，lead 以仓库根目录的 `scripts/ci.py GROUP --require-clean` 串行执行六组，结果全部
`passed`：`docs`、`host`、`lint`、`formal`、`domains`（17 步）、`linux`（8 步）。
六组 `result.json` 的源身份逐项一致：

- `revision = 3c2cd8b9b5b5992d1ff7ecb4f5edc38cdc60dcd5`，`dirty = false`
- `files_sha256 = 3fbdaeae73d147a277e5a8b116dba51d55e7f335caea54b7cbcfffcc5141cde9`
- 每步 exit 0、存在 `log_identity`；镜像组 `domains` 记录 47 条新制品身份、2 条 guest
  轨迹，`linux` 记录 61 条新制品身份、33 条 guest 轨迹；`formal`/`domains`/`linux` 的
  `inputs` 身份均已记录。

**未跑组与阻塞**：`aarch64`（本机无 `qemu-system-aarch64`，未安装，QEMU 重跑未做）、
`bios`、`gate`、`gate-audit`、`smoke` 未在本会话执行。因此十组证据包不完整，未构包/
未执行 `package_evidence.py --verify`；G6 基线未采集、性能门槛未冻结；不勾选 7-0，
不宣告阶段 7 退出，组织级独立复核未做。

## 命令与输入

仓库根目录执行，`PATH="$HOME/.elan/bin:/usr/lib/llvm-18/bin:$PATH"`，
`LEAN_NUM_THREADS=2`；未使用 `--prepare`（复用已锁定本机输入）：

```sh
python3 -B scripts/ci.py docs --require-clean
python3 -B scripts/ci.py host --require-clean
python3 -B scripts/ci.py lint --require-clean
python3 -B scripts/ci.py formal --require-clean
python3 -B scripts/ci.py domains --require-clean
python3 -B scripts/ci.py linux --require-clean
```

结果目录（`target/ci/` 下，被忽略）：

| 组 | result id | 步数 | 制品/轨迹 | 状态 |
|---|---|---|---|---|
| docs | `2bec5fd6c1d44f7396c7a21f6ec885a8` | 3 | — | passed |
| host | `7e417d83874642289e3dba866db692fe` | 9 | — | passed |
| lint | `c34dd432af914d4da0f9f34008b076bb` | 3 | — | passed |
| formal | `37c17ac81c594617926f412fd481c32b` | 23 | lake build + 21 Checks + handle mutation | passed |
| domains | `b673c6e0c57e4d939ef3af06c74cf930` | 17 | 47 artifacts / 2 traces | passed |
| linux | `1ce154ad1e134ab29936c40579e1c0d4` | 8 | 61 artifacts / 33 traces | passed |

## 关键覆盖与实跑观察

- `domains` 17 步：`test-domains`、`test-revoke`、`test-iommu`、`test-dyn`、
  `test-crash-points`、`test-manager-recovery`、`test-virtio-net`（含新增 5 条
  `NET|q*` 配额断言）、`test-boot-disk`、`test-storage`、`test-supervisor`、
  `test-supervisor-death`、`test-supervisor-crash`、`test-supervisor-restart`、
  `test-supervisor-store`、`test-supervisor-store-restart`、`test-supervisor-release`、
  `test-driver-death`（`DRVDEATH|` 9 行按序两轮一致）全部通过。
- `linux` 8 步：`test-linux`、`test-linux-dyn`、`test-abi-routes`、
  `test-abi-isolation`、`test-abi-whitelist`、`test-linux-proxy`、
  `libos_benchmark` host 测试与 `test-libos-bench` 全部通过；恢复会话/水位确认与动态
  装载重试改动在冻结断言下成立。
- `formal`：`lake build` 成功；21 个 `Checks/*.lean`（含新增 `CpuQuota`、`Incarnation`、
  `SpaceQuota`、`DmaQuiesce`）审计通过；`check_handle_refinement.py --mutation-test` 通过。
- `lint`：workspace 检查、`xtask lint`、`xtask tcb` 通过（此前 `libos/linux` 的 6 项
  clippy 错误已在 `3c2cd8b` 清理）。

## 失败与保留记录

- `formal` 首次运行（`target/ci/formal/002c38ea83eb455a9265a3350a010f3f`）失败：
  `[Errno 2] No such file or directory: 'elan'`，因执行环境 PATH 未含 `~/.elan/bin`；
  保留失败清单，把 elan 加入 PATH 后重跑通过（上述 `37c17ac8…`）。不改校验或断言。
- 切片级首跑失败均已在各轨报告保留：net-probe 栈溢出挂起（7-C 报告“首轮挂起原因与
  修复”）、`test-linux-proxy` 首次 `S7NA` 失败（客户端身份报告“失败与修复记录”）、
  各切片其它宿主失败见对应报告；本报告不重写这些历史结论。
- `target/ci/` 中 12-25 旧结果来自脏树（`dirty=true`），不纳入本候选证据。

## 未跑组、限制与下一步

1. 未跑 `bios`、`gate`、`gate-audit`、`smoke`：本轮不声称整套 72 轮或 Gate 矩阵通过，
   旧报告证据范围保持；需在完整候选验收中领取。
2. 未跑 `aarch64`：本机缺 `qemu-system-aarch64`；7-H 宿主参考模型 `a64_compat` 2 项
   与 61 条名称核对见 [G7 报告](2026-12-26-g7-mapping-lean-rattle-7h-recheck.md)，
   QEMU 同候选重跑仍待具备 QEMU 8.2.2 的环境。
3. 十组证据包未构建/未验证；G6 五次干净 runner 采集与性能门槛未冻结；SMP A 变体单次
   5 轮见 [7-B 报告](2026-12-26-stage7-7b-smp-curve-review.md)，B/C/D 未运行。
4. 本报告只证明上述六组在干净提交 `3c2cd8b` 上的机器结果，不替代组织级独立复核，
   不勾选任何阶段 7 子轨或改变阶段/profile 状态。

## 关联切片报告

[CI 回归门](2026-12-26-stage7-ci-regression-gate.md) ·
[7-A/7-E/7-G 客户端身份](2026-12-26-stage7-client-identity-recovery-report.md) ·
[7-B SMP](2026-12-26-stage7-7b-smp-curve-review.md) ·
[7-C 容量与设备配额](2026-12-26-7c-capacity-boundaries-device-quota-reconciliation.md) ·
[7-G/7-F 驱动死亡](2026-12-26-driver-task-death-recovery.md) ·
[7-G/DG-5 监督者接管](2026-12-26-supervisor-driver-instance-takeover.md) ·
[G7 映照/Lean/Rattle/7-H](2026-12-26-g7-mapping-lean-rattle-7h-recheck.md)
