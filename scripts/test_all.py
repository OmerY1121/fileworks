import re
from time import perf_counter
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

PATTERN = re.compile(
    r"test result: .*?\. "
    r"(\d+) passed; "
    r"(\d+) failed; "
    r"(\d+) ignored; "
    r"(\d+) measured; "
    r"(\d+) filtered out"
)

FIELDS = (
    "passed",
    "failed",
    "ignored",
    "measured",
    "filtered",
)


def run_suite(name, command):
    start = perf_counter()
    print(f"\n{'=' * 48}", flush=True)
    print(f"FILEWORKS {name.upper()} TESTS", flush=True)
    print(f"{'=' * 48}\n", flush=True)

    totals = dict.fromkeys(FIELDS, 0)
    summaries = 0

    process = subprocess.Popen(
        command,
        cwd=ROOT,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        encoding="utf-8",
        errors="replace",
    )

    for line in process.stdout:
        print(line, end="", flush=True)

        match = PATTERN.search(line)

        if match:
            summaries += 1
            for field, value in zip(FIELDS, match.groups()):
                totals[field] += int(value)

    code = process.wait()

    totals["total"] = (
        totals["passed"]
        + totals["failed"]
        + totals["ignored"]
        + totals["measured"]
    )

    totals["success"] = (
        code == 0
        and summaries > 0
        and totals["passed"] > 0
        and totals["failed"] == 0
    )

    totals["elapsed"] = perf_counter() - start
    return totals


core = run_suite(
    "Core",
    ["cargo", "test", "--locked", "--no-fail-fast"],
)

desktop = run_suite(
    "Desktop",
    [
        "cargo", "test", "--locked", "--no-fail-fast",
        "--manifest-path", "desktop/src-tauri/Cargo.toml",
    ],
)

success = core["success"] and desktop["success"]

print("\n" + "=" * 48)
print("          FILEWORKS TEST SUMMARY")
print("=" * 48)
print(f"{'Category':<18}{'Core':>10}{'Desktop':>10}{'Total':>10}")
print("-" * 48)

for key, label in [
    ("total", "Total tests"),
    ("passed", "Passed"),
    ("failed", "Failed"),
    ("ignored", "Ignored"),
    ("measured", "Measured"),
    ("filtered", "Filtered"),
]:
    combined = core[key] + desktop[key]
    print(
        f"{label:<18}"
        f"{core[key]:>10}"
        f"{desktop[key]:>10}"
        f"{combined:>10}"
    )

print("=" * 48)
print(f"Core time    : {core['elapsed']:.2f}s")
print(f"Desktop time : {desktop['elapsed']:.2f}s")
print(f"Total time   : {core['elapsed'] + desktop['elapsed']:.2f}s")
print("=" * 48)
print("CORE:    " + ("PASSED" if core["success"] else "FAILED"))
print("DESKTOP: " + ("PASSED" if desktop["success"] else "FAILED"))
print("STATUS:  " + ("PASSED" if success else "FAILED"))
print("=" * 48)

raise SystemExit(0 if success else 1)
