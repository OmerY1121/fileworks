"""One warning policy for targeted checks and full Core/Desktop validation."""
import subprocess
import rust_guard
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def clippy_command(package, tests=()):
    cmd = ["cargo", "clippy", "--locked"]
    if package == "desktop":
        cmd.extend(["--manifest-path", "desktop/src-tauri/Cargo.toml"])
    elif package != "core":
        raise ValueError("Unknown Rust package")
    if tests:
        cmd.append("--lib")
        for test in tests:
            cmd.extend(["--test", test])
    else:
        cmd.append("--all-targets")
    return cmd + ["--", "-D", "warnings"]


def main():
    rust_guard.verify()
    for command in (["rustc", "--version"], ["cargo", "clippy", "--version"],
                    clippy_command("core"), clippy_command("desktop")):
        print(" ".join(command), flush=True)
        result = subprocess.run(command, cwd=ROOT, check=False)
        if result.returncode:
            return result.returncode
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
