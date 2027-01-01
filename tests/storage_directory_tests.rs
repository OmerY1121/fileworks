use fileonaut::core::storage::{
    DirectoryFilter, DirectoryReport, FileCategory, FileSort, ScanCancellation, ScanCompletion,
    ScanLimits, analyze_directory,
};
use std::fs;
use std::num::NonZeroUsize;
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};
use tempfile::tempdir;

fn analyze(root: &Path) -> DirectoryReport {
    analyze_directory(root, ScanLimits::default(), &ScanCancellation::new()).unwrap()
}

#[test]
fn aggregates_nested_directory_sizes() {
    let root = tempdir().unwrap();

    fs::create_dir_all(root.path().join("a/b")).unwrap();

    fs::write(root.path().join("a/one.txt"), b"123").unwrap();
    fs::write(root.path().join("a/b/two.txt"), b"4567").unwrap();

    let report = analyze(root.path());

    assert!(report.complete);

    let usage = report.root_usage().unwrap();
    assert_eq!(usage.logical_bytes, 7);
    assert_eq!(usage.file_count, 2);

    let a = report.directory_usage(&root.path().join("a")).unwrap();

    assert_eq!(a.logical_bytes, 7);
    assert_eq!(a.file_count, 2);
    assert_eq!(a.direct_file_count, 1);
}

#[test]
fn separates_direct_and_recursive_file_counts() {
    let root = tempdir().unwrap();

    fs::create_dir(root.path().join("nested")).unwrap();
    fs::write(root.path().join("root.txt"), b"a").unwrap();
    fs::write(root.path().join("nested/child.txt"), b"b").unwrap();

    let report = analyze(root.path());
    let usage = report.root_usage().unwrap();

    assert_eq!(usage.direct_file_count, 1);
    assert_eq!(usage.file_count, 2);
}

#[test]
fn zero_byte_file_does_not_make_directory_empty() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("empty.txt"), b"").unwrap();

    let report = analyze(root.path());

    assert_eq!(report.root_usage().unwrap().logical_bytes, 0);
    assert_eq!(report.root_usage().unwrap().file_count, 1);
    assert!(report.empty_directories.is_empty());
}

#[test]
fn detects_empty_root_directory() {
    let root = tempdir().unwrap();
    let report = analyze(root.path());

    assert!(report.complete);
    assert_eq!(report.empty_directories, vec![root.path().to_path_buf()],);
}

#[test]
fn parent_of_empty_directory_is_not_empty() {
    let root = tempdir().unwrap();
    let child = root.path().join("empty");

    fs::create_dir(&child).unwrap();

    let report = analyze(root.path());

    assert_eq!(report.empty_directories, vec![child]);
}

#[test]
fn aggregates_file_categories() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("a.JPG"), b"123").unwrap();
    fs::write(root.path().join("b.png"), b"1234").unwrap();
    fs::write(root.path().join("c.pdf"), b"12").unwrap();

    let report = analyze(root.path());

    let images = report
        .categories
        .iter()
        .find(|usage| usage.category == FileCategory::Image)
        .unwrap();

    assert_eq!(images.logical_bytes, 7);
    assert_eq!(images.file_count, 2);

    assert_eq!(
        report
            .categories
            .iter()
            .map(|usage| usage.logical_bytes)
            .sum::<u128>(),
        9,
    );
}

#[test]
fn largest_files_are_sorted_with_stable_ties() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("b.txt"), b"1234").unwrap();
    fs::write(root.path().join("a.txt"), b"1234").unwrap();
    fs::write(root.path().join("c.txt"), b"1").unwrap();

    let report = analyze(root.path());

    let files = report
        .query_files(&DirectoryFilter::all(), FileSort::Largest, 0, 3)
        .unwrap();

    assert_eq!(files[0].path, root.path().join("a.txt"));
    assert_eq!(files[1].path, root.path().join("b.txt"));
    assert_eq!(files[2].size, 1);
}

#[test]
fn largest_directories_exclude_report_root() {
    let root = tempdir().unwrap();

    fs::create_dir(root.path().join("a")).unwrap();
    fs::create_dir(root.path().join("b")).unwrap();

    fs::write(root.path().join("a/file"), b"1234").unwrap();
    fs::write(root.path().join("b/file"), b"1").unwrap();

    let report = analyze(root.path());
    let directories = report.largest_directories(2).unwrap();

    assert_eq!(directories.len(), 2);
    assert_eq!(directories[0].path, root.path().join("a"));
    assert_eq!(directories[0].logical_bytes, 4);
}

#[test]
fn combines_category_and_size_filters() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("a.jpg"), b"1234").unwrap();
    fs::write(root.path().join("b.png"), b"1").unwrap();
    fs::write(root.path().join("c.pdf"), b"1234").unwrap();

    let report = analyze(root.path());

    let filter = DirectoryFilter {
        category: Some(FileCategory::Image),
        min_bytes: Some(2),
        max_bytes: Some(4),
        ..DirectoryFilter::all()
    };

    let files = report
        .query_files(&filter, FileSort::Largest, 0, 10)
        .unwrap();

    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, root.path().join("a.jpg"));
    assert_eq!(report.matching_file_count(&filter).unwrap(), 1);
}

#[test]
fn directory_filter_respects_path_boundaries() {
    let root = tempdir().unwrap();

    fs::create_dir(root.path().join("docs")).unwrap();
    fs::create_dir(root.path().join("docs_backup")).unwrap();

    fs::write(root.path().join("docs/a.txt"), b"a").unwrap();
    fs::write(root.path().join("docs_backup/b.txt"), b"b").unwrap();

    let report = analyze(root.path());

    let filter = DirectoryFilter {
        within: Some(root.path().join("docs")),
        ..DirectoryFilter::all()
    };

    assert_eq!(report.matching_file_count(&filter).unwrap(), 1);
}

#[test]
fn filters_files_by_modification_date() {
    let root = tempdir().unwrap();

    let old = fs::File::create(root.path().join("old.txt")).unwrap();

    let cutoff = UNIX_EPOCH + Duration::from_secs(1_600_000_000);

    old.set_times(fs::FileTimes::new().set_modified(cutoff - Duration::from_secs(3600)))
        .unwrap();

    fs::write(root.path().join("new.txt"), b"new").unwrap();

    let report = analyze(root.path());

    let filter = DirectoryFilter {
        modified_before: Some(cutoff),
        ..DirectoryFilter::all()
    };

    let files = report
        .query_files(&filter, FileSort::OldestModified, 0, 10)
        .unwrap();

    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, root.path().join("old.txt"));
}

#[test]
fn unknown_modification_dates_are_sorted_last() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("a.txt"), b"a").unwrap();
    fs::write(root.path().join("b.txt"), b"b").unwrap();

    let mut report = analyze(root.path());
    report.files[0].metadata.modified = None;

    for sort in [FileSort::OldestModified, FileSort::NewestModified] {
        let files = report
            .query_files(&DirectoryFilter::all(), sort, 0, 10)
            .unwrap();

        assert!(files[0].metadata.modified.is_some());
        assert!(files[1].metadata.modified.is_none());
    }
}

#[test]
fn supports_paginated_file_results() {
    let root = tempdir().unwrap();

    for i in 0..5 {
        fs::write(root.path().join(format!("{i}.txt")), b"data").unwrap();
    }

    let report = analyze(root.path());
    let filter = DirectoryFilter::all();

    let first = report.query_files(&filter, FileSort::Path, 0, 2).unwrap();

    let second = report.query_files(&filter, FileSort::Path, 2, 2).unwrap();

    let last = report.query_files(&filter, FileSort::Path, 4, 2).unwrap();

    assert_eq!(first.len(), 2);
    assert_eq!(second.len(), 2);
    assert_eq!(last.len(), 1);
    assert_ne!(first[0].path, second[0].path);
}

#[test]
fn rejects_invalid_filters_and_page_sizes() {
    let root = tempdir().unwrap();
    let report = analyze(root.path());

    let invalid = DirectoryFilter {
        min_bytes: Some(100),
        max_bytes: Some(10),
        ..DirectoryFilter::all()
    };

    assert!(report.matching_file_count(&invalid).is_err());

    assert!(
        report
            .query_files(&invalid, FileSort::Path, 0, 10,)
            .is_err()
    );

    for limit in [0, 1001] {
        assert!(
            report
                .query_files(&DirectoryFilter::all(), FileSort::Path, 0, limit,)
                .is_err()
        );

        assert!(report.largest_directories(limit).is_err());
    }
}

#[test]
fn cancelled_analysis_does_not_claim_empty_directories() {
    let root = tempdir().unwrap();
    let cancellation = ScanCancellation::new();

    cancellation.cancel();

    let report = analyze_directory(root.path(), ScanLimits::default(), &cancellation).unwrap();

    assert_eq!(report.completion, ScanCompletion::Cancelled);
    assert!(!report.complete);
    assert!(report.empty_directories.is_empty());
}

#[test]
fn limited_analysis_reports_partial_totals() {
    let root = tempdir().unwrap();

    for i in 0..5 {
        fs::write(root.path().join(format!("{i}.txt")), b"123").unwrap();
    }

    let limits = ScanLimits {
        max_visited_entries: NonZeroUsize::new(2).unwrap(),
        ..ScanLimits::default()
    };

    let report = analyze_directory(root.path(), limits, &ScanCancellation::new()).unwrap();

    assert_eq!(report.completion, ScanCompletion::EntryLimitReached,);

    assert!(!report.complete);
    assert_eq!(report.root_usage().unwrap().logical_bytes, 6);
    assert_eq!(report.files.len(), 2);
    assert!(report.empty_directories.is_empty());
}

#[cfg(unix)]
#[test]
fn skipped_symlinks_prevent_empty_directory_claims() {
    use std::os::unix::fs::symlink;

    let root = tempdir().unwrap();

    symlink(root.path(), root.path().join("link")).unwrap();

    let report = analyze(root.path());

    assert!(!report.complete);
    assert!(report.empty_directories.is_empty());
    assert_eq!(report.progress.skipped_entries, 1);
}

#[test]
fn hard_links_are_included_in_logical_totals() {
    let root = tempdir().unwrap();

    let first = root.path().join("a.txt");
    let second = root.path().join("b.txt");

    fs::write(&first, b"data").unwrap();
    fs::hard_link(&first, &second).unwrap();

    let report = analyze(root.path());
    let usage = report.root_usage().unwrap();

    assert_eq!(usage.logical_bytes, 8);
    assert_eq!(usage.file_count, 2);
}
