from test_reporting import print_summary, run_rust


if __name__ == "__main__":
    raise SystemExit(0 if print_summary([run_rust()]) else 1)
