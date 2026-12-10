import contextlib
import io
import json
import os
from unittest.mock import patch
import unittest
import sys
from test_python import run_python_suites, main as python_main

from test_reporting import Collector, FIELDS, MARKER, Report, emit_unittest, print_summary, gui_command, run_gui, ROOT


def collect(kind, lines, code=0):
    collector = Collector("fixture", kind)
    for line in lines:
        collector.feed(line)
    return collector.finish(code)


class ReportingTests(unittest.TestCase):
    def test_rust_multiple_targets_and_color(self):
        r = collect("rust", ["running 3 tests", "\x1b[32mtest result: ok. 2 passed; 0 failed; 1 ignored; 0 measured; 5 filtered out; finished in 0.1s\x1b[0m", "running 1 test", "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out"])
        self.assertTrue(r.success)
        self.assertEqual((r.executed, r.reported, r.counts["filtered"]), (3, 4, 5))

    def test_rust_failure(self):
        r = collect("rust", ["running 2 tests", "test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out"], 101)
        self.assertEqual(r.status, "FAIL")
        self.assertEqual(r.counts["failed"], 1)

    def test_rust_abort_after_results(self):
        r = collect("rust", ["running 2 tests", "test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out", "running 5 tests"], 101)
        self.assertEqual(r.status, "INCOMPLETE")
        self.assertEqual((r.executed, r.counts["unreported"]), (2, 5))

    def test_no_output_is_not_a_pass(self):
        self.assertEqual(collect("rust", [], 0).status, "INCOMPLETE")
        self.assertEqual(collect("marker", [], 1).status, "INCOMPLETE")

    def test_node_all_outcomes(self):
        r = collect("node", ["# tests 10", "# pass 5", "# fail 1", "# cancelled 1", "# skipped 2", "# todo 1"], 1)
        self.assertEqual((r.executed, r.reported, r.status), (7, 10, "FAIL"))

    def test_node_missing_or_inconsistent_totals(self):
        self.assertFalse(collect("node", ["# tests 2", "# pass 2"]).complete)
        self.assertFalse(collect("node", ["# tests 3", "# pass 2", "# fail 0", "# cancelled 0", "# skipped 0", "# todo 0"]).complete)

    def test_marker_valid_and_duplicate(self):
        counts = dict.fromkeys(FIELDS, 0)
        counts.update(passed=4, skipped=1, flaky=1)
        marker = MARKER + json.dumps(counts)
        r = collect("marker", [marker])
        self.assertEqual((r.executed, r.reported), (5, 6))
        self.assertFalse(collect("marker", [marker, marker]).complete)
        counts["passed"] = -1
        self.assertFalse(collect("marker", [MARKER + json.dumps(counts)]).complete)

    def test_gui_unreported_is_not_passed(self):
        counts = dict.fromkeys(FIELDS, 0)
        counts.update(passed=5, unreported=2)
        r = collect("marker", [MARKER + json.dumps(counts)], 1)
        self.assertEqual(r.status, "INCOMPLETE")
        self.assertEqual(r.executed, 5)

    def test_gui_default_preserves_full_suite(self):
        self.assertEqual(gui_command(), ["node", "node_modules/@playwright/test/cli.js", "test"])

    def test_gui_worker_override_does_not_filter_tests(self):
        for workers in (1, 2):
            self.assertEqual(gui_command(workers), gui_command() + ["--workers", str(workers)])
        for workers in (0, 3, True, "2"):
            with self.assertRaises(ValueError):
                gui_command(workers)

    def test_gui_uses_shared_summary_and_working_directory(self):
        with patch("test_reporting.run_tests") as run:
            self.assertIs(run_gui(2), run.return_value)
            run.assert_called_once_with("Playwright GUI", gui_command(2), "marker",
                                        cwd=ROOT / "desktop/gui-tests")

    def test_combined_summary_excludes_unrun(self):
        counts = dict.fromkeys(FIELDS, 0)
        counts.update(passed=3)
        r = collect("marker", [MARKER + json.dumps(counts)])
        with patch.dict(os.environ, {"GITHUB_STEP_SUMMARY": ""}), contextlib.redirect_stdout(io.StringIO()) as out:
            self.assertTrue(print_summary([r, Report("GUI", attempted=False)]))
        self.assertIn("NOT RUN", out.getvalue())
        self.assertIn("Total reported incl. skips/todo: 3", out.getvalue())

    def test_python_runner_defaults_to_all_suites(self):
        with patch("test_python.run_tests") as run:
            self.assertEqual(len(run_python_suites()), 4)
            self.assertEqual([call.args[0] for call in run.call_args_list],
                             ["Python frontend", "Python reporting", "Python CI", "Python website"])
            self.assertTrue(all(call.args[1][0] == sys.executable and
                                call.args[2] == "marker" for call in run.call_args_list))

    def test_python_runner_deduplicates_selected_suites(self):
        with patch("test_python.run_tests") as run:
            self.assertEqual(len(run_python_suites(["ci", "reporting", "ci"])), 2)
            self.assertEqual([call.args[0] for call in run.call_args_list],
                             ["Python CI", "Python reporting"])

    def test_python_runner_reports_failure(self):
        with patch("test_python.run_python_suites") as run, patch("test_python.print_summary", return_value=False) as summary:
            self.assertEqual(python_main(["ci", "reporting"]), 1)
            run.assert_called_once_with(["ci", "reporting"])
            summary.assert_called_once_with(run.return_value)


if __name__ == "__main__":
    suite = unittest.defaultTestLoader.loadTestsFromTestCase(ReportingTests)
    result = unittest.TextTestRunner(verbosity=2).run(suite)
    emit_unittest(result)
    raise SystemExit(0 if result.wasSuccessful() else 1)
