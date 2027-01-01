use fileonaut::core::hashing::HashAlgorithm;
use fileonaut::core::scanner::ScanOptions;
use fileonaut::core::storage::{
    AdvancedDuplicateReport, CleanupPlanStatus, CleanupPreview, GuardianStatus, MAX_CLEANUP_PATHS,
    ScanCancellation, ScanLimits, find_advanced_duplicates, simulate_duplicate_cleanup,
};
use std::fs;
use std::path::Path;
use tempfile::tempdir;

fn analyze_with(root: &Path, algorithm: HashAlgorithm) -> AdvancedDuplicateReport {
    find_advanced_duplicates(
        &[root.to_path_buf()],
        &ScanOptions::default(),
        ScanLimits::default(),
        algorithm,
        &ScanCancellation::new(),
    )
    .unwrap()
}

fn analyze(root: &Path) -> AdvancedDuplicateReport {
    analyze_with(root, HashAlgorithm::Blake3)
}

fn pair(root: &Path) -> AdvancedDuplicateReport {
    fs::write(root.join("a"), b"hello").unwrap();
    fs::write(root.join("b"), b"hello").unwrap();

    analyze(root)
}

fn two_groups(root: &Path) -> AdvancedDuplicateReport {
    fs::write(root.join("a"), b"abc").unwrap();
    fs::write(root.join("b"), b"abc").unwrap();
    fs::write(root.join("c"), b"hello").unwrap();
    fs::write(root.join("d"), b"hello").unwrap();

    analyze(root)
}

fn simulate(report: &AdvancedDuplicateReport, selections: &[(usize, usize)]) -> CleanupPreview {
    simulate_duplicate_cleanup(report, selections, &ScanCancellation::new()).unwrap()
}

#[test]
fn empty_selection_produces_no_cleanup_plan() {
    let root = tempdir().unwrap();
    let report = pair(root.path());

    let preview = simulate(&report, &[]);

    assert_eq!(preview.status, CleanupPlanStatus::NothingSelected,);

    assert_eq!(preview.selected_paths, 0);
    assert_eq!(preview.requested_logical_bytes, 0);
    assert!(!preview.ready_for_review());
}

#[test]
fn verified_duplicate_plan_is_ready_for_review() {
    let root = tempdir().unwrap();
    let report = pair(root.path());

    let preview = simulate(&report, &[(0, 0)]);

    assert_eq!(preview.status, CleanupPlanStatus::ReadyForReview,);

    assert!(preview.ready_for_review());
    assert_eq!(preview.selected_groups, 1);
    assert_eq!(preview.selected_copies, 1);
    assert_eq!(preview.selected_paths, 1);
    assert_eq!(preview.requested_logical_bytes, 5);
    assert_eq!(preview.verified_logical_bytes, 5);
    assert_eq!(preview.blocked_groups, 0);

    assert_eq!(
        preview.groups[0].guardian.status,
        GuardianStatus::RetainedCopyVerified,
    );
}

#[test]
fn selecting_all_copies_is_rejected() {
    let root = tempdir().unwrap();
    let report = pair(root.path());

    assert!(
        simulate_duplicate_cleanup(&report, &[(0, 0), (0, 1)], &ScanCancellation::new(),).is_err()
    );
}

#[test]
fn missing_retained_copy_blocks_plan() {
    let root = tempdir().unwrap();
    let report = pair(root.path());

    fs::remove_file(&report.groups[0].copies[1].paths[0]).unwrap();

    let preview = simulate(&report, &[(0, 0)]);

    assert_eq!(preview.status, CleanupPlanStatus::BlockedByGuardian,);

    assert_eq!(preview.blocked_groups, 1);
    assert_eq!(preview.verified_logical_bytes, 0);
    assert_eq!(preview.requested_logical_bytes, 5);

    assert_eq!(
        preview.groups[0].guardian.status,
        GuardianStatus::BlockedNoVerifiedCopy,
    );
}

#[test]
fn modified_selected_file_blocks_plan() {
    let root = tempdir().unwrap();
    let report = pair(root.path());

    fs::write(&report.groups[0].copies[0].paths[0], b"world").unwrap();

    let preview = simulate(&report, &[(0, 0)]);

    assert_eq!(preview.status, CleanupPlanStatus::BlockedByGuardian,);

    assert_eq!(
        preview.groups[0].guardian.status,
        GuardianStatus::BlockedUnverifiedSelection,
    );

    assert_eq!(preview.verified_logical_bytes, 0);
}

#[test]
fn replaced_selected_identity_blocks_plan() {
    let root = tempdir().unwrap();
    let report = pair(root.path());

    let selected = &report.groups[0].copies[0].paths[0];

    fs::rename(selected, root.path().join("original")).unwrap();

    fs::write(selected, b"hello").unwrap();

    let preview = simulate(&report, &[(0, 0)]);

    assert_eq!(preview.status, CleanupPlanStatus::BlockedByGuardian,);

    assert_eq!(preview.blocked_groups, 1);
}

#[test]
fn hard_link_paths_count_as_one_independent_copy() {
    let root = tempdir().unwrap();

    let a = root.path().join("a");
    let alias = root.path().join("alias");

    fs::write(&a, b"hello").unwrap();
    fs::hard_link(&a, &alias).unwrap();
    fs::write(root.path().join("b"), b"hello").unwrap();

    let report = analyze(root.path());

    let index = report.groups[0]
        .copies
        .iter()
        .position(|copy| copy.paths.len() == 2)
        .unwrap();

    let preview = simulate(&report, &[(0, index)]);

    assert_eq!(preview.selected_copies, 1);
    assert_eq!(preview.selected_paths, 2);
    assert_eq!(preview.requested_logical_bytes, 5);
    assert_eq!(preview.verified_logical_bytes, 5);
    assert!(preview.ready_for_review());
}

#[test]
fn multiple_groups_are_aggregated_correctly() {
    let root = tempdir().unwrap();
    let report = two_groups(root.path());

    let preview = simulate(&report, &[(0, 0), (1, 0)]);

    assert_eq!(preview.selected_groups, 2);
    assert_eq!(preview.selected_copies, 2);
    assert_eq!(preview.selected_paths, 2);
    assert_eq!(preview.requested_logical_bytes, 8);
    assert_eq!(preview.verified_logical_bytes, 8);
    assert_eq!(preview.blocked_groups, 0);
    assert!(preview.ready_for_review());
}

#[test]
fn one_blocked_group_blocks_the_entire_plan() {
    let root = tempdir().unwrap();
    let report = two_groups(root.path());

    fs::remove_file(&report.groups[0].copies[1].paths[0]).unwrap();

    let preview = simulate(&report, &[(0, 0), (1, 0)]);

    assert_eq!(preview.status, CleanupPlanStatus::BlockedByGuardian,);

    assert_eq!(preview.blocked_groups, 1);
    assert_eq!(preview.requested_logical_bytes, 8);

    assert_eq!(
        preview.verified_logical_bytes,
        u128::from(report.groups[1].size),
    );

    assert!(!preview.ready_for_review());
}

#[test]
fn incomplete_scan_blocks_execution_readiness() {
    let root = tempdir().unwrap();
    let mut report = pair(root.path());

    report.complete = false;

    let preview = simulate(&report, &[(0, 0)]);

    assert_eq!(preview.status, CleanupPlanStatus::BlockedIncompleteScan,);

    assert!(!preview.source_scan_complete);
    assert_eq!(preview.blocked_groups, 0);
    assert_eq!(preview.verified_logical_bytes, 5);
    assert!(!preview.ready_for_review());
}

#[test]
fn repeated_selection_does_not_inflate_totals() {
    let root = tempdir().unwrap();
    let report = pair(root.path());

    let preview = simulate(&report, &[(0, 0), (0, 0), (0, 0)]);

    assert_eq!(preview.selected_copies, 1);
    assert_eq!(preview.selected_paths, 1);
    assert_eq!(preview.requested_logical_bytes, 5);
}

#[test]
fn invalid_group_and_copy_indices_are_rejected() {
    let root = tempdir().unwrap();
    let report = pair(root.path());

    for selections in [[(99, 0)], [(0, 99)]] {
        assert!(
            simulate_duplicate_cleanup(&report, &selections, &ScanCancellation::new(),).is_err()
        );
    }
}

#[test]
fn cancelled_simulation_does_not_publish_plan() {
    let root = tempdir().unwrap();
    let report = pair(root.path());

    let cancellation = ScanCancellation::new();

    cancellation.cancel();

    assert!(simulate_duplicate_cleanup(&report, &[(0, 0)], &cancellation,).is_err());
}

#[test]
fn sha256_report_is_not_accepted_as_blake3_proof() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("a"), b"hello").unwrap();
    fs::write(root.path().join("b"), b"hello").unwrap();

    let report = analyze_with(root.path(), HashAlgorithm::Sha256);

    let preview = simulate(&report, &[(0, 0)]);

    assert_eq!(preview.status, CleanupPlanStatus::BlockedByGuardian,);

    assert_eq!(preview.verified_logical_bytes, 0);
}

#[test]
fn selection_budget_is_enforced() {
    let root = tempdir().unwrap();
    let report = pair(root.path());

    let selections = vec![(0, 0); MAX_CLEANUP_PATHS + 1];

    assert!(simulate_duplicate_cleanup(&report, &selections, &ScanCancellation::new(),).is_err());
}

#[test]
fn simulation_is_deterministic_and_preserves_files() {
    let root = tempdir().unwrap();
    let report = pair(root.path());

    let first = simulate(&report, &[(0, 0)]);
    let second = simulate(&report, &[(0, 0)]);

    assert_eq!(first, second);

    assert_eq!(fs::read(root.path().join("a")).unwrap(), b"hello",);

    assert_eq!(fs::read(root.path().join("b")).unwrap(), b"hello",);

    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2,);
}
