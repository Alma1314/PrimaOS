---
id: ai-entry
kind: index
authority: navigation
status: maintained
lifecycle: current
updated: 2026-12-04
---

# PrimaOS

> Research OS: object-capability mechanisms, native runtime, user-space OS personalities.
> Read the same source documents used by humans. Navigation is not implementation evidence.

## Start here
- [Repository instructions](AGENTS.md): constraints and validation commands.
- [Documentation center](docs/README.md): task-based routing and authority rules.
- [AI retrieval protocol](docs/architecture/ai-retrieval.md): bounded reading and claim provenance.
- [LibOS layout and personality boundaries](docs/architecture/topics/libos.md): where each personality lives and how it is verified.
- [Resource lifecycle and quotas](docs/architecture/topics/resources.md): ownership, accounting, revocation and reclamation.
- [Component recovery](docs/architecture/topics/recovery.md): WAL, request identity, reconnect, queries and supervision.
- [Devices and drivers](docs/architecture/topics/devices.md): platform inputs, PCI/BAR, MMIO/IRQ/DMA boundaries.
- [Current status](Prima%20OS%20实现阶段.md): sole current stage/exit/blocker summary.

## Contracts and evidence
- [Architecture](Prima%20OS.md): research goals, layers, boundaries, stage definitions.
- [Abstract semantics](COSIR%20原语规范.md): states, operations, failures, invariants.
- [Subsystem topics](docs/architecture/topics/README.md): contract → report chain → code → tests → limits.
- [Evidence rules](docs/architecture/evidence.md): host, Lean, QEMU, compatibility, sign-off scopes.
- [License](LICENSE): GPL-3.0-or-later; MPL-2.0 exceptions and third-party notices in [licensing](docs/architecture/licensing.md).
- [Lean mapping](lean/README.md): exact model mapping and unmodeled fields.
- [Compatibility ledger](docs/superpowers/compat/compat-state.md): scoped API status.
- [Symbol trace](docs/superpowers/compat/symbol-trace.md): public symbols to service/syscall routes.

## Machine-readable retrieval
- [Topic routes](docs/architecture/topics.json): curated sources/code/tests by topic id.
- [Full catalog](docs/catalog.json): paths, roles, hashes, headings, line ranges, links, mentioned ids, bounded abstracts and coarse status classes.
- Run: python3 scripts/docs.py pack process
- Run: python3 scripts/docs.py search 'fork' --kind report --class verified --limit 5 --json
- [Document lifecycle](docs/lifecycle.json): retirement reasons, replacements, reserved IDs and Git recovery.
- Run: python3 scripts/docs.py inspect <repository-relative-path>
- Run: python3 scripts/docs.py check --base <pre-change-commit>

Dates and search scores do not establish approval. Preserve failures and unresolved limits.
Do not equate source compatibility with unmodified Linux binary compatibility.
