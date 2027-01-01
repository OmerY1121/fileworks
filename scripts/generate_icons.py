"""Compatibility entry point for the desktop icon packager."""
import subprocess
from pathlib import Path

if __name__ == "__main__":
    subprocess.run(["node", str(Path(__file__).with_suffix(".cjs"))], check=True)
