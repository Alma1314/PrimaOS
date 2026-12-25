---
id: ai-entry
kind: index
authority: navigation
status: maintained
lifecycle: current
updated: 2026-12-24
---

# PrimaOS

> Research OS: object-capability mechanisms, native runtime, user-space OS personalities.
> Read the same source documents used by humans. Navigation is not implementation evidence.

## Start here

1. Read [repository instructions](AGENTS.md) and the [documentation center](docs/README.md).
2. Check the [current stage](docs/authority/implementation-stages.md#当前快照), [blockers](docs/authority/implementation-stages.md#已知问题与当前阻塞) and [exit criteria](docs/authority/implementation-stages.md#九轨退出条件). The [joint regression plan](docs/superpowers/plans/2026-12-21-stage7-1-consolidation.md) and [later roadmap](docs/superpowers/plans/2026-12-21-post-stage7-roadmap.md) are proposals.
3. Pick a [topic](docs/architecture/topics/README.md) and run `python3 scripts/docs.py pack process` with the appropriate ID. Follow the [retrieval protocol](docs/architecture/ai-retrieval.md) from the governing contract through failures and follow-up reports to code and tests.

Common routes include [LibOS boundaries](docs/architecture/topics/libos.md), [ownership and quotas](docs/architecture/topics/resources.md), [recovery](docs/architecture/topics/recovery.md) and [devices](docs/architecture/topics/devices.md).

## Contracts and evidence

- [Architecture](docs/authority/prima-os.md): research goals, layers, boundaries, stage definitions.
- [Abstract semantics](docs/authority/cosir-primitives.md): states, operations, failures, invariants.
- [Subsystem topics](docs/architecture/topics/README.md): contract → report chain → code → tests → limits.
- [Evidence rules](docs/architecture/evidence.md): host, Lean, QEMU, compatibility, sign-off scopes.
- [License](LICENSE): GPL-3.0-or-later; LGPL-3.0-or-later for `prima-abi` and `prima-runtime`; MPL-2.0 exceptions and third-party notices in [licensing](docs/architecture/licensing.md).
- [Lean mapping](lean/README.md): exact model mapping and unmodeled fields.
- [Compatibility ledger](docs/superpowers/compat/README.md): scoped API status.
- [Symbol trace](docs/superpowers/compat/symbol-trace.md): public symbols to service/syscall routes.

## Machine-readable retrieval

- [Topic routes](docs/architecture/topics.json): curated sources/code/tests by topic id.
- [Full catalog](docs/catalog.json): paths, roles, hashes, headings, line ranges, links, mentioned ids, bounded abstracts and coarse status classes.
- `python3 scripts/docs.py search 'fork' --kind report --class verified --limit 5 --json`
- [Document lifecycle](docs/lifecycle.json): retirement reasons, replacements, reserved IDs and Git recovery.
- `python3 scripts/docs.py inspect <repository-relative-path>`
- `python3 scripts/docs.py check --base <pre-change-commit>`

Dates and search scores do not establish approval. Preserve failures and unresolved limits.
Do not equate source compatibility with unmodified Linux binary compatibility.
