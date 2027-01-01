use fileonaut::core::hashing::HashAlgorithm;
use fileonaut::core::scanner::ScanOptions;
use fileonaut::core::storage::{
    AdvancedDuplicateReport, ScanCancellation, ScanCompletion, ScanLimits, find_advanced_duplicates,
};
use std::fs;
use std::num::NonZeroUsize;
use std::path::Path;
use tempfile::tempdir;

fn analyze(root: &Path) -> AdvancedDuplicateReport {
    find_advanced_duplicates(
        &[root.to_path_buf()],
        &ScanOptions::default(),
        ScanLimits::default(),
        HashAlgorithm::Blake3,
        &ScanCancellation::new(),
    )
    .unwrap()
}

#[test]
fn unique_sizes_do_not_require_hashing() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("a"), b"1").unwrap();
    fs::write(root.path().join("b"), b"12").unwrap();
    fs::write(root.path().join("c"), b"123").unwrap();

    let report = analyze(root.path());

    assert!(report.complete);
    assert_eq!(report.scanned_files, 3);
    assert_eq!(report.candidate_files, 0);
    assert_eq!(report.full_hashed_files, 0);
    assert!(report.groups.is_empty());
}

#[test]
fn finds_exact_independent_duplicates() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("a"), b"hello").unwrap();
    fs::write(root.path().join("b"), b"hello").unwrap();

    let report = analyze(root.path());

    assert!(report.complete);
    assert_eq!(report.groups.len(), 1);
    assert_eq!(report.groups[0].copies.len(), 2);
    assert_eq!(report.redundant_logical_bytes(), 5);
    assert_eq!(report.full_hashed_files, 2);
    assert_eq!(report.comparisons, 1);
}

#[test]
fn rejects_same_size_different_contents() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("a"), b"abc").unwrap();
    fs::write(root.path().join("b"), b"xyz").unwrap();

    let report = analyze(root.path());

    assert_eq!(report.full_hashed_files, 2);
    assert!(report.groups.is_empty());
}

#[test]
fn partial_hash_eliminates_different_large_files() {
    let root = tempdir().unwrap();

    let first = vec![0u8; 256 * 1024];
    let mut second = first.clone();
    let mut third = first.clone();

    second[0] = 1;
    *third.last_mut().unwrap() = 2;

    fs::write(root.path().join("a"), first).unwrap();
    fs::write(root.path().join("b"), second).unwrap();
    fs::write(root.path().join("c"), third).unwrap();

    let report = analyze(root.path());

    assert_eq!(report.sampled_files, 3);
    assert_eq!(report.full_hashed_files, 0);
    assert!(report.groups.is_empty());
}

#[test]
fn matching_partial_hash_is_not_proof_of_duplicate() {
    let root = tempdir().unwrap();

    let first = vec![0u8; 256 * 1024];
    let mut second = first.clone();

    second[128 * 1024] = 1;

    fs::write(root.path().join("a"), first).unwrap();
    fs::write(root.path().join("b"), second).unwrap();

    let report = analyze(root.path());

    assert_eq!(report.sampled_files, 2);
    assert_eq!(report.full_hashed_files, 2);
    assert!(report.groups.is_empty());
}

#[test]
fn hard_links_alone_are_not_independent_duplicates() {
    let root = tempdir().unwrap();

    let first = root.path().join("a");
    let second = root.path().join("b");

    fs::write(&first, b"data").unwrap();
    fs::hard_link(first, second).unwrap();

    let report = analyze(root.path());

    assert_eq!(report.candidate_files, 2);
    assert_eq!(report.unique_candidates, 1);
    assert_eq!(report.full_hashed_files, 0);
    assert!(report.groups.is_empty());
    assert_eq!(report.redundant_logical_bytes(), 0);
}

#[test]
fn hard_link_aliases_are_preserved_in_duplicate_groups() {
    let root = tempdir().unwrap();

    let first = root.path().join("a");
    let alias = root.path().join("b");

    fs::write(&first, b"data").unwrap();
    fs::hard_link(&first, alias).unwrap();
    fs::write(root.path().join("c"), b"data").unwrap();

    let report = analyze(root.path());

    let group = &report.groups[0];

    assert_eq!(report.groups.len(), 1);
    assert_eq!(group.copies.len(), 2);
    assert_eq!(report.full_hashed_files, 2);

    assert_eq!(
        group
            .copies
            .iter()
            .map(|copy| copy.paths.len())
            .sum::<usize>(),
        3,
    );

    assert_eq!(group.redundant_logical_bytes(), 4);
}

#[test]
fn finds_duplicates_across_separate_roots() {
    let first = tempdir().unwrap();
    let second = tempdir().unwrap();

    fs::write(first.path().join("a"), b"same").unwrap();
    fs::write(second.path().join("b"), b"same").unwrap();

    let report = find_advanced_duplicates(
        &[first.path().to_path_buf(), second.path().to_path_buf()],
        &ScanOptions::default(),
        ScanLimits::default(),
        HashAlgorithm::Blake3,
        &ScanCancellation::new(),
    )
    .unwrap();

    assert_eq!(report.scanned_files, 2);
    assert_eq!(report.groups.len(), 1);
    assert_eq!(report.groups[0].copies.len(), 2);
}

#[test]
fn overlapping_roots_do_not_create_false_duplicates() {
    let root = tempdir().unwrap();
    let nested = root.path().join("nested");

    fs::create_dir(&nested).unwrap();
    fs::write(nested.join("a"), b"data").unwrap();

    let report = find_advanced_duplicates(
        &[root.path().to_path_buf(), nested],
        &ScanOptions::default(),
        ScanLimits::default(),
        HashAlgorithm::Blake3,
        &ScanCancellation::new(),
    )
    .unwrap();

    assert_eq!(report.scanned_files, 1);
    assert!(report.groups.is_empty());
}

#[test]
fn repeated_roots_are_scanned_once() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("a"), b"data").unwrap();

    let report = find_advanced_duplicates(
        &[root.path().to_path_buf(), root.path().to_path_buf()],
        &ScanOptions::default(),
        ScanLimits::default(),
        HashAlgorithm::Blake3,
        &ScanCancellation::new(),
    )
    .unwrap();

    assert_eq!(report.scanned_files, 1);
    assert!(report.groups.is_empty());
}

#[test]
fn supports_empty_file_duplicates() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("a"), b"").unwrap();
    fs::write(root.path().join("b"), b"").unwrap();

    let report = analyze(root.path());

    assert_eq!(report.groups.len(), 1);
    assert_eq!(report.groups[0].copies.len(), 2);
    assert_eq!(report.redundant_logical_bytes(), 0);
}

#[test]
fn supports_sha256_full_hashing() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("a"), b"hello").unwrap();
    fs::write(root.path().join("b"), b"hello").unwrap();

    let report = find_advanced_duplicates(
        &[root.path().to_path_buf()],
        &ScanOptions::default(),
        ScanLimits::default(),
        HashAlgorithm::Sha256,
        &ScanCancellation::new(),
    )
    .unwrap();

    assert_eq!(
        report.groups[0].hash,
        "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824",
    );
}

#[test]
fn pre_cancelled_analysis_returns_no_groups() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("a"), b"same").unwrap();
    fs::write(root.path().join("b"), b"same").unwrap();

    let cancellation = ScanCancellation::new();
    cancellation.cancel();

    let report = find_advanced_duplicates(
        &[root.path().to_path_buf()],
        &ScanOptions::default(),
        ScanLimits::default(),
        HashAlgorithm::Blake3,
        &cancellation,
    )
    .unwrap();

    assert_eq!(report.completion, ScanCompletion::Cancelled);
    assert!(!report.complete);
    assert!(report.groups.is_empty());
}

#[test]
fn entry_limit_applies_across_all_roots() {
    let first = tempdir().unwrap();
    let second = tempdir().unwrap();

    fs::write(first.path().join("a"), b"same").unwrap();
    fs::write(second.path().join("b"), b"same").unwrap();

    let limits = ScanLimits {
        max_visited_entries: NonZeroUsize::new(1).unwrap(),
        ..ScanLimits::default()
    };

    let report = find_advanced_duplicates(
        &[first.path().to_path_buf(), second.path().to_path_buf()],
        &ScanOptions::default(),
        limits,
        HashAlgorithm::Blake3,
        &ScanCancellation::new(),
    )
    .unwrap();

    assert_eq!(report.completion, ScanCompletion::EntryLimitReached,);

    assert!(!report.complete);
    assert_eq!(report.scanned_files, 1);
}

#[test]
fn respects_file_extension_filters() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("a.txt"), b"same").unwrap();
    fs::write(root.path().join("b.txt"), b"same").unwrap();
    fs::write(root.path().join("c.bin"), b"same").unwrap();

    let options = ScanOptions {
        extensions: vec!["txt".into()],
        ..ScanOptions::default()
    };

    let report = find_advanced_duplicates(
        &[root.path().to_path_buf()],
        &options,
        ScanLimits::default(),
        HashAlgorithm::Blake3,
        &ScanCancellation::new(),
    )
    .unwrap();

    assert_eq!(report.scanned_files, 2);
    assert_eq!(report.filtered_entries, 1);
    assert_eq!(report.groups[0].copies.len(), 2);
    assert!(!report.complete);
}

#[test]
fn rejects_invalid_roots() {
    let root = tempdir().unwrap();

    for roots in [vec![], vec![root.path().join("missing")]] {
        assert!(
            find_advanced_duplicates(
                &roots,
                &ScanOptions::default(),
                ScanLimits::default(),
                HashAlgorithm::Blake3,
                &ScanCancellation::new(),
            )
            .is_err()
        );
    }
}

#[test]
fn duplicate_analysis_is_deterministic_and_read_only() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("b"), b"same").unwrap();
    fs::write(root.path().join("a"), b"same").unwrap();

    let first = analyze(root.path());
    let second = analyze(root.path());

    assert_eq!(first.groups, second.groups);
    assert_eq!(fs::read(root.path().join("a")).unwrap(), b"same");
    assert_eq!(fs::read(root.path().join("b")).unwrap(), b"same");
}
