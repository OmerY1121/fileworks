import sys
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DESKTOP = "desktop/src-tauri/Cargo.toml"

results = []


def check(name, command):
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

check("Frontend regression tests", [
    sys.executable, "scripts/check_frontend.py",
])

check("Core compilation", [
    "cargo", "check", "--locked", "--all-targets",
])

check("Desktop compilation", [
    "cargo", "check", "--locked",
    "--manifest-path", DESKTOP, "--all-targets",
])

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
    print(f"{name:<46} {'PASSED' if success else 'FAILED'}")

print("-" * 60)
print(f"Total checks : {len(results)}")
print(f"Passed       : {passed}")
print(f"Failed       : {failed}")
print("=" * 60)
print(f"STATUS: {'PASSED' if failed == 0 else 'FAILED'}")
print("=" * 60)

raise SystemExit(1 if failed else 0)
