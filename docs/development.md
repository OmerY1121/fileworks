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

Keep `VERSION`, `Cargo.toml`, `Cargo.lock` and
`CHANGELOG.md` consistent when preparing a release.

## Testing

Integration tests use temporary directories.

Features that depend on Windows-specific behavior require
additional verification on Windows before public release.
