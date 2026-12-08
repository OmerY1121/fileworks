use fileworks::core::hashing::HashAlgorithm;
use fileworks::core::scanner::ScanOptions;
use fileworks::core::storage::{
    PhotoSearchLimits, ScanCancellation, ScanLimits, analyze_directory_with_options,
    find_advanced_duplicates, find_similar_photos_with_options,
};
use std::fs;
use tempfile::tempdir;

fn options() -> ScanOptions {
    ScanOptions {
        excluded_directory_names: vec!["ignored".into()],
        ..ScanOptions::default()
    }
}

#[test]
fn excluded_subtree_is_not_walked_and_report_is_partial() {
    let root = tempdir().unwrap();
    fs::create_dir_all(root.path().join("IGNORED/nested")).unwrap();
    fs::write(root.path().join("IGNORED/nested/secret.txt"), b"secret").unwrap();
    fs::write(root.path().join("keep.txt"), b"keep").unwrap();
    let report = analyze_directory_with_options(
        root.path(),
        &options(),
        ScanLimits::default(),
        &ScanCancellation::new(),
    )
    .unwrap();
    assert!(!report.complete);
    assert_eq!(report.filtered_entries, 1);
    assert_eq!(report.files.len(), 1);
    assert_eq!(report.directories.len(), 1);
    assert_eq!(
        report.scan_options.excluded_directory_names,
        vec!["ignored"]
    );
}

#[test]
fn exact_directory_names_do_not_exclude_files_or_prefixes() {
    let root = tempdir().unwrap();
    fs::create_dir(root.path().join("ignored-more")).unwrap();
    fs::write(root.path().join("ignored"), b"file").unwrap();
    fs::write(root.path().join("ignored-more/keep.txt"), b"keep").unwrap();
    let report = analyze_directory_with_options(
        root.path(),
        &options(),
        ScanLimits::default(),
        &ScanCancellation::new(),
    )
    .unwrap();
    assert!(report.complete);
    assert_eq!(report.files.len(), 2);
}

#[test]
fn invalid_exclusions_fail_before_scanning() {
    let root = tempdir().unwrap();
    for names in [
        vec!["..".into()],
        vec!["a/b".into()],
        vec!["a\\b".into()],
        vec!["x".repeat(256)],
        vec!["x".into(); 65],
    ] {
        let options = ScanOptions {
            excluded_directory_names: names,
            ..ScanOptions::default()
        };
        let error = analyze_directory_with_options(
            root.path(),
            &options,
            ScanLimits::default(),
            &ScanCancellation::new(),
        )
        .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    }
}

#[test]
fn duplicate_scan_reuses_policy_and_is_partial() {
    let root = tempdir().unwrap();
    fs::create_dir(root.path().join("ignored")).unwrap();
    let content = vec![42_u8; 128 * 1024];
    fs::write(root.path().join("ignored/a.bin"), &content).unwrap();
    fs::write(root.path().join("b.bin"), &content).unwrap();
    let cancel = ScanCancellation::new();
    let report =
        analyze_directory_with_options(root.path(), &options(), ScanLimits::default(), &cancel)
            .unwrap();
    let duplicates = find_advanced_duplicates(
        std::slice::from_ref(&report.root),
        &report.scan_options,
        ScanLimits::default(),
        HashAlgorithm::Blake3,
        &cancel,
    )
    .unwrap();
    assert!(!duplicates.complete);
    assert_eq!(duplicates.filtered_entries, 1);
    assert!(duplicates.groups.is_empty());
}

#[test]
fn photo_scan_does_not_decode_excluded_files() {
    let root = tempdir().unwrap();
    fs::create_dir(root.path().join("ignored")).unwrap();
    fs::write(root.path().join("ignored/bad.png"), b"not an image").unwrap();
    let cancel = ScanCancellation::new();
    let report =
        analyze_directory_with_options(root.path(), &options(), ScanLimits::default(), &cancel)
            .unwrap();
    let photos = find_similar_photos_with_options(
        &report.root,
        &report.scan_options,
        ScanLimits::default(),
        PhotoSearchLimits::default(),
        &cancel,
    )
    .unwrap();
    assert!(!photos.is_complete());
    assert_eq!(photos.attempted_photos, 0);
    assert_eq!(photos.decode_errors, 0);
}
