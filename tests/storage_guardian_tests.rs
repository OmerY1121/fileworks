use fileworks::core::hashing::HashAlgorithm;
use fileworks::core::scanner::ScanOptions;
use fileworks::core::storage::{
    GuardianCandidate, GuardianContent, GuardianFileState, GuardianStatus, MAX_GUARDIAN_CANDIDATES,
    PassportStore, ScanCancellation, ScanLimits, assess_last_copy, find_advanced_duplicates,
    read_storage_metadata,
};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::tempdir;

fn candidate(path: &Path) -> GuardianCandidate {
    let metadata = read_storage_metadata(path).unwrap();

    GuardianCandidate {
        path: path.to_path_buf(),
        expected_identity: metadata.identity,
    }
}

fn expected() -> GuardianContent {
    GuardianContent::from_blake3(5, blake3::hash(b"hello").to_hex().as_ref()).unwrap()
}

fn make_copies(root: &Path, names: &[&str]) -> Vec<GuardianCandidate> {
    names
        .iter()
        .map(|name| {
            let path = root.join(name);

            fs::write(&path, b"hello").unwrap();

            candidate(&path)
        })
        .collect()
}

#[test]
fn blocks_removal_of_last_verified_copy() {
    let root = tempdir().unwrap();

    let candidates = make_copies(root.path(), &["a"]);

    let report = assess_last_copy(
        &expected(),
        &candidates,
        &[candidates[0].path.clone()],
        &ScanCancellation::new(),
    )
    .unwrap();

    assert_eq!(report.status, GuardianStatus::BlockedNoVerifiedCopy,);

    assert_eq!(report.verified_remaining_identities, 0);
    assert!(!report.has_verified_retained_copy());
}

#[test]
fn verifies_an_independent_retained_copy() {
    let root = tempdir().unwrap();

    let candidates = make_copies(root.path(), &["a", "b"]);

    let report = assess_last_copy(
        &expected(),
        &candidates,
        &[candidates[0].path.clone()],
        &ScanCancellation::new(),
    )
    .unwrap();

    assert_eq!(report.status, GuardianStatus::RetainedCopyVerified,);

    assert_eq!(report.verified_selected_identities, 1);
    assert_eq!(report.verified_remaining_identities, 1);
    assert!(report.has_verified_retained_copy());

    for entry in candidates {
        assert_eq!(fs::read(entry.path).unwrap(), b"hello");
    }
}

#[test]
fn blocks_selection_of_all_independent_copies() {
    let root = tempdir().unwrap();

    let candidates = make_copies(root.path(), &["a", "b", "c"]);

    let selected: Vec<_> = candidates.iter().map(|entry| entry.path.clone()).collect();

    let report = assess_last_copy(
        &expected(),
        &candidates,
        &selected,
        &ScanCancellation::new(),
    )
    .unwrap();

    assert_eq!(report.status, GuardianStatus::BlockedNoVerifiedCopy,);

    assert_eq!(report.verified_selected_identities, 3);
    assert_eq!(report.verified_remaining_identities, 0);
}

#[test]
fn hard_link_is_not_an_independent_backup() {
    let root = tempdir().unwrap();

    let a = root.path().join("a");
    let alias = root.path().join("alias");

    fs::write(&a, b"hello").unwrap();
    fs::hard_link(&a, &alias).unwrap();

    let report = assess_last_copy(
        &expected(),
        &[candidate(&a), candidate(&alias)],
        &[a],
        &ScanCancellation::new(),
    )
    .unwrap();

    assert_eq!(report.status, GuardianStatus::BlockedNoVerifiedCopy,);

    assert!(
        report
            .findings
            .iter()
            .any(|entry| { entry.state == GuardianFileState::AliasOfSelectedIdentity })
    );
}

#[test]
fn multiple_retained_hard_links_count_as_one_identity() {
    let root = tempdir().unwrap();

    let a = root.path().join("a");
    let b = root.path().join("b");
    let alias = root.path().join("alias");

    fs::write(&a, b"hello").unwrap();
    fs::write(&b, b"hello").unwrap();
    fs::hard_link(&b, &alias).unwrap();

    let report = assess_last_copy(
        &expected(),
        &[candidate(&a), candidate(&b), candidate(&alias)],
        &[a],
        &ScanCancellation::new(),
    )
    .unwrap();

    assert!(report.has_verified_retained_copy());
    assert_eq!(report.verified_remaining_identities, 1);
}

#[test]
fn unavailable_copy_is_not_counted_as_retained() {
    let root = tempdir().unwrap();

    let candidates = make_copies(root.path(), &["a", "b"]);

    fs::remove_file(&candidates[1].path).unwrap();

    let report = assess_last_copy(
        &expected(),
        &candidates,
        &[candidates[0].path.clone()],
        &ScanCancellation::new(),
    )
    .unwrap();

    assert_eq!(report.status, GuardianStatus::BlockedNoVerifiedCopy,);

    assert_eq!(
        report.findings[1].state,
        GuardianFileState::UnavailableOrUnreadable,
    );

    assert!(report.findings[1].detail.is_some());
}

#[test]
fn changed_content_is_not_a_valid_retained_copy() {
    let root = tempdir().unwrap();

    let candidates = make_copies(root.path(), &["a", "b"]);

    fs::write(&candidates[1].path, b"world").unwrap();

    let report = assess_last_copy(
        &expected(),
        &candidates,
        &[candidates[0].path.clone()],
        &ScanCancellation::new(),
    )
    .unwrap();

    assert_eq!(report.status, GuardianStatus::BlockedNoVerifiedCopy,);

    assert_eq!(report.findings[1].state, GuardianFileState::ContentChanged,);
}

#[test]
fn replaced_file_identity_is_rejected_even_with_same_content() {
    let root = tempdir().unwrap();

    let candidates = make_copies(root.path(), &["a", "b"]);

    fs::rename(&candidates[1].path, root.path().join("original_b")).unwrap();

    fs::write(&candidates[1].path, b"hello").unwrap();

    let report = assess_last_copy(
        &expected(),
        &candidates,
        &[candidates[0].path.clone()],
        &ScanCancellation::new(),
    )
    .unwrap();

    assert_eq!(report.status, GuardianStatus::BlockedNoVerifiedCopy,);

    assert_eq!(report.findings[1].state, GuardianFileState::IdentityChanged,);
}

#[test]
fn changed_selected_file_blocks_assessment() {
    let root = tempdir().unwrap();

    let candidates = make_copies(root.path(), &["a", "b"]);

    fs::write(&candidates[0].path, b"world").unwrap();

    let report = assess_last_copy(
        &expected(),
        &candidates,
        &[candidates[0].path.clone()],
        &ScanCancellation::new(),
    )
    .unwrap();

    assert_eq!(report.status, GuardianStatus::BlockedUnverifiedSelection,);

    assert_eq!(report.verified_remaining_identities, 1);
    assert_eq!(report.unverified_selected_paths, 1);
}

#[test]
fn unknown_selection_is_rejected() {
    let root = tempdir().unwrap();

    let candidates = make_copies(root.path(), &["a", "b"]);

    assert!(
        assess_last_copy(
            &expected(),
            &candidates,
            &[root.path().join("unknown")],
            &ScanCancellation::new(),
        )
        .is_err()
    );
}

#[test]
fn repeated_paths_do_not_inflate_counts() {
    let root = tempdir().unwrap();

    let mut candidates = make_copies(root.path(), &["a", "b"]);

    candidates.push(candidates[1].clone());

    let path = candidates[0].path.clone();

    let report = assess_last_copy(
        &expected(),
        &candidates,
        &[path.clone(), path],
        &ScanCancellation::new(),
    )
    .unwrap();

    assert_eq!(report.findings.len(), 2);
    assert_eq!(report.selected_paths, 1);
    assert_eq!(report.verified_remaining_identities, 1);
}

#[test]
fn conflicting_candidate_identities_are_rejected() {
    let root = tempdir().unwrap();

    let mut candidates = make_copies(root.path(), &["a", "b"]);

    let mut conflicting = candidates[0].clone();

    conflicting.expected_identity = candidates[1].expected_identity.clone();

    candidates.push(conflicting);

    assert!(
        assess_last_copy(
            &expected(),
            &candidates,
            &[candidates[0].path.clone()],
            &ScanCancellation::new(),
        )
        .is_err()
    );
}

#[test]
fn empty_selection_does_not_authorize_cleanup() {
    let root = tempdir().unwrap();

    let candidates = make_copies(root.path(), &["a", "b"]);

    let report = assess_last_copy(&expected(), &candidates, &[], &ScanCancellation::new()).unwrap();

    assert_eq!(report.status, GuardianStatus::NothingSelected,);

    assert_eq!(report.selected_paths, 0);
    assert!(!report.has_verified_retained_copy());
}

#[test]
fn cancelled_assessment_is_rejected() {
    let root = tempdir().unwrap();

    let candidates = make_copies(root.path(), &["a", "b"]);

    let cancellation = ScanCancellation::new();
    cancellation.cancel();

    assert!(
        assess_last_copy(
            &expected(),
            &candidates,
            &[candidates[0].path.clone()],
            &cancellation,
        )
        .is_err()
    );
}

#[test]
fn passport_preserves_expected_historical_content() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();

    let a = root.path().join("a");
    let b = root.path().join("b");

    fs::write(&a, b"hello").unwrap();
    fs::write(&b, b"hello").unwrap();

    let mut store = PassportStore::open(db.path().join("passports.sqlite")).unwrap();

    let cancellation = ScanCancellation::new();

    let source = store.track(&a, &cancellation).unwrap();

    let copy = store.associate_copy(&source.id, &b, &cancellation).unwrap();

    let content = GuardianContent::from_passport(&source).unwrap();

    let candidates = [
        GuardianCandidate::from_passport(&source).unwrap(),
        GuardianCandidate::from_passport(&copy).unwrap(),
    ];

    fs::write(&b, b"world").unwrap();

    let report = assess_last_copy(&content, &candidates, &[a], &cancellation).unwrap();

    assert_eq!(report.status, GuardianStatus::BlockedNoVerifiedCopy,);

    assert_eq!(store.get(&source.id).unwrap(), source,);
}

#[test]
fn integrates_blake3_duplicate_groups() {
    let root = tempdir().unwrap();

    make_copies(root.path(), &["a", "b", "c"]);

    let cancellation = ScanCancellation::new();

    let duplicates = find_advanced_duplicates(
        &[root.path().to_path_buf()],
        &ScanOptions::default(),
        ScanLimits::default(),
        HashAlgorithm::Blake3,
        &cancellation,
    )
    .unwrap();

    assert_eq!(duplicates.groups.len(), 1);

    let group = &duplicates.groups[0];

    let content = GuardianContent::from_blake3(group.size, &group.hash).unwrap();

    let candidates: Vec<_> = group
        .copies
        .iter()
        .flat_map(GuardianCandidate::from_duplicate_copy)
        .collect();

    let report = assess_last_copy(
        &content,
        &candidates,
        &[candidates[0].path.clone()],
        &cancellation,
    )
    .unwrap();

    assert!(report.has_verified_retained_copy());
    assert_eq!(report.verified_remaining_identities, 2);
}

#[test]
fn relative_candidate_paths_are_rejected() {
    let root = tempdir().unwrap();

    let mut candidates = make_copies(root.path(), &["a"]);

    candidates[0].path = PathBuf::from("relative.txt");

    assert!(assess_last_copy(&expected(), &candidates, &[], &ScanCancellation::new(),).is_err());
}

#[test]
fn invalid_expected_hash_is_rejected() {
    assert!(GuardianContent::from_blake3(5, "invalid").is_err());

    assert!(GuardianContent::from_blake3(5, &"z".repeat(64),).is_err());
}

#[test]
fn expected_size_must_also_match() {
    let root = tempdir().unwrap();

    let candidates = make_copies(root.path(), &["a", "b"]);

    let wrong_size =
        GuardianContent::from_blake3(6, blake3::hash(b"hello").to_hex().as_ref()).unwrap();

    let report = assess_last_copy(
        &wrong_size,
        &candidates,
        &[candidates[0].path.clone()],
        &ScanCancellation::new(),
    )
    .unwrap();

    assert_eq!(report.status, GuardianStatus::BlockedUnverifiedSelection,);

    assert_eq!(report.verified_remaining_identities, 0);
}

#[test]
fn candidate_budget_is_enforced() {
    let root = tempdir().unwrap();

    let candidates = make_copies(root.path(), &["a"]);

    let excessive = vec![candidates[0].clone(); MAX_GUARDIAN_CANDIDATES + 1];

    assert!(assess_last_copy(&expected(), &excessive, &[], &ScanCancellation::new(),).is_err());

    assert!(assess_last_copy(&expected(), &[], &[], &ScanCancellation::new(),).is_err());
}
