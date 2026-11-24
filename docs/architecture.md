# Architecture

FileWorks separates file processing from user-facing interfaces.

## Core

Located in `src/core`.

- `scanner.rs`: directory traversal and filtering.
- `metadata.rs`: timestamps and filesystem attributes.
- `hashing.rs`: buffered hashing and file verification.
- `comparison.rs`: byte-level file comparison.
- `duplicates.rs`: duplicate detection and reporting.

## Modules

Located in `src/modules`.

Reserved for independent file management features.

## Interface

`src/main.rs` provides the command-line interface.

## Duplicate detection

Files are grouped by size before hashing. Matching hashes
are followed by byte-level comparison.

Reported redundant size is logical size, not guaranteed
recoverable disk space.

## Filesystem handling

File processing is read-only in the current version.

Symbolic links and Windows reparse points are rejected or
skipped when detected. Metadata checks detect some concurrent
file changes but do not provide complete filesystem isolation.

## Dependencies

- sha2: SHA-256 hashing.
- blake3: BLAKE3 hashing.
- libc: Unix file opening flags.
