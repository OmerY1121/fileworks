"""Run the full installed Playwright suite with the shared test summary."""
import argparse
from test_reporting import print_summary, run_gui


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--workers", type=int, choices=(1, 2))
    args = parser.parse_args()
    raise SystemExit(0 if print_summary([run_gui(args.workers)]) else 1)
