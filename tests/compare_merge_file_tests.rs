use fileonaut::core::compare_merge::{
    CompareContext, CompareError, CompareLimits, CompareMode, CompareOptions, CompareOutcome,
    DifferenceRange, compare_binary_files, compare_files,
};
use fileonaut::core::hashing::BUFFER_SIZE;
use fileonaut::core::storage::ScanCancellation;
use std::fs;
use std::path::PathBuf;

fn pair(a: &[u8], b: &[u8]) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let left = temp.path().join("Türkçe-left.bin");
    let right = temp.path().join("right.bin");
    fs::write(&left, a).unwrap();
    fs::write(&right, b).unwrap();
    (temp, left, right)
}

fn context(mode: CompareMode, limits: CompareLimits) -> CompareContext {
    CompareContext::new(CompareOptions { mode, limits }, ScanCancellation::new())
}

fn content() -> CompareContext {
    context(CompareMode::Content, CompareLimits::default())
}

#[test]
fn metadata_match_is_unverified_and_reads_no_payload() {
    let (_temp, a, _) = pair(b"data", b"other");
    let mut ctx = context(CompareMode::Metadata, CompareLimits::default());
    let result = compare_files(&a, &a, &mut ctx).unwrap();
    assert_eq!(result.outcome, CompareOutcome::MetadataMatchUnverified);
    assert!(result.same_identity && result.same_size && result.same_modified);
    assert!(result.left_fingerprint.is_none() && result.right_fingerprint.is_none());
    assert_eq!(ctx.progress().bytes_read, 0);
}

#[test]
fn metadata_size_difference_is_reported_without_hashes() {
    let (_temp, a, b) = pair(b"a", b"bb");
    let mut ctx = context(CompareMode::Metadata, CompareLimits::default());
    let result = compare_files(a, b, &mut ctx).unwrap();
    assert_eq!(result.mode, CompareMode::Metadata);
    assert_eq!(result.outcome, CompareOutcome::Different);
    assert!(!result.same_size);
    assert_eq!(ctx.progress().differences_recorded, 1);
    assert_eq!(ctx.progress().bytes_read, 0);
}

#[test]
fn content_comparison_hashes_both_independent_files() {
    let (_temp, a, b) = pair(b"hello", b"hello");
    let mut ctx = content();
    let result = compare_files(&a, &b, &mut ctx).unwrap();
    assert_eq!(result.outcome, CompareOutcome::IdenticalContent);
    assert!(!result.same_identity);
    let hash = blake3::hash(b"hello").to_hex().to_string();
    assert_eq!(result.left_fingerprint.unwrap().hash, hash);
    assert_eq!(result.right_fingerprint.unwrap().hash, hash);
    assert_eq!(ctx.progress().bytes_read, 10);
    assert_eq!(fs::read(a).unwrap(), b"hello");
    assert_eq!(fs::read(b).unwrap(), b"hello");
}

#[test]
fn content_detects_same_size_difference() {
    let (_temp, a, b) = pair(b"abc", b"axc");
    let mut ctx = content();
    let result = compare_files(a, b, &mut ctx).unwrap();
    assert!(result.same_size);
    assert_eq!(result.outcome, CompareOutcome::Different);
    assert_ne!(
        result.left_fingerprint.unwrap().hash,
        result.right_fingerprint.unwrap().hash
    );
    assert_eq!(ctx.progress().differences_recorded, 1);
}

#[test]
fn content_detects_different_lengths() {
    let (_temp, a, b) = pair(b"a", b"ab");
    let result = compare_files(a, b, &mut content()).unwrap();
    assert!(!result.same_size);
    assert_eq!(result.outcome, CompareOutcome::Different);
}

#[test]
fn content_compares_empty_files() {
    let (_temp, a, b) = pair(b"", b"");
    let mut ctx = content();
    let result = compare_files(a, b, &mut ctx).unwrap();
    assert_eq!(result.outcome, CompareOutcome::IdenticalContent);
    assert_eq!(ctx.progress().bytes_read, 0);
}

#[test]
fn same_identity_is_not_used_to_skip_content_verification() {
    let (temp, a, _) = pair(b"abc", b"");
    let alias = temp.path().join("alias");
    fs::hard_link(&a, &alias).unwrap();
    let mut ctx = content();
    let result = compare_files(a, alias, &mut ctx).unwrap();
    assert!(result.same_identity);
    assert_eq!(result.outcome, CompareOutcome::IdenticalContent);
    assert_eq!(ctx.progress().bytes_read, 6);
}

#[test]
fn content_pair_budget_is_checked_before_payload_reads() {
    let (_temp, a, b) = pair(b"abc", b"def");
    let mut ctx = context(CompareMode::Content, CompareLimits::new(2, 1, 5).unwrap());
    assert!(matches!(
        compare_files(a, b, &mut ctx),
        Err(CompareError::LimitExceeded(_))
    ));
    assert_eq!(ctx.progress().bytes_read, 0);
}

#[test]
fn content_rejects_missing_input() {
    let (temp, a, _) = pair(b"abc", b"");
    let mut ctx = content();
    assert!(compare_files(a, temp.path().join("missing"), &mut ctx).is_err());
    assert_eq!(ctx.progress().bytes_read, 0);
}

#[test]
fn binary_ranges_are_zero_based_and_contiguous() {
    let (_temp, a, b) = pair(b"abcdefg", b"aXXdYfg");
    let mut ctx = content();
    let report = compare_binary_files(a, b, &mut ctx).unwrap();
    assert_eq!(
        report.ranges,
        vec![
            DifferenceRange {
                offset: 1,
                length: 2
            },
            DifferenceRange {
                offset: 4,
                length: 1
            }
        ]
    );
    assert_eq!(report.comparison.outcome, CompareOutcome::Different);
    assert_eq!(ctx.progress().differences_recorded, 2);
}

#[test]
fn binary_merges_ranges_across_chunk_boundaries() {
    let a = vec![0; BUFFER_SIZE * 2 + 1];
    let mut b = a.clone();
    b[BUFFER_SIZE - 1..BUFFER_SIZE + 2].fill(1);
    let (_temp, left, right) = pair(&a, &b);
    let mut ctx = context(
        CompareMode::Content,
        CompareLimits::new(2, 1, (a.len() + b.len()) as u64).unwrap(),
    );
    let report = compare_binary_files(left, right, &mut ctx).unwrap();
    assert_eq!(
        report.ranges,
        vec![DifferenceRange {
            offset: BUFFER_SIZE as u64 - 1,
            length: 3
        }]
    );
    assert_eq!(ctx.progress().bytes_read, (a.len() + b.len()) as u64);
    assert_eq!(
        report.comparison.right_fingerprint.unwrap().hash,
        blake3::hash(&b).to_hex().to_string()
    );
}

#[test]
fn binary_merges_different_overlap_with_trailing_bytes() {
    let (_temp, a, b) = pair(b"abc", b"aXXXX");
    let report = compare_binary_files(a, b, &mut content()).unwrap();
    assert_eq!(
        report.ranges,
        vec![DifferenceRange {
            offset: 1,
            length: 4
        }]
    );
}

#[test]
fn binary_handles_longer_left_and_empty_right() {
    let bytes = vec![1; BUFFER_SIZE + 10];
    let (_temp, a, b) = pair(&bytes, b"");
    let report = compare_binary_files(a, b, &mut content()).unwrap();
    assert_eq!(
        report.ranges,
        vec![DifferenceRange {
            offset: 0,
            length: bytes.len() as u64
        }]
    );
    assert_eq!(report.comparison.right_fingerprint.unwrap().bytes, 0);
}

#[test]
fn binary_identical_files_return_no_ranges() {
    let bytes = vec![7; BUFFER_SIZE + 1];
    let (_temp, a, b) = pair(&bytes, &bytes);
    let mut ctx = content();
    let report = compare_binary_files(a, b, &mut ctx).unwrap();
    assert!(report.ranges.is_empty());
    assert_eq!(report.comparison.outcome, CompareOutcome::IdenticalContent);
    assert_eq!(ctx.progress().differences_recorded, 0);
}

#[test]
fn binary_range_limit_rejects_report_instead_of_truncating() {
    let (_temp, a, b) = pair(b"00000", b"10101");
    let mut ctx = context(CompareMode::Content, CompareLimits::new(2, 2, 10).unwrap());
    assert!(matches!(
        compare_binary_files(a, b, &mut ctx),
        Err(CompareError::LimitExceeded(_))
    ));
    assert_eq!(ctx.progress().differences_recorded, 2);
    assert_eq!(ctx.progress().bytes_read, 10);
}

#[test]
fn binary_pair_budget_rejects_before_payload_reads() {
    let (_temp, a, b) = pair(b"abc", b"abc");
    let mut ctx = context(CompareMode::Content, CompareLimits::new(2, 1, 5).unwrap());
    assert!(matches!(
        compare_binary_files(a, b, &mut ctx),
        Err(CompareError::LimitExceeded(_))
    ));
    assert_eq!(ctx.progress().bytes_read, 0);
}

#[test]
fn binary_metadata_mode_is_rejected() {
    let (_temp, a, b) = pair(b"abc", b"abc");
    let mut ctx = context(CompareMode::Metadata, CompareLimits::default());
    assert!(matches!(
        compare_binary_files(a, b, &mut ctx),
        Err(CompareError::InvalidInput(_))
    ));
    assert_eq!(ctx.progress().entries_seen, 0);
}

#[test]
fn cancelled_comparisons_never_return_success() {
    let (_temp, a, b) = pair(b"abc", b"abc");
    let cancel = ScanCancellation::new();
    cancel.cancel();
    let mut ctx = CompareContext::new(CompareOptions::default(), cancel);
    assert!(matches!(
        compare_files(&a, &b, &mut ctx),
        Err(CompareError::Cancelled)
    ));
    assert!(matches!(
        compare_binary_files(a, b, &mut ctx),
        Err(CompareError::Cancelled)
    ));
    assert_eq!(ctx.progress().bytes_read, 0);
}

#[test]
fn asymmetric_binary_buffers_preserve_the_long_tail() {
    let long = vec![3; BUFFER_SIZE * 2 + 7];
    for n in [0, 1, 17, BUFFER_SIZE - 1] {
        let (_dir, left, right) = pair(&long[..n], &long);
        for (a, b) in [(&left, &right), (&right, &left)] {
            let mut ctx = content();
            let report = compare_binary_files(a, b, &mut ctx).unwrap();
            assert_eq!(
                report.ranges,
                vec![DifferenceRange {
                    offset: n as u64,
                    length: (long.len() - n) as u64
                }]
            );
            assert_eq!(ctx.progress().bytes_read, (long.len() + n) as u64);
        }
    }
}
