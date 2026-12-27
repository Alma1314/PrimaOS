#!/usr/bin/env python3
"""Host tests for scripts/stage7_r7_boundary_audit.py."""
from pathlib import Path
import sys
import unittest

sys.dont_write_bytecode = True
import stage7_r7_boundary_audit as audit

ROOT = Path(__file__).resolve().parent.parent


def verdicts(rel: str, source: str):
    return [verdict for _, _, verdict in audit.check_source(rel, source)]


class BoundaryAuditTests(unittest.TestCase):
    def test_repository_neutral_layers_have_no_unclassified_findings(self):
        result = audit.audit(ROOT)
        self.assertEqual(result["findings"], [])
        self.assertGreater(result["files"], 100)
        kinds = {entry["kind"] for entry in result["classified"]}
        self.assertNotIn("clone-adapter-scope", kinds)
        self.assertIn("errno-symbol", kinds)

    def test_injected_cross_layer_dependencies_are_rejected(self):
        for rel, source in [
            ("kernel/src/injected.rs", "pub const __NR_read: u64 = 0;\n"),
            ("kernel/src/injected.rs", "fn linux_errno_dispatch() {}\n"),
            ("cosir/src/injected.rs", "match nr { SYS_OPENAT => 0, _ => 0 };\n"),
            ("arch/aarch64/kernel/src/injected.rs", "let _ = SYS_EXECVE;\n"),
            ("arch/x86_64/kernel/src/injected.rs", "const CLONE_NEWPID: u64 = 0x20000000;\n"),
            ("arch/x86_64/kernel/src/injected.rs", "const CLONE_VM: u64 = 0x100;\n"),
            (
                "arch/x86_64/kernel/src/syscall.rs",
                "fn clone_call(attrs: u64) {\n    const CLONE_VM: u64 = 0x100;\n}\n",
            ),
            ("prima-abi/src/injected.rs", "const FUTEX_WAIT: u64 = 0;\n"),
            ("prima-runtime/src/injected.rs", "let _ = SYS_GETDENTS64;\n"),
            ("cosir/src/new.rs", "const EACCES: i64 = -13;\n"),
            ("kernel/src/new.rs", 'const P: &[u8] = b"/proc/self/status";\n'),
        ]:
            self.assertIn("reject", verdicts(rel, source), f"missed {rel}: {source!r}")

    def test_7h_frozen_errno_boundaries_stay_classified(self):
        self.assertEqual(
            verdicts(
                "arch/x86_64/kernel/src/syscall.rs",
                "fn clone_call(attrs: u64) {\n    const CLONE_VM: u64 = 0x100;\n}\n",
            ),
            ["reject"],
        )
        self.assertEqual(
            verdicts("cosir/src/a64_compat.rs", "const EINVAL: i64 = -22;\n"), ["ok"]
        )
        self.assertEqual(
            verdicts("arch/aarch64/kernel/src/kernel.rs", "return Err(EACCES);\n"), ["ok"]
        )

    def test_neutral_constructs_pass(self):
        for rel, source in [
            ("kernel/src/clean.rs", "pub const NEUTRAL: u64 = 1;\n"),
            ("arch/x86_64/kernel/src/syscall.rs", "const SYS_CLONE: u64 = 48;\nconst SYS_WAIT4: u64 = 53;\n"),
            ("arch/x86_64/kernel/src/gate.rs", "let number: u64 = request.number; // opaque\n"),
            ("arch/x86_64/kernel/src/lib.rs", '#[path = "diagnostics/shootdown.rs"]\nmod shootdown;\n'),
        ]:
            self.assertEqual(verdicts(rel, source), [], f"false positive {rel}: {source!r}")

    def test_self_test_entry_point_passes(self):
        self.assertEqual(audit.selftest(), 0)


if __name__ == "__main__":
    unittest.main()
