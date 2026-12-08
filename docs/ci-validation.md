# Validation and test reporting

Run the complete local validation once from the repository root:

```sh
python3 scripts/check_all.py --ci --gui
```

The GUI option requires the existing Playwright npm dependencies and Chromium.
Without `--gui`, browser tests are explicitly NOT RUN. The desktop CI workflow
keeps its separate GUI jobs on Linux and Windows. `check_all.py --ci` already
runs Core and Desktop Rust tests: do not append `test_all.py` to it. Use
`test_all.py` for Rust-only validation, or `test.py` for Core-only validation.

The final table counts this invocation's actual reported results, not the number
of validation commands or a hard-coded inventory. Skips, filtered tests,
measurement, cancellations, flaky outcomes and TODO/expected failures are
reported separately. Missing or inconsistent summaries are incomplete; an
aborted run can have valid partial totals. A filtered or skipped test is not a
passing test. The per-check timings remain available above the test table.
GitHub Actions validation also writes the test table to its step summary.

## CI baseline and measurement plan

The desktop workflow runs validation and browser tests as independent Linux and
Windows matrix jobs; the Windows build also runs independently on non-PR runs.
Only final distribution promotion waits for both matrices and the build. Validation
includes formatting, JavaScript syntax/unit tests, frontend structure, Clippy,
Core/Desktop Rust tests, release CLI build and smoke tests. GUI runs Chromium.
The manual Core workflow is separate. The test scope is unchanged.

Compare cold and warm validation, GUI and installer durations separately; record
cache-hit status and runner OS. The critical path is the slowest prerequisite
job plus final promotion time, not the sum of parallel jobs. Older runs
used a serial installer job instead. Use actual workflow
results rather than estimates before changing cache or build policies.

## Compact validation builds and GUI execution

The desktop validation matrix shares one absolute `target` directory between
Core and Desktop. Cargo still checks target, feature, profile and dependency
fingerprints; different compilation units are not assumed interchangeable.
The Rust cache uses the Desktop dependency graph once (which currently contains
all Core locked package versions), with a key that also includes the Core
manifest and lockfile. Do not register the same target twice with rust-cache:
its per-workspace cleanup could prune dependencies needed by the other crate.
The Windows build keeps its own release cache and output paths. Its renamed
job may require a fresh cache on the first run.
CI disables incremental compilation for disposable validation runners and
strips dev/test debug information; local Codespaces settings are untouched.
The manual Core workflow uses all-targets Clippy as its compilation check and
runs both release smoke checks directly against the compiled binary.

The GUI CI jobs use two file-level workers against the read-only test server;
Playwright still isolates browser contexts and runs the full suite without
retries. Local runs keep the one-worker configuration unless overridden:

```sh
python3 scripts/check_all.py --ci --gui --gui-workers 2
python3 scripts/test_gui.py --workers 2
```

The standalone GUI runner prints the shared test summary and writes it to
GitHub Actions step summaries. These are per-job counts, not a sum across OSes.
If runner contention or flaky behavior appears, compare with one worker before
adopting the two-worker setting permanently. Compare CI cold/warm runs before
claiming a speedup; the new validation cache key initially requires warming.

## Installer validation and measured CI durations

The Windows build stages an explicitly UNVALIDATED artifact for one day;
repository readers can access this intermediate artifact, so it must not be
used for release or installation. If staging expires, rerun the full workflow,
not just the final job. The official FileWorks-Windows-x64 artifact
is promoted only after the build and both validation/GUI matrices succeed.
The promotion job downloads the exact artifact ID from the build, checks its
contents again, and uploads the verified distribution. Before staging, CI verifies that all staged files are nonempty and covered exactly
once by SHA256SUMS.txt, and checks PE headers (the application must be x64;
NSIS may use an x86 bootstrap). This is not an Authenticode signature check or
an installer execution test. Validation, GUI and installer jobs have generous
45/30/60-minute ceilings respectively (10 minutes for promotion) to prevent runaway runner use; a timeout
fails the job instead of treating unfinished tests as passing.

Use the read-only GitHub CLI locally after a run completes, with explicit run
and attempt numbers, to compare observed timings without adding a runner job:

```sh
gh run list --workflow fileworks-desktop.yml --limit 10
python3 scripts/ci_timings.py CURRENT_RUN_ID --baseline PREVIOUS_RUN_ID
```

Add `--attempt N` / `--baseline-attempt N` for reruns. Partial reruns, failed jobs,
and PRs without an installer do not produce a complete critical-path metric.
The estimate is the longest prerequisite duration plus promotion duration
(or serial installer duration for older runs);
observed elapsed also includes staggered starts and waiting between jobs, but
not the initial queue time. Compare like-for-like runs and inspect cache status
in each job log. Neither metric promises a particular speedup.

`python3 scripts/test_ci_tools.py` tests the artifact verifier and timing parser.
It is included in the unified validation test summary as Python CI.
