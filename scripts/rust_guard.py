"""Use the reviewed compiler version in validation without changing rustup defaults."""
import argparse
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[1]
PIN = ROOT / "scripts/rust-version.txt"


def version(value):
    value = value.strip()
    if not re.fullmatch(r"1\.[0-9]+\.[0-9]+", value):
        raise ValueError("Expected a stable Rust version such as 1.x.y")
    return value


def compiler():
    fields = subprocess.check_output(["rustc", "--version"], cwd=ROOT, text=True).split()
    if len(fields) < 2 or fields[0] != "rustc":
        raise ValueError("Cannot identify rustc")
    return version(fields[1])


def verify():
    expected = version(PIN.read_text(encoding="utf-8"))
    actual = compiler()
    if actual != expected:
        raise ValueError(f"Rust {expected} required, found {actual}. Check installed toolchains with rustup show.")
    return expected


def install_ci():
    if os.environ.get("GITHUB_ACTIONS") != "true" or not os.environ.get("GITHUB_ENV"):
        raise ValueError("Toolchain installation is restricted to GitHub Actions")
    expected = version(PIN.read_text(encoding="utf-8"))
    subprocess.run(["rustup", "toolchain", "install", expected, "--profile", "minimal",
                    "--component", "rustfmt", "--component", "clippy", "--no-self-update"],
                   cwd=ROOT, check=True)
    os.environ["RUSTUP_TOOLCHAIN"] = expected
    verify()
    with open(os.environ["GITHUB_ENV"], "a", encoding="utf-8") as out:
        print(f"RUSTUP_TOOLCHAIN={expected}", file=out)


def lint_flags(value):
    return bool(re.search(r"(?i)(?:-A\s*|--allow[= ]+)(warnings|clippy[:_]+all)\b|--cap-lints[= ]+(?:allow|warn|force-warn)\b",
                          value.replace("\x1f", " ")))


def lint_source(text):
    return bool(re.search(r"(?m)^\s*#!?\[\s*(?:allow|expect)\s*\([^)]*\b(?:warnings|clippy::all)\b", text))


def audit():
    issues = []
    for key, value in os.environ.items():
        if key in {"RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "CARGO_BUILD_RUSTFLAGS"} or (
                key.startswith("CARGO_TARGET_") and key.endswith("_RUSTFLAGS")):
            if lint_flags(value):
                issues.append(key)
    for name in ["Cargo.toml", "desktop/src-tauri/Cargo.toml"]:
        config = tomllib.loads((ROOT / name).read_text(encoding="utf-8"))
        for group, lint in [("rust", "warnings"), ("clippy", "all")]:
            level = config.get("lints", {}).get(group, {}).get(lint)
            if isinstance(level, dict):
                level = level.get("level")
            if level == "allow":
                issues.append(f"{name} {group}.{lint}")
    for name in [".cargo/config", ".cargo/config.toml", "desktop/src-tauri/.cargo/config.toml"]:
        path = ROOT / name
        if path.is_file():
            cfg = tomllib.loads(path.read_text(encoding="utf-8"))
            for item in [cfg.get("build", {}), *cfg.get("target", {}).values()]:
                flags = item.get("rustflags", [])
                if lint_flags(flags if isinstance(flags, str) else " ".join(flags)):
                    issues.append(name)
    paths = subprocess.check_output(["git", "ls-files", "-z", "--cached", "--others",
                                     "--exclude-standard", "--", "*.rs"], cwd=ROOT)
    for raw in paths.split(b"\0"):
        if raw:
            path = ROOT / os.fsdecode(raw)
            if not path.is_symlink() and path.is_file() and lint_source(path.read_text(encoding="utf-8")):
                issues.append(str(path.relative_to(ROOT)))
    if issues:
        raise ValueError("Broad warning suppression detected in " + ", ".join(issues))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--install-ci", action="store_true")
    args = parser.parse_args()
    try:
        if args.install_ci:
            install_ci()
        print(f"Rust pin verified: {verify()}", flush=True)
        for command in (["cargo", "--version"], ["rustfmt", "--version"], ["cargo", "clippy", "--version"]):
            subprocess.run(command, cwd=ROOT, check=True)
        audit()
        print("Lint policy checks passed.")
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        print(error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
