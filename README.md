# FileWorks

FileWorks is a local-first file management and automation suite
under development for Windows.

The project currently provides a file scanning engine and a
command-line interface. The core also runs on Linux.

## Current version

0.1.0

## Features

- Recursive directory scanning
- File metadata and size reporting
- Extension, size and depth filters
- Hidden file filtering
- Symbolic link and reparse point handling
- Scan error reporting

Scanning does not modify file contents.

## Build

Requires Rust and Cargo.

    cargo build --release

## Usage

    cargo run -- --help
    cargo run -- --version
    cargo run -- scan .
    cargo run -- scan . --ext pdf --list
    cargo run -- scan . --max-depth 2

## Development

See [development.md](docs/development.md) for development
commands and [architecture.md](docs/architecture.md) for
the project structure.

## Status

Early development. Not intended for production use.

## License

Proprietary software. All rights reserved.
