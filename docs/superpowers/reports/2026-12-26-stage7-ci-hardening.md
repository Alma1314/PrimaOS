---
id: report-stage7-ci-hardening
kind: report
authority: scoped-implementation-and-validation
status: measured-with-limits
lifecycle: historical
updated: 2026-12-26
---

# 7-0 十组证据包与基准采集整改

基于 e283e8a 的本地工作树，包含尚未提交的资源槽原型和规划改动。
承接[历史九组构包](../../../archive/reports/2026-11-08-stage7-evidence-package.md)和
[G6 源变化失败记录](2026-12-05-g6-baseline-resume-smoke.md)。

## 修复与复核

- 对照 [CI 契约](../specs/2026-11-06-stage7-ci-evidence.md)，解析工作流核对十组与命令计划。
  apt 获取可重试，验收不重试。子进程超时夹具验证步骤码 124、进程组终止、剩余预算与日志尾部。
- [证据包](../specs/2026-11-08-stage7-evidence-package.md)原先会拒绝矩阵中的 aarch64。
  v2 夹具用相同输入两次构包逐字节比较并复核，拒绝缺组和命令日志篡改，保留 v1 复核。
  本地读取 HEAD 源码快照并验证许可声明。没有新远端十组包或镜像可复现性结论。
- [G6](../specs/2026-12-05-stage7-g6-freeze-protocol.md)修复短跑资格误标、续采覆盖环境、归档被改后重新聚合问题。
  手动采集候选仍需独立评审，未冻结数值门槛。

## 本机命令与限制

以下检查退出码均为 0，PATH 前置 /usr/lib/llvm-18/bin。

- `python3 -B -m unittest discover -s scripts`（60 项）。
- `cargo test --workspace`、`cargo test --workspace --manifest-path arch/x86_64/Cargo.toml`、
  `python3 scripts/check_workspaces.py`、`cargo xtask lint`。
- `python3 -B scripts/bench_baseline.py --runs 1 --no-versions --out target/g6-baseline/7zero-1798217214`
  五类各两轮，L1 含 Linux 对照。工作树脏且未采版本，baseline_eligible=false，仅作采集冒烟。
- `python3 scripts/docs.py` 依次运行 self-test、build、check 和 check --base e283e8a。

未在 GitHub 运行新工作流，无干净 runner 各五次数据或 2/4 vCPU 证据，7-0 保持未勾选。
