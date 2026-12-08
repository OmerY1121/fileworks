from test_reporting import print_summary, run_rust


if __name__ == "__main__":
    reports = [run_rust(), run_rust(desktop=True)]
    raise SystemExit(0 if print_summary(reports) else 1)
