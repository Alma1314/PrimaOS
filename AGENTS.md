---
id: repository-instructions
kind: agent-instructions
authority: operational
status: maintained
lifecycle: current
updated: 2027-01-01
---

# Repository Guidelines

## Project Context and Test Scope

PrimaOS is an experimental operating system developed in this repository. Its kernel, user-space services, native runtime and Linux and Windows personalities are tested together for correctness, compatibility, isolation and recovery.

- Describe the observed failure, affected component, expected behavior and relevant specification. Identify the actual test target and inputs. Prefer the existing Cargo and xtask entry points.
- The usual targets are repository code, host models and locally built PrimaOS images running in QEMU with pinned fixtures and disposable test disks. These instructions confer no permission to test unrelated systems, external services or third-party deployments.
- In local regression tests, capability revocation checks object lifetimes, delayed replies check IPC identity after a service restart, and quota pressure checks accounting and rollback. Register traces, page faults and disassembly can help diagnose failures in the local guest. Describe the actual mechanism and its limits.
- Keep fault injection in dedicated test configurations. Distinguish host simulations, client-side replay, guest execution and hardware observations. Preserve failed runs and original deadlines. Record which evidence supports each conclusion.

## Project Structure & Module Organization

- The repository has a root Rust workspace for shared components and host tools, plus independent x86_64 and AArch64 workspaces. Shared kernel policy lives in `kernel/` and safe hardware interfaces in `hal/`.
- `cosir/` contains the executable, platform-independent model; `arch/x86_64/kernel/` implements x86_64 mechanisms; `arch/x86_64/ostd/` owns privileged hardware support.
- Both platforms use `arch/<platform>/{abi,entry,kernel,ostd,probe}`. Each role has its own package. x86_64 entry owns the binary and installs diagnostic callbacks. Keep abi, entry, kernel, probe, shared kernel and HAL free of `unsafe`. Privileged x86_64 instructions stay in platform OSTD. Portable mapped memory access lives in `mapped-access/`. Concrete block and net drivers live in `user/drivers/`. User syscall delivery lives in `arch/x86_64/runtime/` and init code generation in `arch/x86_64/init/`.
- Shared syscall definitions live in `prima-abi/`; native user APIs plus shared batch/proxy protocol in `prima-runtime/`; shared service logic in `prima-user/` and ring3 binaries in `user/{apps,services,drivers,probes}/`.
- OS personalities are separate crates under `libos/`: `libos/linux/` (`prima-linux`: Linux front-end, C adapter, musl port and probes) and `libos/windows/` (`prima-windows`: PE model, WIN-M2 loader and probes).
- `prima-initgen/` builds boot inputs, while `xtask/` provides build and validation commands.
- `fs/redoxfs/` (`prima-redoxfs`) holds the RedoxFS v8 + Prima v1 filesystem backend and host image tool; filesystem formats belong under `fs/<format>/`.
- Block/volume services below filesystems (partitioning, RAID, volume management, block encryption) would belong under `storage/<service>/` and are not created until such a service exists.
- Formal models are in `lean/`; plans, specifications, and evidence reports are under `docs/superpowers/`.
- Rust tests sit beside their modules and in crate-level `tests/` directories.
- Boot images are generated artifacts, not source assets.

## How to Read the Documentation

Start at `docs/README.md`, then use `docs/architecture/ai-retrieval.md` and the topic routes in `docs/architecture/topics.json` to select a bounded context package. Run `python3 scripts/docs.py pack <topic-id>` for a one-page pack with bounded abstracts, section line ranges and code/test paths. `llms.md` is a lightweight routing entry, not another source of project status.

Authority depends on the question:

- `docs/authority/prima-os.md`: architecture, research hypotheses, stage definitions and design boundaries.
- `docs/authority/cosir-primitives.md`: abstract operation semantics, errors and invariants (the historical file name does not make it a machine ABI specification).
- `docs/authority/implementation-stages.md`: sole current stage, exit checkboxes, active blockers and current evidence pointers.
- `docs/superpowers/specs/`: expected behavior; verify proposal/frozen status before treating a document as a contract.
- `docs/superpowers/plans/`: historical execution plans, not current implementation status.
- `docs/superpowers/reports/`: evidence within each report's explicit scope. Follow discovery/remediation/review chains; newer dates alone do not establish supersession.
- `docs/superpowers/compat/`: scoped API compatibility and symbol-to-syscall ledgers, not complete POSIX/Linux compatibility.
- `lean/README.md`: authoritative mapping between the modeled Lean and cosir fields, with explicit omissions.
- `docs/architecture/`: explanatory guides and retrieval routes; these do not override contracts or sign stages off.

Before changing behavior, read the relevant spec, plan and report chain, including failures and limitations. If implementation and contract differ, record the deviation rather than silently making implementation normative. Changes to phase status or evidence must update the stage tracker and relevant evidence indexes.

- New documents belong under `specs/`, `plans/`, `reports/`, `compat/`, or `architecture/`; keep the docs root for navigation and generated machine catalogs.
- Follow `docs/superpowers/specs/2026-10-23-documentation-system-design.md` and the templates in `docs/architecture/templates/`.
- Preserve contracts, decisions, failures and scoped evidence.
- Remove redundant or obsolete process/explanatory documents only through docs/lifecycle.json with retained replacements, reserved identities and verifiable Git recovery; use portable relative Markdown links, not wiki links.
- New documents require explicit lifecycle metadata; document lifecycle never implies implementation or approval status.

- Do not commit runtime logs, complete command output, or separate log/hash attachments.
- Keep raw output in ignored `target/` or `/tmp/`; embed only the commands, exit status, necessary output excerpts, relevant hashes, failures and limitations in the owning Markdown report.
- Do not paste entire logs into Markdown.
- For historical attachment cleanup, retain a verifiable Git revision and recovery paths in the cleanup report.

For documentation changes, run:

```sh
python3 scripts/docs.py self-test
python3 scripts/docs.py build
python3 scripts/docs.py check
python3 scripts/docs.py check --base <pre-change-commit>
```

- `docs/catalog.json` and `docs/architecture/catalog.md` are generated; do not hand-edit them.
- `topics.json` and `docs/lifecycle.json` are curated.
- The catalog uses schema_version 3; default search excludes deprecated documents but retains historical evidence.
- `inspect <path>` finds lifecycle, inbound links and retired-path recovery.
- The base check enforces metadata on new documents and recovery registration for deletions.
- The catalog includes heading line ranges, hashes, identifier mentions, bounded abstracts and normalized `status_class` hints; none of these is approval evidence.
- `pack <topic-id>`, `topic <id>` and `search '<terms>' --limit 5 --json` support bounded offline retrieval.
- New `status` values must be added to `STATUS_CLASSES` in `scripts/docs.py`, or `check` fails.

## Build, Test, and Development Commands

Use the pinned nightly toolchain in `rust-toolchain.toml`. From the repository root:

- `cargo xtask build` builds the boot images.
- `cargo xtask run` starts the BIOS image in interactive QEMU.
- `cargo test --workspace` tests the root workspace. Also run `cargo test --workspace --manifest-path arch/x86_64/Cargo.toml` and `python3 scripts/check_workspaces.py`.
- `cargo xtask test --arch aarch64` runs the AArch64 witness. `cargo xtask test --all-arch` includes both host suites and both platform acceptance paths.
- `cargo xtask test` builds images and runs the BIOS QEMU acceptance checks twice.
- `cargo xtask lint` checks formatting, Clippy warnings, the bare-metal kernel build, the kernel's zero-`unsafe` rule, and the S6-X3 personality boundary.
- `cargo xtask tcb` reports trusted-code and kernel coupling metrics.
- `PRIMA_WINPE_PROBE=1 cargo run -p xtask --features windows-pe-probe -- test-winpe` runs the WIN-M2 ring3 witness twice.
- Linux personality runs (`test-linux`, `test-linux-proxy`, `test-libos-bench`) additionally need a pinned `PRIMA_LINUX_ELF`.

The QEMU commands require QEMU and the configured Rust targets on the host.

## Coding Style & Naming Conventions

Use `cargo fmt --all` and four-space Rust indentation. Follow Rust naming conventions: `snake_case` for modules and functions, `PascalCase` for types, and `SCREAMING_SNAKE_CASE` for constants. Keep `arch/x86_64/kernel/src` free of `unsafe`; place necessary privileged hardware operations in `arch/x86_64/ostd/` and document their invariants. Treat `prima-abi/` as experimental rather than a stable external interface.

## Testing Guidelines

- Add focused `#[test]` cases near changed Rust behavior; name them for the condition and expected result.
- For boot or protocol changes, also update the relevant `xtask` QEMU trace checks.
- For personality changes under `libos/`, update the profile or freeze gate, the owning report, and `docs/architecture/topics/libos.md`.
- Run `cargo test --workspace` and `cargo xtask lint` before submission, plus `cargo xtask test` when the boot path changes.
- There is no stated numeric coverage target.
- Record evidence at its actual scope: host tests, QEMU execution, and Lean proofs establish different claims.

## Commits & Pull Requests

- Older stage commits use subjects such as `feat(stage4): ... (SPEC-114)`; the latest commits are short numbered subjects, so history has no single consistent convention.
- Prefer a descriptive, scoped subject and include a SPEC identifier when applicable.
- In pull requests, summarize the behavior, link the issue or specification, list commands and results, and update `docs/authority/implementation-stages.md` plus relevant reports when evidence or phase status changes.
- Include screenshots only for visual changes.
