# Changelog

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
