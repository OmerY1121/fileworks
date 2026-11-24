# Architecture

FileWorks separates file processing from user-facing interfaces.

## Core

Located in `src/core`.

- `scanner.rs`: directory traversal, filtering and scan results.
- `metadata.rs`: file timestamps and platform-specific attributes.

The core is shared by the CLI and future application modules.

## Modules

Located in `src/modules`.

Independent file management features will be implemented here.

## Interface

`src/main.rs` provides the command-line interface.

## Filesystem handling

The scanner uses native paths and iterative directory traversal.

Symbolic links and Windows reparse points are skipped when
detected. Individual filesystem errors are recorded in the
scan result.

File sizes represent logical size rather than allocated disk
space. Concurrent filesystem changes are not fully isolated.

## Dependencies

The core currently uses the Rust standard library.
