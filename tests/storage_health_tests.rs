use fileworks::core::hashing::HashAlgorithm;
use fileworks::core::scanner::ScanOptions;
use fileworks::core::storage::{
    AdvancedDuplicateReport, AssessmentUnavailable, DirectoryReport, ScanCancellation, ScanLimits,
    ScoreLevel, SpaceScope, VolumeSpace, analyze_directory, assess_capacity_health,
    assess_duplicate_health, find_advanced_duplicates,
};
use std::fs;
use std::path::Path;
use tempfile::tempdir;

fn space(total: u64, free: u64, available: u64) -> VolumeSpace {
    VolumeSpace {
        total_bytes: total,
        free_bytes: free,
        available_bytes: available,
        scope: SpaceScope::Filesystem,
    }
}

fn analyze(root: &Path) -> (DirectoryReport, AdvancedDuplicateReport) {
    let root = fs::canonicalize(root).unwrap();
    let cancellation = ScanCancellation::new();

    let directory = analyze_directory(&root, ScanLimits::default(), &cancellation).unwrap();

    let duplicates = find_advanced_duplicates(
        &[root],
        &ScanOptions::default(),
        ScanLimits::default(),
        HashAlgorithm::Blake3,
        &cancellation,
    )
    .unwrap();

    (directory, duplicates)
}

#[test]
fn full_disk_receives_zero_capacity_score() {
    let result = assess_capacity_health(&space(1000, 0, 0)).unwrap();

    assert_eq!(result.score.points, 0);
    assert_eq!(result.score.level, ScoreLevel::Low);
}

#[test]
fn ten_percent_free_receives_fifty_points() {
    let result = assess_capacity_health(&space(1000, 100, 100)).unwrap();

    assert_eq!(result.score.points, 50);
    assert_eq!(result.score.level, ScoreLevel::NeedsAttention,);
}

#[test]
fn adequate_free_space_is_capped_at_one_hundred() {
    for free in [200, 500, 1000] {
        let result = assess_capacity_health(&space(1000, free, free)).unwrap();

        assert_eq!(result.score.points, 100);
        assert_eq!(result.score.level, ScoreLevel::Good);
    }
}

#[test]
fn capacity_score_uses_available_not_total_free_space() {
    let result = assess_capacity_health(&space(1000, 250, 100)).unwrap();

    assert_eq!(result.score.points, 50);
    assert_eq!(result.available_bytes, 100);
}

#[test]
fn invalid_capacity_does_not_generate_score() {
    for invalid in [space(0, 0, 0), space(100, 200, 50), space(100, 50, 60)] {
        assert_eq!(
            assess_capacity_health(&invalid).unwrap_err(),
            AssessmentUnavailable::InvalidCapacity,
        );
    }
}

#[test]
fn ambiguous_quota_is_not_presented_as_disk_health() {
    let mut input = space(1000, 500, 100);

    input.scope = SpaceScope::CallerMayBeQuotaLimited;

    assert_eq!(
        assess_capacity_health(&input).unwrap_err(),
        AssessmentUnavailable::QuotaAmbiguous,
    );
}

#[test]
fn caller_limited_scope_remains_visible() {
    let mut input = space(1000, 200, 200);

    input.scope = SpaceScope::CallerMayBeQuotaLimited;

    let result = assess_capacity_health(&input).unwrap();

    assert_eq!(result.score.points, 100);

    assert_eq!(result.scope, SpaceScope::CallerMayBeQuotaLimited,);
}

#[test]
fn score_level_boundaries_are_consistent() {
    for (free, points, level) in [
        (98, 49, ScoreLevel::Low),
        (100, 50, ScoreLevel::NeedsAttention),
        (158, 79, ScoreLevel::NeedsAttention),
        (160, 80, ScoreLevel::Good),
    ] {
        let result = assess_capacity_health(&space(1000, free, free)).unwrap();

        assert_eq!(result.score.points, points);
        assert_eq!(result.score.level, level);
    }
}

#[test]
fn inventory_without_duplicates_receives_full_score() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("a"), b"abc").unwrap();
    fs::write(root.path().join("b"), b"hello").unwrap();

    let (directory, duplicates) = analyze(root.path());

    let result = assess_duplicate_health(&directory, &duplicates).unwrap();

    assert_eq!(result.score.points, 100);
    assert_eq!(result.redundant_logical_bytes, 0);
    assert_eq!(result.duplicate_groups, 0);
}

#[test]
fn duplicate_ratio_and_score_are_calculated_correctly() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("a"), b"hello").unwrap();
    fs::write(root.path().join("b"), b"hello").unwrap();
    fs::write(root.path().join("c"), b"1234567890").unwrap();

    let (directory, duplicates) = analyze(root.path());

    let result = assess_duplicate_health(&directory, &duplicates).unwrap();

    assert_eq!(result.inventory_logical_bytes, 20);
    assert_eq!(result.redundant_logical_bytes, 5);
    assert_eq!(result.duplicate_groups, 1);
    assert_eq!(result.score.points, 17);

    assert!((result.redundant_percent - 25.0).abs() < 1e-9);
}

#[test]
fn high_duplicate_pressure_is_clamped_to_zero() {
    let root = tempdir().unwrap();

    for name in ["a", "b", "c"] {
        fs::write(root.path().join(name), b"hello").unwrap();
    }

    let (directory, duplicates) = analyze(root.path());

    let result = assess_duplicate_health(&directory, &duplicates).unwrap();

    assert_eq!(result.score.points, 0);
    assert_eq!(result.redundant_logical_bytes, 10);
}

#[test]
fn empty_inventory_does_not_receive_misleading_score() {
    let root = tempdir().unwrap();

    let (directory, duplicates) = analyze(root.path());

    assert_eq!(
        assess_duplicate_health(&directory, &duplicates,).unwrap_err(),
        AssessmentUnavailable::EmptyInventory,
    );
}

#[test]
fn incomplete_reports_do_not_generate_duplicate_score() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("a"), b"hello").unwrap();

    let (mut directory, mut duplicates) = analyze(root.path());

    directory.complete = false;

    assert_eq!(
        assess_duplicate_health(&directory, &duplicates,).unwrap_err(),
        AssessmentUnavailable::IncompleteInventory,
    );

    directory.complete = true;
    duplicates.complete = false;

    assert_eq!(
        assess_duplicate_health(&directory, &duplicates,).unwrap_err(),
        AssessmentUnavailable::IncompleteInventory,
    );
}

#[test]
fn reports_from_different_roots_cannot_be_combined() {
    let first = tempdir().unwrap();
    let second = tempdir().unwrap();

    fs::write(first.path().join("a"), b"hello").unwrap();
    fs::write(second.path().join("a"), b"hello").unwrap();

    let (directory, _) = analyze(first.path());
    let (_, duplicates) = analyze(second.path());

    assert_eq!(
        assess_duplicate_health(&directory, &duplicates,).unwrap_err(),
        AssessmentUnavailable::ScopeMismatch,
    );
}

#[test]
fn mismatched_inventory_count_is_rejected() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("a"), b"hello").unwrap();

    let (directory, mut duplicates) = analyze(root.path());

    duplicates.scanned_files += 1;

    assert_eq!(
        assess_duplicate_health(&directory, &duplicates,).unwrap_err(),
        AssessmentUnavailable::InconsistentInventory,
    );
}

#[test]
fn unknown_duplicate_path_is_rejected() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("a"), b"hello").unwrap();
    fs::write(root.path().join("b"), b"hello").unwrap();

    let (directory, mut duplicates) = analyze(root.path());

    duplicates.groups[0].copies[0].paths[0] = directory.root.join("unknown");

    assert_eq!(
        assess_duplicate_health(&directory, &duplicates,).unwrap_err(),
        AssessmentUnavailable::InconsistentInventory,
    );
}

#[test]
fn hard_links_do_not_inflate_redundant_bytes() {
    let root = tempdir().unwrap();

    let a = root.path().join("a");
    let alias = root.path().join("alias");

    fs::write(&a, b"hello").unwrap();
    fs::hard_link(&a, &alias).unwrap();
    fs::write(root.path().join("b"), b"hello").unwrap();

    let (directory, duplicates) = analyze(root.path());

    let result = assess_duplicate_health(&directory, &duplicates).unwrap();

    assert_eq!(result.inventory_logical_bytes, 15);
    assert_eq!(result.redundant_logical_bytes, 5);

    assert_eq!(fs::read(a).unwrap(), b"hello");
    assert_eq!(fs::read(alias).unwrap(), b"hello");
}

#[test]
fn inconsistent_directory_totals_are_rejected() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("a"), b"hello").unwrap();

    let (mut directory, duplicates) = analyze(root.path());

    let index = directory
        .directories
        .iter()
        .position(|entry| entry.path == directory.root)
        .unwrap();

    directory.directories[index].logical_bytes += 1;

    assert_eq!(
        assess_duplicate_health(&directory, &duplicates,).unwrap_err(),
        AssessmentUnavailable::InconsistentInventory,
    );
}
