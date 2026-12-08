"""Streaming test summaries shared by local validation and CI."""
import json
import os
import platform
import re
import subprocess
from dataclasses import dataclass, field
from pathlib import Path
from time import perf_counter

ROOT = Path(__file__).resolve().parents[1]
FIELDS = ("passed", "failed", "skipped", "filtered", "measured",
          "cancelled", "flaky", "todo", "unreported")
RUST = re.compile(r"^test result: (ok|FAILED)\. (\d+) passed; (\d+) failed; "
                  r"(\d+) ignored; (\d+) measured; (\d+) filtered out(?:;.*)?$")
ANSI = re.compile(r"\x1b\[[0-?]*[ -/]*[@-~]")
MARKER = "FILEWORKS_TEST_COUNTS "


@dataclass
class Report:
    name: str
    counts: dict = field(default_factory=lambda: dict.fromkeys(FIELDS, 0))
    complete: bool = False
    success: bool = False
    elapsed: float = 0.0
    attempted: bool = True

    @property
    def executed(self):
        return sum(self.counts[k] for k in
                   ("passed", "failed", "measured", "cancelled", "flaky"))

    @property
    def reported(self):
        return self.executed + self.counts["skipped"] + self.counts["todo"]

    @property
    def status(self):
        if not self.attempted:
            return "NOT RUN"
        if not self.complete:
            return "INCOMPLETE"
        return "PASS" if self.success else "FAIL"


class Collector:
    def __init__(self, name, kind):
        self.report = Report(name)
        self.kind = kind
        self.summaries = 0
        self.pending = None
        self.invalid = False
        self.node = {}
        self.failed_summary = False

    def feed(self, raw):
        line = ANSI.sub("", raw).strip()
        if self.kind == "rust":
            running = re.fullmatch(r"running (\d+) tests?", line)
            if running:
                if self.pending is not None:
                    self.report.counts["unreported"] += self.pending
                    self.invalid = True
                self.pending = int(running[1])
            match = RUST.fullmatch(line)
            if match:
                status, *values = match.groups()
                values = list(map(int, values))
                for key, value in zip(("passed", "failed", "skipped", "measured", "filtered"), values):
                    self.report.counts[key] += value
                if self.pending is not None and self.pending != sum(values[:4]):
                    self.invalid = True
                    self.report.counts["unreported"] += max(0, self.pending - sum(values[:4]))
                self.pending = None
                self.summaries += 1
                self.failed_summary |= status != "ok"
        elif self.kind == "node":
            match = re.fullmatch(r"# (tests|pass|fail|cancelled|skipped|todo) (\d+)", line)
            if match:
                key = match[1]
                if key in self.node:
                    self.invalid = True
                self.node[key] = int(match[2])
        elif self.kind == "marker" and line.startswith(MARKER):
            try:
                data = json.loads(line[len(MARKER):])
                if not isinstance(data, dict) or set(data) != set(FIELDS):
                    raise ValueError("invalid fields")
                if any(type(value) is not int or value < 0 for value in data.values()):
                    raise ValueError("invalid counts")
                if self.summaries:
                    raise ValueError("duplicate summary")
                self.report.counts.update(data)
                self.summaries += 1
            except (ValueError, TypeError):
                self.invalid = True

    def finish(self, code):
        if self.kind == "node":
            if set(self.node) == {"tests", "pass", "fail", "cancelled", "skipped", "todo"}:
                for src, dst in (("pass", "passed"), ("fail", "failed"),
                                 ("cancelled", "cancelled"), ("skipped", "skipped"), ("todo", "todo")):
                    self.report.counts[dst] = self.node[src]
                self.summaries = 1
                self.invalid |= self.node["tests"] != self.report.reported
            else:
                self.invalid = True
        if self.pending is not None:
            self.report.counts["unreported"] += self.pending
            self.invalid = True
        r = self.report
        r.complete = bool(self.summaries and not self.invalid and not r.counts["unreported"])
        # A failed process can have emitted some valid summaries before aborting.
        # Its totals are still useful, but never imply a full run succeeded.
        if code != 0 and not (r.counts["failed"] or r.counts["cancelled"] or self.failed_summary):
            r.complete = False
        r.success = bool(code == 0 and r.complete and r.counts["passed"] > 0
                         and not r.counts["failed"] and not r.counts["cancelled"]
                         and not self.failed_summary)
        return r


def run_tests(name, command, kind, cwd=ROOT):
    start = perf_counter()
    collector = Collector(name, kind)
    print(f"\n=== {name} tests ===", flush=True)
    try:
        with subprocess.Popen(command, cwd=cwd, stdout=subprocess.PIPE,
                              stderr=subprocess.STDOUT, text=True, encoding="utf-8",
                              errors="replace") as process:
            for line in process.stdout:
                print(line, end="", flush=True)
                collector.feed(line)
            code = process.wait()
    except OSError as error:
        print(f"Unable to start tests: {error}", flush=True)
        code = 1
    report = collector.finish(code)
    report.elapsed = perf_counter() - start
    return report


def run_rust(desktop=False):
    command = ["cargo", "test", "--locked", "--no-fail-fast", "--color", "never"]
    if desktop:
        command += ["--manifest-path", "desktop/src-tauri/Cargo.toml"]
    return run_tests("Desktop & Tauri" if desktop else "Core & CLI", command, "rust")


def gui_command(workers=None):
    command = ["node", "node_modules/@playwright/test/cli.js", "test"]
    if workers is not None:
        if type(workers) is not int or workers not in (1, 2):
            raise ValueError("GUI workers must be 1 or 2")
        command += ["--workers", str(workers)]
    return command


def run_gui(workers=None):
    return run_tests("Playwright GUI", gui_command(workers), "marker",
                     cwd=ROOT / "desktop/gui-tests")


def emit_unittest(result):
    counts = dict.fromkeys(FIELDS, 0)
    counts["failed"] = len(result.failures) + len(result.errors) + len(result.unexpectedSuccesses)
    counts["skipped"] = len(result.skipped)
    counts["todo"] = len(result.expectedFailures)
    counts["passed"] = result.testsRun - counts["failed"] - counts["skipped"] - counts["todo"]
    # unittest may report multiple subtest or fixture errors for one test.
    # An inconsistent report must not be accepted as an exact count.
    print(MARKER + json.dumps(counts), flush=True)


def print_summary(reports):
    attempted = [r for r in reports if r.attempted]
    combined = Report("TOTAL (reported)")
    combined.counts = {key: sum(r.counts[key] for r in attempted) for key in FIELDS}
    combined.complete = bool(attempted and all(r.complete for r in attempted))
    combined.success = bool(attempted and all(r.success for r in attempted))
    combined.elapsed = sum(r.elapsed for r in attempted)
    headers = ("Test group", "Run", "Pass", "Fail", "Skip", "Filter", "Other*", "Unknown*", "Seconds", "Status")
    rows = []
    for r in [*reports, combined]:
        c = r.counts
        other = sum(c[k] for k in ("measured", "cancelled", "flaky", "todo"))
        if r.attempted:
            values = (r.executed, c["passed"], c["failed"], c["skipped"], c["filtered"],
                      other, c["unreported"], f"{r.elapsed:.2f}")
        else:
            values = ("-",) * 8
        rows.append((r.name, *map(str, values), r.status))
    widths = [max(len(x) for x in col) for col in zip(headers, *rows)]
    def format_row(row):
        return "  ".join(v.ljust(w) if i in (0, 9) else v.rjust(w)
                         for i, (v, w) in enumerate(zip(row, widths)))
    print("\n=== FILEWORKS TEST SUMMARY (this invocation only) ===")
    print(format_row(headers))
    print("-" * (sum(widths) + 2 * (len(widths) - 1)))
    for row in rows:
        print(format_row(row))
    print(f"Other*: measured={combined.counts['measured']}, cancelled={combined.counts['cancelled']}, "
          f"flaky={combined.counts['flaky']}, todo/expected failure={combined.counts['todo']}.")
    print("Run = pass + fail + measured + cancelled + flaky; skips and filtered are separate.")
    print("Unknown* = known test count without a final result; additional missing results may be unknown.")
    print("Incomplete rows contain only reported counts, not a full test inventory.")
    print("Platform:", platform.system(), "| Total reported incl. skips/todo:", combined.reported)
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        try:
            with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as stream:
                stream.write("\n## FileWorks test results (this invocation)\n\n")
                stream.write("| " + " | ".join(headers) + " |\n")
                stream.write("|" + "---|" * len(headers) + "\n")
                for row in rows:
                    stream.write("| " + " | ".join(row) + " |\n")
                stream.write("\nIncomplete results are partial; NOT RUN is not a passing test.\n")
        except OSError as error:
            print(f"WARNING: Cannot write CI test summary: {error}")
    return combined.success
