---
id: report-dg3-page-table-frames
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-3-3：页表帧按 VSpace 根归属与每域上限

## 结论与范围

落实 [DG-3 契约](../specs/2026-12-03-dg3-quota-audit.md) 的页表帧维度，按作者
2026-12-04 选定的**根/共享根所有者计费**：

- 每个页表帧记录所属 VSpace 根；根帧在创建时登记所有者域，子页表继承根的槽位。
- 每域 `MAX_TABLE_FRAMES_PER_SPACE = 128`（全局 `MAX_TABLE_FRAMES = 256` 的一半），
  内核域 0 只受全局上限；单用户域不能独占全局页表帧。
- fork 子根在子 Task 建立后由父域转入子域，根下所有表帧随槽位转移、不重复计数；
  共享的内核上级页表只在其自建根下计一次。
- 计费按根槽位现算，不维护独立计数器；取帧前预检，失败不改变注册表。

本片为 host + QEMU 证据；未登记根（启动自建根、内核见证、内核构建的初始任务根）
仍归内核域 0。DG-3 仍不整体关闭（会话/OFD 与设备计量未做），不勾选 7-A/7-C。

## 基线与输入

- 代码基线：`4c69f1f`（DG-4-1）。
- 契约：[DG-3 配额维度与审计可用性](../specs/2026-12-03-dg3-quota-audit.md)。
- 决策：2026-12-04 作者选择“页表帧按根/共享根所有者计费”，而非按发起域或
  仅全局记账。
- 既有证据：STAB-4d 映射页域配额、STAB-4f 段帧配额；DG-0 偏差 5（页表帧无域归属）。

## 实现

| 路径 | 内容 |
|---|---|
| `kernel/src/frames.rs` | `MAX_TABLE_ROOTS=64`、`MAX_TABLE_FRAMES_PER_SPACE=128`；`table_root`（帧→根槽位）与 `root_frames`/`root_domains`/`root_used`；`allocate_root_frame(domain)`、`allocate_table_frame_for(root)`、`adopt_table_root`、`table_frames_in_space`；`release_table_frame` 回收根槽位并解除残留表帧归属 |
| `kernel/src/bootstrap.rs` | 自由函数 `task_domain(task)`；`create_task` 用 `allocate_root_frame(new_id)` 并为子表传根；`memseg_map` 用 `allocate_table_frame_for(root_phys)` |
| `kernel/src/syscall.rs` | `prepare_fork_root` 以父域登记根、子表按根分配；fork 成功后 `adopt_table_root(new_root, task_domain(child))`；`prepare_exec_image` 增加 `domain` 参数，根与子表按目标 Task 域登记 |

### 归属与准入语义

- **根槽位**：根帧创建占用一个槽位；子表把“槽位 + 1”记入 `table_root`，0 表示
  未登记根（内核域）。域计数扫描槽位现算，含根帧本身。
- **预检顺序**：先查每域余量（内核域跳过）与根槽位容量，再取全局帧；失败返回
  `FrameError::CapacityExceeded`，由调用方映射为 `NoMemory`/`NoSpace`。
- **fork**：子 Task 尚不存在时根暂记父域；子 Task 建立后整根转移。子域满时转移
  失败并保留父域归属，fork 不因此失败。
- **共享根只记一次**：COW fork 为用户映射深拷贝私有表（父子表帧集合不交）；
  共享的上级页表来自启动自建根，已在自建根所属的内核域计一次，子根不再计。
- **释放**：根帧释放回收槽位；若子表晚于根释放，其归属解除为内核域（保守），
  不误计到复用该槽位的新根。

### 新增 host 测试

1. `table_frame_space_quota_stops_one_domain_before_global_exhaustion`：域 1 用满
   128 后新取帧被拒；域 2 仍可分配根与子表，全局仍有空帧；域 2 用满后把域 1
   整根转入被拒且归属不变。
2. `kernel_unattributed_table_frames_are_not_space_capped`：未登记页表帧分配
   200 次（>128）仍成功，内核域只受全局上限。
3. `root_adoption_moves_attribution_and_release_reclaims_the_slot`：根及子表从
   域 1 转移到域 2；释放子表与根后域计数归零；根先释放时残留子表脱离归属；
   根槽位可复用。

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1290 passed / 0 failed / 1 ignored（kernel 611，含 3 项新测试） | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`（56 文件）、S6-X3 | host + 构建 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test` | PASS：`full BIOS suite: 36 programs, 72 runs` | QEMU BIOS |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮，fork=parent-cpu、wake=target-cpu、deadline=1 | QEMU，MTTCG |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：`-smp 2/4` 各两轮，全部见证 `=1/3` | QEMU，MTTCG |
| `... test-linux-proxy` | PASS：`abi=2 boots=2 ... negatives=7` | QEMU |
| `... test-linux` | PASS：两轮全部 case 与 pinned/applets/probes/pthread/fork_exec/syscall_matrix | QEMU |
| `python3 scripts/docs.py self-test` / `build` / `check` / `check --base 4c69f1f` | PASS | 文档 |

## 失败历史与适配

1. 本片首次完整套件即通过 `36 programs, 72 runs`；调度与 shootdown 探针也一次
   通过，未出现域上限导致的启动/exec/fork 拒绝。
2. 每域上限取全局一半而非按域峰值实测收窄：完整套件、Linux 差分与 SMP 探针均
   未触发 128 上限；若后续工作负载接近该值，应先测量再调整，不以此结果推断
   任意工作负载的峰值上界。

## 限制

1. **未登记根归内核域**：启动自建根、内核见证与 `user.rs` 内核构建的初始任务根
   不登记，只受全局上限；正常 `SYS_TASK_CREATE`/fork/exec 路径的根均已登记。
2. **fork 构建期计父域**：子 Task 建立前，根及克隆子表占用父域余量；子域转移
   失败时保留父域归属。
3. **多域挤占**：每域 128、全局 256，两个用户域合计仍可占满全局，未实现公平
   配额或额度转移。
4. **无 guest 内耗尽探针**：只有 host 负例与完整 QEMU 回归；未在 guest 内构造
   单域页表帧耗尽并观察另一域进展。
5. **根槽位容量 64**：超过时取帧返回容量错误；当前任务/准备 fork 峰值远低于此，
   未做压力验证。
6. **共享上级页表计量口径**：自建根的内核上级页表在内核域计一次；若未来出现
   跨域共享的用户级页表，需要显式归属规则。
7. **域变更不迁移**：运行期换 `cap_space` 不迁移已登记根的归属；当前生产路径
   不换域。

## 阶段/profile 影响

DG-3 的页表帧维度落地：单用户域不能独占全局页表帧，fork 根按子域计费且不重复。
DG-3 仍不整体关闭：会话/OFD 配额、设备计量与审计可信导出未做；不勾选 7-A/7-C，
不改变 P2/P3 组织级复核状态。

## 后继关系

- DG-3-2：会话/OFD 按客户端/域配额（需服务层与内核 `cap_space` 映射裁决）。
- 设备计量随 DRV-1/3；审计独立公平配额与可信导出。
- 若工作负载接近每域上限，补 guest 内耗尽探针与峰值测量后再调常量。

## 后继整合

[DG-3 剩余配额合并复核](2026-12-04-dg3-remaining-quotas.md#保留主分支根计费接口的整合)
保留本片根登记接口，补齐初始 Task 根登记，并适配真实页表回滚与 guest 耗尽见证。
本报告中的原始计数、未登记根与未做 guest 负例的限制属于 `f44d870` 基线，
后继结果按该复核自己的源码和命令范围解释。
