use fileonaut::core::compare_merge::{
    CompareContext, CompareError, CompareLimits, CompareMode, CompareOptions, FolderComparison,
    FolderEntryKind, FolderEntryOutcome, FolderSort, compare_folders,
};
use fileonaut::core::storage::ScanCancellation;
use std::fs;
use std::path::{Path, PathBuf};

struct Fixture {
    _temp: tempfile::TempDir,
    left: PathBuf,
    right: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let left = root.join("left");
        let right = root.join("right");
        fs::create_dir(&left).unwrap();
        fs::create_dir(&right).unwrap();
        Self {
            _temp: temp,
            left,
            right,
        }
    }

    fn write(&self, root: &Path, name: &str, bytes: &[u8]) {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    fn compare(&self, context: &mut CompareContext) -> FolderComparison {
        compare_folders(&self.left, &self.right, context).unwrap()
    }
}

fn context(mode: CompareMode, limits: CompareLimits) -> CompareContext {
    CompareContext::new(CompareOptions { mode, limits }, ScanCancellation::new())
}

fn content() -> CompareContext {
    context(CompareMode::Content, CompareLimits::default())
}

fn outcome(report: &FolderComparison, path: &str) -> FolderEntryOutcome {
    report
        .entries
        .iter()
        .find(|entry| entry.relative_path == Path::new(path))
        .unwrap()
        .outcome
}

#[test]
fn empty_roots_have_no_entries_and_count_both_roots() {
    let f = Fixture::new();
    let mut ctx = content();
    let report = f.compare(&mut ctx);
    assert!(report.entries.is_empty());
    assert_eq!(report.summary, Default::default());
    assert_eq!(ctx.progress().entries_seen, 2);
    assert_eq!(ctx.progress().bytes_read, 0);
}

#[test]
fn nested_files_and_empty_directories_match() {
    let f = Fixture::new();
    for root in [&f.left, &f.right] {
        f.write(root, "a/b/hello", b"hello");
        fs::create_dir(root.join("empty")).unwrap();
    }
    let mut ctx = content();
    let report = f.compare(&mut ctx);
    assert_eq!(report.summary.both_directories, 3);
    assert_eq!(report.summary.identical_files, 1);
    assert_eq!(
        outcome(&report, "a/b/hello"),
        FolderEntryOutcome::IdenticalContent
    );
    assert_eq!(ctx.progress().entries_seen, 10);
    assert_eq!(ctx.progress().bytes_read, 10);
}

#[test]
fn detects_left_and_right_only_files_without_reading_payloads() {
    let f = Fixture::new();
    f.write(&f.left, "a", b"abc");
    f.write(&f.right, "b", b"def");
    let mut ctx = content();
    let report = f.compare(&mut ctx);
    assert_eq!(report.summary.left_only, 1);
    assert_eq!(report.summary.right_only, 1);
    assert_eq!(report.entries[0].left_bytes, Some(3));
    assert_eq!(report.entries[0].right_bytes, None);
    assert_eq!(ctx.progress().bytes_read, 0);
    assert_eq!(ctx.progress().differences_recorded, 2);
}

#[test]
fn detects_same_size_content_change() {
    let f = Fixture::new();
    f.write(&f.left, "same", b"abc");
    f.write(&f.right, "same", b"xyz");
    let mut ctx = content();
    let report = f.compare(&mut ctx);
    assert_eq!(report.summary.different_files, 1);
    assert_eq!(outcome(&report, "same"), FolderEntryOutcome::Different);
    assert_eq!(ctx.progress().differences_recorded, 1);
    assert_eq!(ctx.progress().bytes_read, 6);
}

#[test]
fn detects_file_directory_conflicts_and_descendants() {
    let f = Fixture::new();
    f.write(&f.left, "conflict", b"abc");
    f.write(&f.right, "conflict/child", b"abc");
    let report = f.compare(&mut content());
    assert_eq!(report.summary.type_mismatches, 1);
    assert_eq!(report.summary.right_only, 1);
    let conflict = &report.entries[0];
    assert_eq!(conflict.left_kind, Some(FolderEntryKind::File));
    assert_eq!(conflict.right_kind, Some(FolderEntryKind::Directory));
    assert_eq!(
        outcome(&report, "conflict"),
        FolderEntryOutcome::TypeMismatch
    );
    assert_eq!(
        outcome(&report, "conflict/child"),
        FolderEntryOutcome::RightOnly
    );
}

#[test]
fn one_sided_empty_directories_are_differences() {
    let f = Fixture::new();
    fs::create_dir(f.left.join("empty")).unwrap();
    let report = f.compare(&mut content());
    assert_eq!(report.summary.left_only, 1);
    assert_eq!(
        report.entries[0].left_kind,
        Some(FolderEntryKind::Directory)
    );
    assert_eq!(report.entries[0].left_bytes, None);
}

#[test]
fn metadata_mode_does_not_claim_content_equality() {
    let f = Fixture::new();
    f.write(&f.left, "a", b"abc");
    f.write(&f.right, "a", b"xyz");
    let time = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    for root in [&f.left, &f.right] {
        fs::File::options()
            .write(true)
            .open(root.join("a"))
            .unwrap()
            .set_modified(time)
            .unwrap();
    }
    let mut ctx = context(CompareMode::Metadata, CompareLimits::default());
    let report = f.compare(&mut ctx);
    assert_eq!(report.summary.metadata_matches, 1);
    assert_eq!(report.summary.identical_files, 0);
    assert_eq!(
        outcome(&report, "a"),
        FolderEntryOutcome::MetadataMatchUnverified
    );
    assert_eq!(ctx.progress().bytes_read, 0);
}

#[test]
fn metadata_mode_detects_size_difference() {
    let f = Fixture::new();
    f.write(&f.left, "a", b"abc");
    f.write(&f.right, "a", b"abcd");
    let mut ctx = context(CompareMode::Metadata, CompareLimits::default());
    assert_eq!(f.compare(&mut ctx).summary.different_files, 1);
    assert_eq!(ctx.progress().bytes_read, 0);
}

#[test]
fn relative_paths_are_sorted_and_exact() {
    let f = Fixture::new();
    for name in ["z", "a", "Türkçe", "Report"] {
        f.write(&f.left, name, b"");
    }
    f.write(&f.right, "report", b"");
    let report = f.compare(&mut content());
    assert!(
        report
            .entries
            .windows(2)
            .all(|pair| pair[0].relative_path < pair[1].relative_path)
    );
    assert_eq!(outcome(&report, "Report"), FolderEntryOutcome::LeftOnly);
    assert_eq!(outcome(&report, "report"), FolderEntryOutcome::RightOnly);
    assert_eq!(outcome(&report, "Türkçe"), FolderEntryOutcome::LeftOnly);
}

#[test]
fn matches_by_relative_path_not_basename() {
    let f = Fixture::new();
    f.write(&f.left, "a/x", b"hello");
    f.write(&f.right, "b/x", b"hello");
    let report = f.compare(&mut content());
    assert_eq!(report.summary.identical_files, 0);
    assert_eq!(report.summary.left_only, 2);
    assert_eq!(report.summary.right_only, 2);
}

#[test]
fn same_root_is_read_only_and_valid() {
    let f = Fixture::new();
    f.write(&f.left, "a", b"hello");
    let mut ctx = content();
    let report = compare_folders(&f.left, &f.left, &mut ctx).unwrap();
    assert_eq!(report.summary.identical_files, 1);
    assert_eq!(fs::read(f.left.join("a")).unwrap(), b"hello");
    assert_eq!(ctx.progress().entries_seen, 4);
}

#[test]
fn entry_limit_is_shared_across_both_trees() {
    let f = Fixture::new();
    f.write(&f.left, "a", b"abc");
    f.write(&f.right, "a", b"abc");
    let mut ctx = context(CompareMode::Content, CompareLimits::new(3, 1, 10).unwrap());
    assert!(matches!(
        compare_folders(&f.left, &f.right, &mut ctx),
        Err(CompareError::LimitExceeded(_))
    ));
    assert_eq!(ctx.progress().entries_seen, 3);
    assert_eq!(ctx.progress().bytes_read, 0);
}

#[test]
fn exact_entry_and_read_budgets_succeed_without_double_counting() {
    let f = Fixture::new();
    f.write(&f.left, "a", b"abc");
    f.write(&f.right, "a", b"abc");
    let mut ctx = context(CompareMode::Content, CompareLimits::new(4, 1, 6).unwrap());
    assert_eq!(f.compare(&mut ctx).summary.identical_files, 1);
    assert_eq!(ctx.progress().entries_seen, 4);
    assert_eq!(ctx.progress().bytes_read, 6);
}

#[test]
fn difference_limit_covers_mismatched_files_and_one_sided_entries() {
    let f = Fixture::new();
    f.write(&f.left, "a", b"abc");
    f.write(&f.right, "a", b"xyz");
    f.write(&f.left, "b", b"");
    let mut ctx = context(CompareMode::Content, CompareLimits::new(10, 1, 10).unwrap());
    assert!(matches!(
        compare_folders(&f.left, &f.right, &mut ctx),
        Err(CompareError::LimitExceeded(_))
    ));
    assert_eq!(ctx.progress().differences_recorded, 1);
}

#[test]
fn read_budget_rejects_a_pair_before_consuming_payload() {
    let f = Fixture::new();
    f.write(&f.left, "a", b"abc");
    f.write(&f.right, "a", b"abc");
    let mut ctx = context(CompareMode::Content, CompareLimits::new(10, 10, 5).unwrap());
    assert!(matches!(
        compare_folders(&f.left, &f.right, &mut ctx),
        Err(CompareError::LimitExceeded(_))
    ));
    assert_eq!(ctx.progress().bytes_read, 0);
}

#[test]
fn pre_cancelled_comparison_never_scans() {
    let f = Fixture::new();
    let cancel = ScanCancellation::new();
    cancel.cancel();
    let mut ctx = CompareContext::new(CompareOptions::default(), cancel);
    assert!(matches!(
        compare_folders(&f.left, &f.right, &mut ctx),
        Err(CompareError::Cancelled)
    ));
    assert_eq!(ctx.progress().entries_seen, 0);
}

#[test]
fn rejects_non_directory_missing_and_relative_roots() {
    let f = Fixture::new();
    f.write(&f.left, "a", b"abc");
    for root in [
        f.left.join("a"),
        f.left.join("missing"),
        PathBuf::from("relative"),
    ] {
        assert!(compare_folders(root, &f.right, &mut content()).is_err());
    }
}

#[cfg(unix)]
#[test]
fn rejects_directory_symlinks_and_symlink_ancestors() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    symlink(&f.right, f.left.join("link")).unwrap();
    assert!(compare_folders(&f.left, &f.right, &mut content()).is_err());
    fs::create_dir(f.right.join("child")).unwrap();
    assert!(compare_folders(f.left.join("link/child"), &f.right, &mut content()).is_err());
}

#[cfg(unix)]
#[test]
fn preserves_non_utf8_relative_names() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    let f = Fixture::new();
    let name = OsString::from_vec(vec![b'a', 0xff]);
    fs::write(f.left.join(&name), b"a").unwrap();
    fs::write(f.right.join(&name), b"a").unwrap();
    let report = f.compare(&mut content());
    assert_eq!(report.entries[0].relative_path, PathBuf::from(name));
    assert_eq!(report.summary.identical_files, 1);
}

#[cfg(windows)]
#[test]
fn rejects_ambiguous_windows_root_and_stream_path() {
    let f = Fixture::new();
    for root in [f.left.join("child."), f.left.join("child:stream")] {
        assert!(matches!(
            compare_folders(root, &f.right, &mut content()),
            Err(CompareError::InvalidInput(_))
        ));
    }
}

#[test]
fn filters_outcomes_and_whole_path_components() {
    let f = Fixture::new();
    f.write(&f.left, "a/x", b"1");
    f.write(&f.left, "ab/x", b"2");
    f.write(&f.right, "a/y", b"3");
    let report = f.compare(&mut content());
    let page = report
        .page(
            Some(FolderEntryOutcome::LeftOnly),
            Some(Path::new("a")),
            FolderSort::PathAscending,
            0,
            10,
        )
        .unwrap();
    assert_eq!(page.total_matches, 1);
    assert_eq!(page.entries[0].relative_path, Path::new("a/x"));
    assert_eq!(report.summary.left_only, 3);
}

#[test]
fn pages_sorted_paths_without_overlap() {
    let f = Fixture::new();
    for name in ["c", "a", "b"] {
        f.write(&f.left, name, b"");
    }
    let report = f.compare(&mut content());
    let a = report
        .page(None, None, FolderSort::PathDescending, 0, 2)
        .unwrap();
    let b = report
        .page(None, None, FolderSort::PathDescending, 2, 2)
        .unwrap();
    assert_eq!(a.total_matches, 3);
    assert_eq!(a.entries[0].relative_path, Path::new("c"));
    assert_eq!(a.entries[1].relative_path, Path::new("b"));
    assert_eq!(b.entries[0].relative_path, Path::new("a"));
    assert!(
        report
            .page(None, None, FolderSort::PathAscending, usize::MAX, 1)
            .unwrap()
            .entries
            .is_empty()
    );
}

#[test]
fn sorts_sizes_and_breaks_ties_by_path() {
    let f = Fixture::new();
    for name in ["z", "a"] {
        f.write(&f.left, name, b"12");
    }
    f.write(&f.left, "b", b"123");
    f.write(&f.right, "r", b"1234");
    let report = f.compare(&mut content());
    let page = report
        .page(None, None, FolderSort::LeftSizeDescending, 0, 10)
        .unwrap();
    let names: Vec<_> = page
        .entries
        .iter()
        .map(|e| e.relative_path.as_path())
        .collect();
    assert_eq!(
        names,
        vec![
            Path::new("b"),
            Path::new("a"),
            Path::new("z"),
            Path::new("r")
        ]
    );
    assert_eq!(
        report
            .page(None, None, FolderSort::RightSizeDescending, 0, 1)
            .unwrap()
            .entries[0]
            .relative_path,
        Path::new("r")
    );
}

#[test]
fn rejects_invalid_page_requests() {
    let f = Fixture::new();
    let report = f.compare(&mut content());
    for limit in [0, 1001] {
        assert!(
            report
                .page(None, None, FolderSort::PathAscending, 0, limit)
                .is_err()
        );
    }
    assert!(
        report
            .page(
                None,
                Some(Path::new("../a")),
                FolderSort::PathAscending,
                0,
                1
            )
            .is_err()
    );
}

#[test]
fn incomplete_scan_never_returns_a_partial_report() {
    let f = Fixture::new();
    f.write(&f.left, "a", b"a");
    f.write(&f.right, "a", b"a");
    f.write(&f.right, "b", b"b");
    let mut ctx = context(CompareMode::Content, CompareLimits::new(4, 10, 10).unwrap());
    assert!(matches!(
        compare_folders(&f.left, &f.right, &mut ctx),
        Err(CompareError::LimitExceeded(_))
    ));
}

#[test]
fn unequal_sizes_need_no_folder_payload_budget() {
    let f = Fixture::new();
    f.write(&f.left, "large", b"a");
    f.write(&f.right, "large", &[0; 8192]);
    let mut ctx = context(CompareMode::Content, CompareLimits::new(4, 1, 1).unwrap());
    let report = f.compare(&mut ctx);
    assert_eq!(report.summary.different_files, 1);
    assert_eq!(ctx.progress().bytes_read, 0);
    assert_eq!(ctx.progress().differences_recorded, 1);
}

#[test]
fn mixed_sizes_still_verify_equal_length_pairs() {
    let f = Fixture::new();
    f.write(&f.left, "a", b"abc");
    f.write(&f.right, "a", b"x");
    f.write(&f.left, "b", b"abc");
    f.write(&f.right, "b", b"abd");
    let mut ctx = context(CompareMode::Content, CompareLimits::new(6, 2, 6).unwrap());
    let report = f.compare(&mut ctx);
    assert_eq!(report.summary.different_files, 2);
    assert_eq!(ctx.progress().bytes_read, 6);
}

#[test]
fn ordered_pages_match_unsorted_fallback() {
    let f = Fixture::new();
    for path in ["data/a", "data/b", "data/c", "other/d"] {
        f.write(&f.left, path, b"left");
    }
    let sorted = f.compare(&mut content());
    let mut shuffled = sorted.clone();
    shuffled.entries.reverse();
    for order in [FolderSort::PathAscending, FolderSort::PathDescending] {
        for offset in [0, 1, 3, usize::MAX] {
            let page = sorted
                .page(
                    Some(FolderEntryOutcome::LeftOnly),
                    Some(Path::new("data")),
                    order,
                    offset,
                    2,
                )
                .unwrap();
            let reference = shuffled
                .page(
                    Some(FolderEntryOutcome::LeftOnly),
                    Some(Path::new("data")),
                    order,
                    offset,
                    2,
                )
                .unwrap();
            assert_eq!(page, reference);
            assert_eq!(page.total_matches, 4);
        }
    }
}
