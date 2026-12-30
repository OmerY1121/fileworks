# Development prerelease checklist

Publication is blocked until all planned safety features and native runtime validation pass. A successful CI run does not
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
  Disk tools, Restore files and uninstall using disposable test files.
  Publication requires this runtime validation; disclose any missing evidence
  and keep the candidate unpublished until it is supplied.
- Only after reviewing the results, create the tag that matches `VERSION` and the GitHub
  release with the verified distribution and checksums. Do not publish from
  a failed, incomplete, mismatched or unvalidated CI run.

Publish the approved English and Turkish terms and privacy information before enabling the installer. Present terms acceptance separately from the privacy notice.

Windows binaries are unsigned. SHA-256 verifies distribution integrity, not
publisher identity. No signing credentials or automated public release are
introduced by this preparation.

## v0.7.1 candidate evidence

The previous successful v0.7.0 CI run does not validate v0.7.1. Core now has opt-in per-volume execution, live rollback and explicit retained-original batch recovery. Desktop multi-volume execution remains unavailable. Windows merge copies stage owner, DACL and supported named streams, with native validation still pending. This does not establish complete metadata cloning or automatic whole-transaction recovery. No installer or release is approved by a version metadata check.

## v0.9.0 signed update preparation

- The Windows desktop workflow sets `FILEWORKS_UPDATE_REPO` to `OmerY1121/fileworks-releases`. Use the same value for local builds that check for official updates.
- The Windows workflow uses the public verification key from the signed 0.10.4 release. To rotate it, set `FILEWORKS_UPDATE_PUBLIC_KEYS` to comma-separated raw 32-byte Ed25519 public keys encoded as lowercase hex. Update the workflow default before removing an old key from service. The desktop CI build uses the stable channel. Local builds can set `FILEWORKS_UPDATE_CHANNEL` to `beta` or `stable`. The update control is disabled when the build has no configured keys. Keep private signing keys outside CI build variables, the application and repository.
- After validating the exact Windows x64 installer and version, sign the update manifest on a separate signing machine. Provide both files through the approved release distribution. The update signature authenticates FileWorks update metadata and installer content. Windows Authenticode signing is a separate release decision.
- Rotate keys by distributing a release that trusts the current and next keys. Verify clients with both before switching signing to the next key. Withdraw the old key in a later trusted release after the transition. Validate the removal and wrong-key cases before publication.
- In a disposable Windows 10/11 x64 user profile, install FileWorks, try Explorer file and folder launches including Unicode paths and verify they enter review without writing a package. Install the next signed version, verify both Explorer registrations and launch the new version. Uninstall and verify both verbs disappear. Exercise a tampered installer, mismatched metadata, downgrade and interrupted install before publishing.
- Verify restart recovery after publishing a delivery package using a disposable fixture. For detached sender signatures, use `DeliveryReceipt::to_json` to save canonical receipt bytes, then sign those bytes on a separate signing machine. The recipient uses the signature and a public key obtained independently of the package.
