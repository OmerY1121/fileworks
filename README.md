# FileWorks

FileWorks is a local-first file management and automation suite
under development for Windows. The core also runs on Linux.

## Current version

0.3.0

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

## File operations

- Verified file copying with BLAKE3
- Native file and directory moves without replacement
- Recursive directory copying and batch operations
- Reject, skip, rename and backup-based overwrite policies
- Copy progress, transfer speed and cancellation APIs
- Persistent local JSON operation journal
- File identity and content fingerprint verification
- Recovery inspection for interrupted operations
- Undo for supported copy, move and overwrite operations
- Recoverable cross-volume file move finalization
- Operations CLI with dry-run support

## Operations CLI

Run `fileworks ops --help` for available commands.

## Current limitations

- Windows Recycle Bin integration is not implemented.
- Cross-volume directory moves are not supported.
- Cross-volume file moves require separate finalization.
- Recovery backups are not automatically removed.
- Batch operations can retain partial results.
- Concurrent filesystem changes and sudden power loss
  are not fully protected against.
- Directory moves and batch operations do not support
  complete undo.
- Journal records are stored locally without encryption.

This version is intended for development and testing.
