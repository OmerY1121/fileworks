import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

PATTERN = re.compile(
    r"^test result: (?:ok|FAILED)\. "
    r"(\d+) passed; "
    r"(\d+) failed; "
    r"(\d+) ignored; "
    r"(\d+) measured; "
    r"(\d+) filtered out(?:;.*)?$"
)


def main():
    totals = [0] * 5
    suites = 0

    with subprocess.Popen(
        [
            "cargo", "test",
            "--locked",
            "--no-fail-fast",
            "--color", "never"
        ],
        cwd=ROOT,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        encoding="utf-8",
        errors="replace",
        bufsize=1
    ) as process:

        for line in process.stdout:
            print(line, end="", flush=True)

            match = PATTERN.fullmatch(line.strip())

            if match:
                suites += 1

                for index, value in enumerate(match.groups()):
                    totals[index] += int(value)

        exit_code = process.wait()

    passed, failed, ignored, measured, filtered = totals
    total = passed + failed + ignored + measured

    print()
    print("=" * 42)
    print("       FILEWORKS TEST SUMMARY")
    print("=" * 42)
    print(f"Total tests : {total}")
    print(f"Passed      : {passed}")
    print(f"Failed      : {failed}")
    print(f"Ignored     : {ignored}")
    print(f"Measured    : {measured}")
    print(f"Filtered    : {filtered}")
    print("=" * 42)

    if exit_code != 0 or failed or not suites or not passed:
        print("STATUS: FAILED OR INCOMPLETE")
        return 1

    print("STATUS: ALL EXECUTED TESTS PASSED")
    return 0


if __name__ == "__main__":
    sys.exit(main())
