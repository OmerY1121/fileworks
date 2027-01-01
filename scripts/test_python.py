"""Run selected Python suites and print one combined test summary."""
import argparse
import sys

from test_reporting import print_summary, run_tests

SUITES = {
    "frontend": ("Python frontend", "scripts/check_frontend.py"),
    "reporting": ("Python reporting", "scripts/test_reporting_tests.py"),
    "ci": ("Python CI", "scripts/test_ci_tools.py"),
    "website": ("Python website", "scripts/test_website.py"),
}


def run_python_suites(selected=None):
    # Preserve order and count each requested suite only once.
    keys = SUITES if selected is None else dict.fromkeys(selected)
    return [run_tests(SUITES[key][0], [sys.executable, SUITES[key][1]], "marker")
            for key in keys]


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("suites", nargs="*", metavar="SUITE",
                        help="frontend, reporting, ci, website (default: all)")
    args = parser.parse_args(argv)
    if any(key not in SUITES for key in args.suites):
        parser.error("suite must be frontend, reporting or ci")
    return 0 if print_summary(run_python_suites(args.suites or None)) else 1


if __name__ == "__main__":
    raise SystemExit(main())
