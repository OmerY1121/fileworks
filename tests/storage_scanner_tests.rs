use fileonaut::core::scanner::ScanOptions;
use fileonaut::core::storage::{ScanCancellation, ScanCompletion, ScanLimits, scan_with_control};
use std::fs;
use std::num::NonZeroUsize;
use tempfile::tempdir;

fn limits(entries: usize, issues: usize) -> ScanLimits {
    ScanLimits {
        max_visited_entries: NonZeroUsize::new(entries).unwrap(),
        max_recorded_issues: NonZeroUsize::new(issues).unwrap(),
    }
}

#[test]
fn controlled_scan_returns_complete_inventory() {
    let root = tempdir().unwrap();

    fs::create_dir(root.path().join("nested")).unwrap();
    fs::write(root.path().join("a.txt"), b"123").unwrap();
    fs::write(root.path().join("nested/b.txt"), b"4567").unwrap();

    let outcome = scan_with_control(
        root.path(),
        &ScanOptions::default(),
        ScanLimits::default(),
        &ScanCancellation::new(),
        |_| {},
    )
    .unwrap();

    assert!(outcome.is_complete());
    assert_eq!(outcome.completion, ScanCompletion::Finished);
    assert_eq!(outcome.progress.visited_entries, 3);
    assert_eq!(outcome.progress.discovered_files, 2);
    assert_eq!(outcome.progress.discovered_directories, 1);
    assert_eq!(outcome.progress.logical_bytes, 7);
    assert_eq!(outcome.omitted_issues(), 0);
}

#[test]
fn scan_finishes_when_entry_count_equals_limit() {
    let root = tempdir().unwrap();
    fs::write(root.path().join("a.txt"), b"a").unwrap();

    let outcome = scan_with_control(
        root.path(),
        &ScanOptions::default(),
        limits(1, 10),
        &ScanCancellation::new(),
        |_| {},
    )
    .unwrap();

    assert_eq!(outcome.completion, ScanCompletion::Finished);
    assert!(outcome.is_complete());
}

#[test]
fn entry_limit_preserves_partial_results() {
    let root = tempdir().unwrap();

    for i in 0..10 {
        fs::write(root.path().join(format!("{i}.txt")), b"data").unwrap();
    }

    let outcome = scan_with_control(
        root.path(),
        &ScanOptions::default(),
        limits(3, 10),
        &ScanCancellation::new(),
        |_| {},
    )
    .unwrap();

    assert_eq!(outcome.completion, ScanCompletion::EntryLimitReached);
    assert_eq!(outcome.progress.visited_entries, 3);
    assert_eq!(outcome.result.file_count(), 3);
    assert_eq!(outcome.progress.logical_bytes, 12);
    assert!(!outcome.is_complete());
}

#[test]
fn cancellation_before_scan_returns_no_files() {
    let root = tempdir().unwrap();
    fs::write(root.path().join("a.txt"), b"data").unwrap();

    let cancellation = ScanCancellation::new();
    cancellation.cancel();

    let outcome = scan_with_control(
        root.path(),
        &ScanOptions::default(),
        ScanLimits::default(),
        &cancellation,
        |_| {},
    )
    .unwrap();

    assert_eq!(outcome.completion, ScanCompletion::Cancelled);
    assert_eq!(outcome.progress.visited_entries, 0);
    assert_eq!(outcome.result.file_count(), 0);
    assert!(!outcome.is_complete());
}

#[test]
fn progress_callback_can_cancel_scan() {
    let root = tempdir().unwrap();

    for i in 0..10 {
        fs::write(root.path().join(format!("{i}.txt")), b"data").unwrap();
    }

    let cancellation = ScanCancellation::new();
    let mut last_visited = 0;

    let outcome = scan_with_control(
        root.path(),
        &ScanOptions::default(),
        ScanLimits::default(),
        &cancellation,
        |progress| {
            assert!(progress.visited_entries >= last_visited);
            last_visited = progress.visited_entries;

            if progress.visited_entries >= 2 {
                cancellation.cancel();
            }
        },
    )
    .unwrap();

    assert_eq!(outcome.completion, ScanCompletion::Cancelled);
    assert_eq!(outcome.result.file_count(), 2);
    assert_eq!(outcome.progress.visited_entries, 2);
}

#[test]
fn filtered_scan_is_not_full_inventory() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("a.txt"), b"a").unwrap();
    fs::write(root.path().join("b.bin"), b"b").unwrap();

    let options = ScanOptions {
        extensions: vec!["txt".into()],
        ..Default::default()
    };

    let outcome = scan_with_control(
        root.path(),
        &options,
        ScanLimits::default(),
        &ScanCancellation::new(),
        |_| {},
    )
    .unwrap();

    assert_eq!(outcome.completion, ScanCompletion::Finished);
    assert_eq!(outcome.result.file_count(), 1);
    assert_eq!(outcome.result.filtered_entries, 1);
    assert!(!outcome.is_complete());
}

#[test]
fn hard_links_preserve_logical_entries() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("a.txt"), b"data").unwrap();

    fs::hard_link(root.path().join("a.txt"), root.path().join("b.txt")).unwrap();

    let outcome = scan_with_control(
        root.path(),
        &ScanOptions::default(),
        ScanLimits::default(),
        &ScanCancellation::new(),
        |_| {},
    )
    .unwrap();

    assert_eq!(outcome.result.file_count(), 2);
    assert_eq!(outcome.progress.logical_bytes, 8);
}

#[test]
fn controlled_scan_rejects_file_root() {
    let root = tempdir().unwrap();
    let file = root.path().join("file.txt");
    fs::write(&file, b"data").unwrap();

    let error = scan_with_control(
        file,
        &ScanOptions::default(),
        ScanLimits::default(),
        &ScanCancellation::new(),
        |_| {},
    )
    .unwrap_err();

    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
}

#[cfg(unix)]
#[test]
fn skipped_issue_records_are_bounded() {
    use std::os::unix::fs::symlink;

    let root = tempdir().unwrap();

    for i in 0..5 {
        symlink(root.path(), root.path().join(format!("link{i}"))).unwrap();
    }

    let outcome = scan_with_control(
        root.path(),
        &ScanOptions::default(),
        limits(100, 2),
        &ScanCancellation::new(),
        |_| {},
    )
    .unwrap();

    assert_eq!(outcome.completion, ScanCompletion::Finished);
    assert_eq!(outcome.progress.skipped_entries, 5);
    assert_eq!(outcome.result.skipped_entries.len(), 2);
    assert_eq!(outcome.omitted_issues(), 3);
    assert_eq!(outcome.result.file_count(), 0);
    assert!(!outcome.is_complete());
}

#[test]
fn wide_tree_stays_within_entry_budget() {
    let root = tempdir().unwrap();
    for index in 0..256 {
        let dir = root.path().join(format!("dir-{index}"));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("file"), b"data").unwrap();
    }
    let outcome = scan_with_control(
        root.path(),
        &ScanOptions::default(),
        limits(64, 4),
        &ScanCancellation::new(),
        |_| {},
    )
    .unwrap();
    assert_eq!(outcome.completion, ScanCompletion::EntryLimitReached);
    assert_eq!(outcome.progress.visited_entries, 64);
    assert!(!outcome.is_complete());
    assert!(outcome.result.file_count() <= 64);
}
