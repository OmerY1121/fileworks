# FileWorks

FileWorks is a local-first file management and automation suite
under development for Windows. The core also runs on Linux.

## Current version

0.2.0

## Features

- Directory scanning and file metadata
- Extension, size and depth filters
- SHA-256 and BLAKE3 file hashing
- Byte-level file comparison
- Duplicate file detection
- Redundant logical size reporting
- Command-line interface

File operations are currently read-only.

## Build

Requires Rust and Cargo.

    cargo build --release

## Usage

    cargo run -- --help
    cargo run -- --version
    cargo run -- scan .
    cargo run -- hash document.pdf
    cargo run -- hash document.pdf --algorithm sha256
    cargo run -- compare first.zip second.zip
    cargo run -- duplicates .
    cargo run -- duplicates . --ext pdf

## Development

See [development.md](docs/development.md) and
[architecture.md](docs/architecture.md).

## Status

Early development. Not intended for production use.

## License

Proprietary software. All rights reserved.
