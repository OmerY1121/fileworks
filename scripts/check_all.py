import os
import sys
import argparse
from time import perf_counter
import subprocess
from pathlib import Path
from test_reporting import Report, print_summary, run_rust, run_tests, run_gui
from test_python import run_python_suites
from clippy_checks import clippy_command

ROOT = Path(__file__).resolve().parents[1]
DESKTOP = "desktop/src-tauri/Cargo.toml"

parser = argparse.ArgumentParser()
parser.add_argument("--ci", action="store_true")
parser.add_argument("--gui", action="store_true", help="Include installed Playwright GUI tests")
parser.add_argument("--gui-workers", type=int, choices=(1, 2),
                    help="Override the default GUI worker count (requires --gui)")
args = parser.parse_args()
if args.gui_workers is not None and not args.gui:
    parser.error("--gui-workers requires --gui")

results = []
test_reports = []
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


if not check("Rust toolchain and lint policy", [sys.executable, "-B", "scripts/rust_guard.py"]):
    raise SystemExit(1)

check("Release version consistency", [
    sys.executable, "scripts/check_release_version.py",
])

check("Core formatting", [
    "cargo", "fmt", "--all", "--", "--check",
])

check("Desktop formatting", [
    "cargo", "fmt", "--manifest-path", DESKTOP,
    "--", "--check",
])

javascript_sources = sorted((ROOT / "desktop/ui").rglob("*.js"))
check("Frontend JavaScript syntax", [
    "node", "scripts/check_ui_syntax.cjs", *map(str, javascript_sources),
])

javascript_tests = sorted(
    path
    for folder in ("desktop/tests", "desktop/gui-tests/unit")
    for path in (ROOT / folder).glob("*.test.cjs")
)

def record_tests(report):
    test_reports.append(report)
    results.append((report.name + " tests", report.success))
    timings[report.name + " tests"] = report.elapsed


if not javascript_tests:
    print("ERROR: JavaScript test files are missing")
    record_tests(Report("JavaScript"))
else:
    record_tests(run_tests("JavaScript", [
        "node", "--test", "--test-reporter=tap",
        *[str(path) for path in javascript_tests],
    ], "node"))

for report in run_python_suites():
    record_tests(report)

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

check("Core Clippy", clippy_command("core"))
check("Desktop Clippy", clippy_command("desktop"))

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

record_tests(run_rust())
record_tests(run_rust(desktop=True))
if args.gui:
    # Call the installed Playwright CLI via Node on both Windows and Linux.
    # Never download dependencies implicitly or use an external shell.
    record_tests(run_gui(args.gui_workers))
else:
    test_reports.append(Report("Playwright GUI", attempted=False))

passed = sum(success for _, success in results)
failed = len(results) - passed

print("\n" + "=" * 60)
print("             FILEONAUT VALIDATION SUMMARY")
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
                "## Fileonaut Validation Summary\n\n"
            )

            summary.write(
                "| Check | Status | Duration |\n"
                "|---|---|---:|\n"
            )

            for name, success in results:
                status = "PASS" if success else "FAIL"
                elapsed = timings.get(name, 0)

                summary.write(
                    f"| {name} | {status} | "
                    f"{elapsed:.2f}s |\n"
                )

            summary.write(
                f"\n- Total checks: {len(results)}\n"
                f"- Passed: {passed}\n"
                f"- Failed: {failed}\n"
                f"- Total duration: "
                f"{perf_counter() - started:.2f}s\n"
            )

    except OSError as error:
        print(
            f"WARNING: Cannot write CI summary: {error}",
            flush=True,
        )

tests_ok = print_summary(test_reports)
print(f"OVERALL STATUS: {'PASSED' if not failed and tests_ok else 'FAILED'}")
raise SystemExit(1 if failed or not tests_ok else 0)
