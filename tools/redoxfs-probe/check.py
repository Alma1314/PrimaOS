#!/usr/bin/env python3
"""Check the pinned alloc import patch without modifying upstream or Cargo caches."""
import argparse
import io
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile

REVISION = "c2d3d048a3dfb873c666f2e22fa0bf2c987b774f"
PROBE = Path(__file__).resolve().parent
ROOT = PROBE.parent.parent


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--upstream", required=True, type=Path)
    args = parser.parse_args()
    revision = subprocess.check_output(
        ["git", "-C", str(args.upstream), "rev-parse", "HEAD"], text=True
    ).strip()
    if revision != REVISION:
        parser.error(f"expected upstream {REVISION}, got {revision}")
    archive = subprocess.check_output(
        ["git", "-C", str(args.upstream), "archive", REVISION]
    )
    (ROOT / "target").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="redoxfs-check-", dir=ROOT / "target") as raw:
        work = Path(raw)
        source = work / "source"
        source.mkdir()
        with tarfile.open(fileobj=io.BytesIO(archive)) as contents:
            contents.extractall(source, filter="data")
        # Isolate git apply from the enclosing Prima checkout's path prefix.
        subprocess.run(["git", "init", "--quiet", str(source)], check=True)
        subprocess.run(
            ["git", "apply", "--check", str(PROBE / "no-std-alloc.patch")],
            cwd=source, check=True
        )
        subprocess.run(
            ["git", "apply", str(PROBE / "no-std-alloc.patch")], cwd=source, check=True
        )
        harness = work / "probe"
        harness.mkdir()
        # The probe manifest references prima-runtime by a repo-relative path;
        # the temporary harness lives under target/, so rewrite it to absolute.
        manifest = (PROBE / "Cargo.toml").read_text().replace(
            'path = "../../prima-runtime"',
            f'path = "{ROOT / "prima-runtime"}"',
        )
        (harness / "Cargo.toml").write_text(manifest)
        for name in ("Cargo.lock", "migration.rs"):
            shutil.copyfile(PROBE / name, harness / name)
        # The temporary lock may change only the RedoxFS source to this patched
        # path; all registry/git dependency versions must remain pinned.
        import tomllib

        baseline = tomllib.loads((PROBE / "Cargo.lock").read_text())["package"]
        config = f'patch."https://github.com/redox-os/redoxfs.git".redoxfs.path="{source}"'
        command = [
            "cargo", "--config", config, "--config",
            f'build.target-dir="{ROOT / "target" / "redoxfs-patched-build"}"',
        ]
        subprocess.run(command + [
            "check", "--manifest-path", str(harness / "Cargo.toml"),
            "-p", "redoxfs", "--lib", "--target", "x86_64-unknown-none", "--offline",
        ], check=True)
        actual = tomllib.loads((harness / "Cargo.lock").read_text())["package"]
        def dependencies(packages):
            return {(p["name"], p["version"], p.get("source"), p.get("checksum"))
                    for p in packages if p["name"] != "redoxfs"}
        if dependencies(actual) != dependencies(baseline):
            raise RuntimeError("patched check changed dependency identities")
        subprocess.run(command + [
            "test", "--manifest-path", str(harness / "Cargo.toml"),
            "--features", "host", "--locked", "--offline",
        ], check=True)
    print("PASS patched RedoxFS: bare-metal core + host migration witnesses")


if __name__ == "__main__":
    main()
