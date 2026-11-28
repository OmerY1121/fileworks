# Development

## Requirements

- Rust stable
- Cargo
- rustfmt
- Clippy
- Python 3

## Checks

    cargo fmt --all -- --check
    cargo check --locked --all-targets
    cargo clippy --locked --all-targets -- -D warnings
    python3 scripts/test.py
    cargo build --locked --release

## Continuous integration

GitHub Actions runs checks on Linux and Windows.

Test summaries are generated for each platform.

## Versioning

FileWorks uses semantic versioning.

Keep the root and desktop package versions, lockfiles,
Tauri configuration, frontend version labels, GUI test
fixtures, README, VERSION and CHANGELOG consistent.

## Testing

Integration tests use temporary directories.

Features that depend on Windows-specific behavior require
additional verification on Windows before public release.

## Unified validation

    python3 scripts/check_all.py

## GUI regression tests

    npm --prefix desktop/gui-tests ci
    npm --prefix desktop/gui-tests exec -- playwright install chromium
    npm --prefix desktop/gui-tests test

## CI performance

Rust validation and browser-based GUI validation run
in parallel on Linux and Windows.

The Windows installer is built after both validation
groups succeed.

Rust and npm dependency caches reduce repeated setup
and compilation work. Validation timings are recorded
in GitHub Actions summaries.
