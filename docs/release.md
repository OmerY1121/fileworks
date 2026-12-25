# Development prerelease checklist

FileWorks 0.8.0 is a development candidate. See the [FileFlow prerelease notes](v0.8.0-release-notes.md) for current evidence. Public beta is blocked until all planned safety features and native runtime validation pass. A successful CI run does not
establish production readiness or replace a real Windows installation test.

## Before publishing

- Close the stage 11 blockers in `docs/v0.7.0-release-gates.md` and review the
  exact implementation and native Windows evidence. Do not publish the original-retention IPC path until native Windows
  and recovery validation pass.

- Verify `VERSION`, both Cargo manifests and lockfiles, Tauri metadata, frontend
  labels, GUI fixture, README and latest changelog using
  `python3 scripts/check_release_version.py`.
- Run `python3 scripts/check_all.py --ci --gui --gui-workers 2` once with
  dependencies installed. Review the actual final test summary; no failed,
  incomplete or unexpectedly skipped suites may be treated as passing.
- Review the Git diff and commit the intended source only. Do not commit local
  tooling, uploads, caches, credentials or generated distributions.
- Run the desktop CI workflow for the exact intended commit (on main or by
  authorized manual dispatch). Require successful Linux and Windows validation,
  GUI, Windows build and final verified promotion jobs.
- Build outputs from the staged UNVALIDATED artifact are not release assets.
  Download only `FileWorks-Windows-x64` from the successful run for that commit.
- Verify the extracted artifact with `python3 scripts/verify_windows_artifacts.py
  <directory>`; record the CI run and commit. Compare actual CI durations with
  a prior completed run using `scripts/ci_timings.py`.
- On a real Windows x64 device, test installation, launching, safe file operations,
  Storage Studio, Recovery Vault and uninstall using disposable test files.
  Public beta requires this runtime validation; disclose any missing evidence
  and keep the candidate unpublished until it is supplied.
- Only after reviewing the results, create the tag that matches `VERSION` and the GitHub
  prerelease with the verified distribution and checksums. Do not publish from
  a failed, incomplete, mismatched or unvalidated CI run.

Windows binaries are unsigned. SHA-256 verifies distribution integrity, not
publisher identity. No signing credentials or automated public release are
introduced by this preparation.

## v0.7.1 candidate evidence

The previous successful v0.7.0 CI run does not validate v0.7.1. Core now has opt-in per-volume execution, live rollback and explicit retained-original batch recovery. Desktop multi-volume execution remains unavailable. Windows merge copies stage owner, DACL and supported named streams, with native validation still pending. This does not establish complete metadata cloning or automatic whole-transaction recovery. No installer or release is approved by a version metadata check.
