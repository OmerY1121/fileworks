use fileworks::core::scanner::scan;
use fileworks::core::storage::{
    FileCategory, classify_file, inspect_scanned_file, read_storage_metadata, summarize_allocations,
};
use std::fs;
use std::path::Path;
use tempfile::tempdir;

#[test]
fn classifies_common_file_types() {
    let cases = [
        ("photo.JPG", FileCategory::Image),
        ("movie.mkv", FileCategory::Video),
        ("music.flac", FileCategory::Audio),
        ("report.pdf", FileCategory::Document),
        ("backup.tar.gz", FileCategory::Archive),
        ("setup.exe", FileCategory::Application),
        ("main.rs", FileCategory::Code),
    ];

    for (name, expected) in cases {
        assert_eq!(classify_file(Path::new(name)), expected,);
    }
}

#[test]
fn handles_unknown_and_missing_extensions() {
    for name in ["README", "sample.unknown", ".gitignore"] {
        assert_eq!(classify_file(Path::new(name)), FileCategory::Other,);
    }
}

#[test]
fn reads_storage_metadata() {
    let root = tempdir().unwrap();
    let path = root.path().join("sample.txt");

    fs::write(&path, b"hello").unwrap();

    let info = read_storage_metadata(&path).unwrap();

    assert_eq!(info.path, path);
    assert_eq!(info.logical_bytes, 5);
    assert_eq!(info.category, FileCategory::Document);
    assert!(info.metadata.modified.is_some());
    assert_eq!(fs::read(&path).unwrap(), b"hello");
}

#[test]
fn handles_empty_file() {
    let root = tempdir().unwrap();
    let path = root.path().join("empty.txt");

    fs::write(&path, b"").unwrap();

    let info = read_storage_metadata(path).unwrap();

    assert_eq!(info.logical_bytes, 0);
}

#[test]
fn separate_files_have_separate_identities() {
    let root = tempdir().unwrap();

    let a = root.path().join("a.txt");
    let b = root.path().join("b.txt");

    fs::write(&a, b"same").unwrap();
    fs::write(&b, b"same").unwrap();

    let a = read_storage_metadata(a).unwrap();
    let b = read_storage_metadata(b).unwrap();

    assert_ne!(a.identity, b.identity);

    let summary = summarize_allocations([&a, &b]).unwrap();

    assert_eq!(summary.unique_files, 2);
    assert_eq!(summary.logical_bytes, 8);
    assert_eq!(summary.unique_logical_bytes, 8);
}

#[test]
fn hard_link_allocation_is_counted_once() {
    let root = tempdir().unwrap();

    let a = root.path().join("a.txt");
    let b = root.path().join("b.txt");

    fs::write(&a, b"data").unwrap();
    fs::hard_link(&a, &b).unwrap();

    let a = read_storage_metadata(a).unwrap();
    let b = read_storage_metadata(b).unwrap();

    assert_eq!(a.identity, b.identity);

    let summary = summarize_allocations([&a, &b]).unwrap();

    assert_eq!(summary.file_entries, 2);
    assert_eq!(summary.unique_files, 1);
    assert_eq!(summary.repeated_identity_entries, 1);
    assert_eq!(summary.logical_bytes, 8);
    assert_eq!(summary.unique_logical_bytes, 4);

    assert_eq!(
        summary.known_allocated_bytes,
        u128::from(a.allocated_bytes.unwrap_or(0)),
    );
}

#[test]
fn unknown_allocation_is_not_treated_as_complete() {
    let root = tempdir().unwrap();
    let path = root.path().join("file.txt");

    fs::write(&path, b"data").unwrap();

    let mut info = read_storage_metadata(path).unwrap();
    info.allocated_bytes = None;

    let summary = summarize_allocations([&info]).unwrap();

    assert_eq!(summary.logical_bytes, 4);
    assert_eq!(summary.unknown_allocation_files, 1);
    assert!(!summary.allocation_is_complete());
}

#[test]
fn conflicting_identity_observations_are_rejected() {
    let root = tempdir().unwrap();
    let path = root.path().join("file.txt");

    fs::write(&path, b"data").unwrap();

    let first = read_storage_metadata(path).unwrap();
    let mut second = first.clone();
    second.logical_bytes += 1;

    assert!(summarize_allocations([&first, &second]).is_err());
}

#[test]
fn changed_scan_entry_is_rejected() {
    let root = tempdir().unwrap();
    let path = root.path().join("file.txt");

    fs::write(&path, b"old").unwrap();

    let result = scan(root.path()).unwrap();

    fs::write(&path, b"new content").unwrap();

    assert!(inspect_scanned_file(&result.files[0]).is_err());
}

#[test]
fn removed_scan_entry_is_rejected() {
    let root = tempdir().unwrap();
    let path = root.path().join("file.txt");

    fs::write(&path, b"data").unwrap();

    let result = scan(root.path()).unwrap();

    fs::remove_file(path).unwrap();

    assert!(inspect_scanned_file(&result.files[0]).is_err());
}

#[test]
fn directory_is_rejected_as_file_metadata() {
    let root = tempdir().unwrap();

    assert!(read_storage_metadata(root.path()).is_err());
}

#[test]
fn unchanged_scan_entry_is_accepted() {
    let root = tempdir().unwrap();
    let path = root.path().join("file.txt");

    fs::write(&path, b"data").unwrap();

    let result = scan(root.path()).unwrap();
    let info = inspect_scanned_file(&result.files[0]).unwrap();

    assert_eq!(info.logical_bytes, 4);
    assert_eq!(info.path, path);
}

#[cfg(unix)]
#[test]
fn allocation_matches_filesystem_blocks() {
    use std::os::unix::fs::MetadataExt;

    let root = tempdir().unwrap();
    let path = root.path().join("sparse.bin");

    let file = fs::File::create(&path).unwrap();
    file.set_len(16 * 1024 * 1024).unwrap();
    file.sync_all().unwrap();
    drop(file);

    let info = read_storage_metadata(&path).unwrap();
    let native = fs::metadata(&path).unwrap();

    assert_eq!(info.logical_bytes, 16 * 1024 * 1024);
    assert_eq!(info.allocated_bytes, native.blocks().checked_mul(512),);
}

#[cfg(unix)]
#[test]
fn symbolic_link_metadata_is_rejected() {
    use std::os::unix::fs::symlink;

    let root = tempdir().unwrap();

    let target = root.path().join("target.txt");
    let link = root.path().join("link.txt");

    fs::write(&target, b"data").unwrap();
    symlink(&target, &link).unwrap();

    assert!(read_storage_metadata(link).is_err());
    assert_eq!(fs::read(target).unwrap(), b"data");
}
