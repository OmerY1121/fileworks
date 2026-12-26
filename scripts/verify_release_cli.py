"""Smoke-check the exact CLI release binary built by the calling job."""
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def verify(binary):
    exe = str(binary.resolve(strict=True))
    version = (ROOT / "VERSION").read_text(encoding="utf-8").strip()
    output = subprocess.check_output([exe, "--version"], cwd=ROOT, text=True).rstrip("\n")
    if output != f"FileWorks {version}":
        raise ValueError(f"Unexpected CLI version {output!r}")
    print(output, flush=True)
    subprocess.run([exe, "scan", "src", "--ext", "rs", "--list"], cwd=ROOT, check=True)


if __name__ == "__main__":
    verify(Path(sys.argv[1]))
