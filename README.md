# FileWorks

FileWorks is a local-first file management and automation suite
under development for Windows. The core also runs on Linux.

## Current version

0.5.0

## Features

- Directory scanning and file metadata
- Extension, size and depth filters
- SHA-256 and BLAKE3 file hashing
- Byte-level file comparison
- Duplicate file detection
- Redundant logical size reporting
- Command-line interface

FileWorks supports journaled file operations.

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

## Desktop application

FileWorks Desktop uses Tauri 2 and the existing Rust core.

### Features

- Single and dual-pane file explorer
- File and directory copy, move and rename
- Reject, skip, rename and backup-based overwrite policies
- Operation queue, copy progress and cancellation
- SHA-256 and BLAKE3 tools
- File comparison and duplicate detection
- Persistent operation history, undo and recovery
- Light, dark and system themes
- Windows Explorer context menu integration
- Windows x64 NSIS installer

### Development checks

Run `python3 scripts/check_all.py` to validate both packages.

### Desktop limitations

- Recycle Bin integration is disabled pending Windows validation.
- Explorer context menu integration requires manual registration.
- Windows GUI runtime validation remains pending.
- Desktop operations sharing the same journal are protected by a process lock. External applications and CLI operations are not covered.
- Windows executables are unsigned.

## Archive Studio

Archive Studio provides local archive management through
the desktop application and CLI.

Supported formats:

- ZIP
- TAR
- TAR.GZ
- GZIP

Features:

- Archive creation and extraction
- Inspection and integrity verification
- Content hashing and archive comparison
- Manifest creation and verification
- Archive X-Ray safety analysis
- Extraction simulation
- Compression recommendations
- Operation progress and cancellation

See [Archive Studio documentation](docs/archive-studio.md)
for usage, safety controls and limitations.
