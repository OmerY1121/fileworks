# Changelog

## 0.4.1

### Fixed

- Malformed HTML and duplicate element IDs.
- Missing Operation Queue interface and navigation.
- Missing History and Recovery interfaces.
- Missing frontend script integration.
- Source identity validation in copy plans.
- Source identity validation for queued operations.
- Duplicate operation submissions.
- Concurrent desktop operations using the same journal.

### Improved

- Rust build caching for Linux and Windows.
- Separate validation and release build caches.
- Prebuilt Tauri CLI installation.
- Reduced duplicate CI execution.
- Cancellation of obsolete pull request checks.

### Testing

- Added source replacement regression tests.
- Added cross-process operation lock tests.
- Added eight frontend regression tests.
- Integrated frontend validation into the unified checker.

### Known limitations

- Real Windows GUI validation remains pending.
- Recycle Bin integration remains disabled.
- External filesystem changes are not fully prevented.
- Windows executables remain unsigned.

This is a development prerelease.

## 0.4.0

### Added

- Tauri 2 desktop application.
- Unified Fluent, Professional and Minimalist design.
- Single and dual-pane file explorer.
- File operations with conflict management.
- Operation queue, progress and cancellation.
- Hash tools, file comparison and duplicate detection.
- Operation history, undo and recovery interface.
- Persistent appearance and operation preferences.
- Windows Explorer integration scripts.
- Application icons and Windows NSIS installer.
- Windows and Linux desktop CI.
- Unified code validation and test reporting.

### Testing

- Expected Linux test suite: 297 tests.
- 248 core tests and 49 desktop tests.
- 49 additional tests since v0.3.0.

### Known limitations

- Recycle Bin integration remains disabled.
- Real Windows GUI validation is pending.
- Cross-volume directory moves are unsupported.
- Full batch and directory undo are unsupported.
- Concurrent operations across application instances are unsupported.
- Windows executables are unsigned.

This is a development prerelease.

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
