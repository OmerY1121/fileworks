"""Fast validation for Core changes. Use --merge for recovery regressions."""
import argparse
import os
import subprocess
import sys
from pathlib import Path
from clippy_checks import clippy_command

ROOT = Path(__file__).resolve().parents[1]


def commands(merge=False):
    python = [sys.executable, "-B"]
    yield ["git", "diff", "--check"]
    yield ["git", "diff", "--cached", "--check"]
    yield python + ["scripts/check_release_version.py"]
    yield python + ["scripts/rust_guard.py"]
    yield python + ["scripts/test_python.py"]
    if merge:
        yield python + ["scripts/check_merge.py"]
    else:
        yield ["cargo", "fmt", "--all", "--", "--check"]
        yield clippy_command("core")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--merge", action="store_true")
    args = parser.parse_args()
    env = dict(os.environ, PYTHONDONTWRITEBYTECODE="1", CARGO_INCREMENTAL="0",
               CARGO_PROFILE_DEV_DEBUG="0", CARGO_PROFILE_TEST_DEBUG="0")
    env.setdefault("CARGO_TARGET_DIR", str(ROOT / "target"))
    for command in commands(args.merge):
        print(">", " ".join(command), flush=True)
        result = subprocess.run(command, cwd=ROOT, env=env, check=False)
        if result.returncode:
            return result.returncode
    print("Targeted validation only. Desktop, installer and full regression not run.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
