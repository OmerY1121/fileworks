import os
import sys
import argparse
from time import perf_counter
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DESKTOP = "desktop/src-tauri/Cargo.toml"

parser = argparse.ArgumentParser()
parser.add_argument("--ci", action="store_true")
args = parser.parse_args()

results = []
timings = {}
started = perf_counter()


def check(name, command):
    start = perf_counter()
    print("\n" + "=" * 60, flush=True)
    print(f"CHECK: {name}", flush=True)
    print("=" * 60, flush=True)

    try:
        result = subprocess.run(command, cwd=ROOT)
        success = result.returncode == 0
    except OSError as error:
        print(error, flush=True)
        success = False

    results.append((name, success))
    timings[name] = perf_counter() - start

    print(
        f"\n{name}: {'PASSED' if success else 'FAILED'}",
        flush=True,
    )

    return success


check("Core formatting", [
    "cargo", "fmt", "--all", "--", "--check",
])

check("Desktop formatting", [
    "cargo", "fmt", "--manifest-path", DESKTOP,
    "--", "--check",
])

for path in sorted((ROOT / "desktop/ui").rglob("*.js")):
    check(
        f"JavaScript: {path.name}",
        ["node", "--check", str(path)],
    )

javascript_tests = sorted(
    (ROOT / "desktop/tests").glob("*.test.cjs")
)

if not javascript_tests:
    print("ERROR: JavaScript test files are missing")
    results.append(("JavaScript unit tests", False))
    timings["JavaScript unit tests"] = 0.0
else:
    check("JavaScript unit tests", [
        "node", "--test",
        *[str(path) for path in javascript_tests],
    ])

check("Frontend regression tests", [
    sys.executable, "scripts/check_frontend.py",
])

if not args.ci:
    check("Core compilation", [
        "cargo", "check", "--locked", "--all-targets",
    ])

    check("Desktop compilation", [
        "cargo", "check", "--locked",
        "--manifest-path", DESKTOP, "--all-targets",
    ])
else:
    print("Compilation validation covered by Clippy.")

check("Core Clippy", [
    "cargo", "clippy", "--locked", "--all-targets",
    "--", "-D", "warnings",
])

check("Desktop Clippy", [
    "cargo", "clippy", "--locked",
    "--manifest-path", DESKTOP, "--all-targets",
    "--", "-D", "warnings",
])

def check_frontend_whitespace():
    start = perf_counter()
    success = True

    for path in sorted((ROOT / "desktop/ui").rglob("*")):
        if not path.is_file():
            continue

        if path.suffix not in {".html", ".css", ".js", ".json"}:
            continue

        for number, line in enumerate(
            path.read_text(encoding="utf-8").splitlines(), 1
        ):
            if line != line.rstrip():
                print(f"{path}:{number}: trailing whitespace")
                success = False

    results.append(("Frontend whitespace validation", success))
    timings["Frontend whitespace validation"] = perf_counter() - start


check_frontend_whitespace()

check("Git whitespace validation", [
    "git", "diff", "--check",
])

check("Staged Git validation", [
    "git", "diff", "--cached", "--check",
])

check("Combined Core and Desktop tests", [
    sys.executable, "scripts/test_all.py",
])

passed = sum(success for _, success in results)
failed = len(results) - passed

print("\n" + "=" * 60)
print("             FILEWORKS VALIDATION SUMMARY")
print("=" * 60)

for name, success in results:
    elapsed = timings.get(name, 0)
    print(f"{name:<42} {'PASSED' if success else 'FAILED':>6} {elapsed:>8.2f}s")

print("-" * 60)
print(f"Total checks : {len(results)}")
print(f"Passed       : {passed}")
print(f"Failed       : {failed}")
print(f"Elapsed      : {perf_counter() - started:.2f}s")
print("=" * 60)
print(f"STATUS: {'PASSED' if failed == 0 else 'FAILED'}")
print("=" * 60)

summary_path = os.environ.get("GITHUB_STEP_SUMMARY")

if summary_path:
    try:
        with open(
            summary_path,
            "a",
            encoding="utf-8",
        ) as summary:
            summary.write(
                "## FileWorks Validation Summary\\n\\n"
            )

            summary.write(
                "| Check | Status | Duration |\\n"
                "|---|---|---:|\\n"
            )

            for name, success in results:
                status = "PASS" if success else "FAIL"
                elapsed = timings.get(name, 0)

                summary.write(
                    f"| {name} | {status} | "
                    f"{elapsed:.2f}s |\\n"
                )

            summary.write(
                f"\\n- Total checks: {len(results)}\\n"
                f"- Passed: {passed}\\n"
                f"- Failed: {failed}\\n"
                f"- Total duration: "
                f"{perf_counter() - started:.2f}s\\n"
            )

    except OSError as error:
        print(
            f"WARNING: Cannot write CI summary: {error}",
            flush=True,
        )

raise SystemExit(1 if failed else 0)
