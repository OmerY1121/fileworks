# Changelog

## 0.4.0

### Added

## 0.3.0

### Added

- Safe file operation planning and dry-run support.
- BLAKE3-verified file copying.
- Native no-replacement file and directory moves.
- Recursive directory copying and batch operations.
- File conflict policies with backup-based overwrite.
- Copy progress and cancellation APIs.
- Persistent operation journal and recovery inspection.
- File identity and fingerprint verification.
- Undo for supported copy, move and overwrite operations.
- Recoverable cross-volume file move finalization.
- Operations CLI.

### Fixed

- Unnecessary allocations detected by Clippy.
- Tracked directory creation validation failure.
- Undo validation for replaced files with identical content.
- Journal placement inside directories being moved.

### Testing

- Expected Linux test suite: 248 tests.
- 170 additional tests since v0.2.0.

### Known limitations

- No Windows Recycle Bin integration.
- No cross-volume directory moves.
- No complete batch or directory undo.
- Cross-volume file moves require separate finalization.
- Full atomicity and crash durability are not guaranteed.

## 0.2.0

### Added

- SHA-256 and BLAKE3 hashing.
- Buffered file reading.
- File metadata checks before and after reading.
- Byte-level file comparison.
- Duplicate detection using file size, hashes and content.
- Redundant logical size reporting.
- Hash, compare and duplicates CLI commands.
- Additional integration and regression tests.

### Changed

- Shared file opening and verification logic.
- Dynamic CLI version test.


## 0.1.0

### Added

- Initial Rust project structure.
- Recursive file and directory scanner.
- File metadata and attribute reporting.
- Extension, size, depth and hidden file filters.
- Command-line interface.
- Scan error reporting.
- Automated unit and integration tests.
- Linux and Windows CI.
- Test result summaries.
- Initial project documentation.
