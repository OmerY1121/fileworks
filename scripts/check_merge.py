"""Targeted Core validation for merge changes on Linux and native Windows."""

import os
import platform
import subprocess
import rust_guard
import sys
import tempfile
from pathlib import Path

from clippy_checks import clippy_command
from test_reporting import ROOT, print_summary, run_tests


def second_volume():
    candidate = os.environ.get("FW_TEST_OTHER_VOLUME")
    if candidate is None and sys.platform.startswith("linux"):
        candidate = "/dev/shm"
    if not candidate or not Path(candidate).is_absolute():
        return False
    try:
        with tempfile.TemporaryDirectory(dir=candidate) as probe:
            if os.stat(probe).st_dev == os.stat(tempfile.gettempdir()).st_dev:
                return False
    except OSError:
        return False
    os.environ["FW_TEST_OTHER_VOLUME"] = candidate
    return True


def main():
    rust_guard.verify()
    system = platform.system()
    if system not in {"Linux", "Windows"}:
        print("Run on Linux or Windows.")
        return 1
    native = system == "Windows"
    print(f"FileWorks | {system} | targeted Core merge validation", flush=True)
    tests = [
        ("batch_recovery", "Batch recovery"),
        ("metadata", "Metadata staging"),
        ("execution", "Execution and rollback"),
        ("plan", "Plan approval"),
        ("volume_execution", "Multi-volume execution"),
        ("volume_recovery", "Multi-volume recovery"),
        ("checkpoint", "Checkpoint"),
        ("crash_recovery", "Crash recovery"),
    ]
    clippy = clippy_command("core", [f"compare_merge_{key}_tests" for key, _ in tests])
    for command in (["rustc", "--version"], ["cargo", "clippy", "--version"],
                    ["cargo", "fmt", "--all", "--", "--check"],
                    clippy):
        code = subprocess.run(command, cwd=ROOT, check=False).returncode
        if code:
            return code
    other = second_volume()
    if not other:
        print("ATLANDI | İkinci yazılabilir dosya sistemi bulunamadı.")
    if not native:
        print("ATLANDI | Windows NTFS, DACL ve sahiplik testleri (6 yeni test).")
    args = ["cargo", "test", "--locked", "--color", "never"]
    groups = [
        ("Named stream checks", ["--lib", "stream_copy::tests"], 7),
        ("Volume selection", ["--lib", "placement::tests"], 5),
    ]
    for key, label in tests:
        opts = ["--test", f"compare_merge_{key}_tests"]
        if other and key in {"checkpoint", "execution", "volume_execution", "volume_recovery"}:
            opts.extend(["--", "--include-ignored"])
        groups.append((label, opts, {"batch_recovery": 10, "metadata": 8 if native else 2}.get(key, 1)))
    reports = []
    for label, opts, count in groups:
        report = run_tests(label, args + opts, "rust")
        reports.append(report)
        if not report.success or report.executed < count:
            print_summary(reports)
            print(f"Incomplete or failed group: {label}. Expected at least {count} tests.")
            return 1
    if not print_summary(reports):
        return 1
    print("0.7.1 | 65 new Rust tests to date, 59 applicable to Linux and 65 to Windows.")
    print("Counts above include earlier regressions. Full CI and installer tests were not run.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
