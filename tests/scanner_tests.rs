use fileworks::core::scanner::scan;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> Self {
        loop {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);

            let path =
                std::env::temp_dir().join(format!("fileworks-test-{}-{}", std::process::id(), id));

            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    continue;
                }
                Err(error) => panic!("{error}"),
            }
        }
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn scans_empty_directory() {
    let root = TestDirectory::new();
    let result = scan(&root.0).unwrap();

    assert_eq!(result.file_count(), 0);
    assert_eq!(result.directory_count, 0);
    assert_eq!(result.total_size, 0);
    assert!(result.errors.is_empty());
}

#[test]
fn scans_nested_directories() {
    let root = TestDirectory::new();

    fs::create_dir_all(root.0.join("a/b")).unwrap();
    fs::write(root.0.join("first.txt"), b"12345").unwrap();
    fs::write(root.0.join("a/second.txt"), b"123").unwrap();
    fs::write(root.0.join("a/b/third.bin"), b"12").unwrap();

    let result = scan(&root.0).unwrap();

    assert_eq!(result.file_count(), 3);
    assert_eq!(result.directory_count, 2);
    assert_eq!(result.total_size, 10);
    assert!(result.errors.is_empty());
}

#[test]
fn detects_file_extensions() {
    let root = TestDirectory::new();

    fs::write(root.0.join("document.pdf"), b"data").unwrap();

    let result = scan(&root.0).unwrap();

    assert_eq!(
        result.files[0].extension.as_deref(),
        Some(OsStr::new("pdf"))
    );
}

#[test]
fn handles_extensionless_files() {
    let root = TestDirectory::new();

    fs::write(root.0.join("README"), b"data").unwrap();

    let result = scan(&root.0).unwrap();

    assert_eq!(result.file_count(), 1);
    assert!(result.files[0].extension.is_none());
}

#[test]
fn handles_unicode_file_names() {
    let root = TestDirectory::new();
    let path = root.0.join("Ölçüm_文件.txt");

    fs::write(&path, b"data").unwrap();

    let result = scan(&root.0).unwrap();

    assert_eq!(result.file_count(), 1);
    assert_eq!(result.files[0].path, path);
}

#[test]
fn rejects_missing_directory() {
    let root = TestDirectory::new();
    let error = scan(root.0.join("missing")).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

#[test]
fn rejects_regular_file_as_root() {
    let root = TestDirectory::new();
    let path = root.0.join("file.txt");

    fs::write(&path, b"data").unwrap();

    let error = scan(path).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn preserves_original_files() {
    let root = TestDirectory::new();
    let path = root.0.join("original.txt");

    fs::write(&path, b"original content").unwrap();

    scan(&root.0).unwrap();

    assert_eq!(fs::read(&path).unwrap(), b"original content");
}

#[test]
fn returns_sorted_results() {
    let root = TestDirectory::new();

    fs::write(root.0.join("z.txt"), b"z").unwrap();
    fs::write(root.0.join("a.txt"), b"a").unwrap();

    let result = scan(&root.0).unwrap();

    assert!(result.files[0].path < result.files[1].path);
}

#[cfg(unix)]
#[test]
fn skips_symbolic_link_cycles() {
    use std::os::unix::fs::symlink;

    let root = TestDirectory::new();

    fs::write(root.0.join("file.txt"), b"data").unwrap();
    symlink(&root.0, root.0.join("loop")).unwrap();

    let result = scan(&root.0).unwrap();

    assert_eq!(result.file_count(), 1);
    assert_eq!(result.skipped_entries.len(), 1);
    assert!(result.errors.is_empty());
}

#[test]
fn reads_file_timestamps() {
    let root = TestDirectory::new();
    let path = root.0.join("timestamps.txt");

    fs::write(&path, b"data").unwrap();

    let expected = fs::metadata(&path).unwrap();
    let result = scan(&root.0).unwrap();
    let entry = &result.files[0];

    assert_eq!(entry.metadata.created, expected.created().ok());
    assert_eq!(entry.metadata.modified, expected.modified().ok());
    assert_eq!(entry.metadata.accessed, expected.accessed().ok());
}

#[test]
fn reads_file_attributes() {
    let root = TestDirectory::new();
    let path = root.0.join("normal.txt");

    fs::write(&path, b"data").unwrap();

    let expected = fs::metadata(&path).unwrap();
    let result = scan(&root.0).unwrap();
    let entry = &result.files[0];

    assert!(!entry.metadata.hidden);

    assert_eq!(entry.metadata.readonly, expected.permissions().readonly());
}

#[cfg(unix)]
#[test]
fn detects_hidden_files() {
    let root = TestDirectory::new();

    fs::write(root.0.join(".hidden"), b"data").unwrap();

    let result = scan(&root.0).unwrap();

    assert_eq!(result.file_count(), 1);
    assert!(result.files[0].metadata.hidden);
}

#[test]
fn limits_scan_to_root_directory() {
    use fileworks::core::scanner::{ScanOptions, scan_with_options};

    let root = TestDirectory::new();

    fs::create_dir(root.0.join("nested")).unwrap();
    fs::write(root.0.join("root.txt"), b"root").unwrap();
    fs::write(root.0.join("nested/child.txt"), b"child").unwrap();

    let options = ScanOptions {
        max_depth: Some(0),
        ..Default::default()
    };

    let result = scan_with_options(&root.0, &options).unwrap();

    assert_eq!(result.file_count(), 1);
    assert_eq!(result.directory_count, 0);
    assert_eq!(result.filtered_entries, 1);
    assert_eq!(result.total_size, 4);
}

#[test]
fn respects_maximum_scan_depth() {
    use fileworks::core::scanner::{ScanOptions, scan_with_options};

    let root = TestDirectory::new();

    fs::create_dir_all(root.0.join("a/b")).unwrap();
    fs::write(root.0.join("root.txt"), b"1").unwrap();
    fs::write(root.0.join("a/child.txt"), b"2").unwrap();
    fs::write(root.0.join("a/b/deep.txt"), b"3").unwrap();

    let options = ScanOptions {
        max_depth: Some(1),
        ..Default::default()
    };

    let result = scan_with_options(&root.0, &options).unwrap();

    assert_eq!(result.file_count(), 2);
    assert_eq!(result.directory_count, 1);
    assert_eq!(result.filtered_entries, 1);
}

#[test]
fn filters_extensions_case_insensitively() {
    use fileworks::core::scanner::{ScanOptions, scan_with_options};

    let root = TestDirectory::new();

    fs::write(root.0.join("first.txt"), b"1").unwrap();
    fs::write(root.0.join("second.TXT"), b"2").unwrap();
    fs::write(root.0.join("third.pdf"), b"3").unwrap();
    fs::write(root.0.join("README"), b"4").unwrap();

    let options = ScanOptions {
        extensions: vec!["txt".into()],
        ..Default::default()
    };

    let result = scan_with_options(&root.0, &options).unwrap();

    assert_eq!(result.file_count(), 2);
    assert_eq!(result.filtered_entries, 2);
}

#[test]
fn filters_file_sizes_inclusively() {
    use fileworks::core::scanner::{ScanOptions, scan_with_options};

    let root = TestDirectory::new();

    fs::write(root.0.join("small.txt"), b"1").unwrap();
    fs::write(root.0.join("minimum.txt"), b"123").unwrap();
    fs::write(root.0.join("maximum.txt"), b"12345").unwrap();
    fs::write(root.0.join("large.txt"), b"123456").unwrap();

    let options = ScanOptions {
        min_size: Some(3),
        max_size: Some(5),
        ..Default::default()
    };

    let result = scan_with_options(&root.0, &options).unwrap();

    assert_eq!(result.file_count(), 2);
    assert_eq!(result.total_size, 8);
    assert_eq!(result.filtered_entries, 2);
}

#[test]
fn rejects_invalid_size_range() {
    use fileworks::core::scanner::{ScanOptions, scan_with_options};

    let root = TestDirectory::new();

    let options = ScanOptions {
        min_size: Some(100),
        max_size: Some(10),
        ..Default::default()
    };

    let error = scan_with_options(&root.0, &options).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
}

#[cfg(unix)]
#[test]
fn excludes_hidden_files_and_directories() {
    use fileworks::core::scanner::{ScanOptions, scan_with_options};

    let root = TestDirectory::new();

    fs::create_dir(root.0.join(".hidden_dir")).unwrap();
    fs::write(root.0.join(".hidden_file"), b"secret").unwrap();
    fs::write(root.0.join(".hidden_dir/file.txt"), b"data").unwrap();
    fs::write(root.0.join("visible.txt"), b"visible").unwrap();

    let options = ScanOptions {
        include_hidden: false,
        ..Default::default()
    };

    let result = scan_with_options(&root.0, &options).unwrap();

    assert_eq!(result.file_count(), 1);
    assert_eq!(result.directory_count, 0);
    assert_eq!(result.filtered_entries, 2);
}
