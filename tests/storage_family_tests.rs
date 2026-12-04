use fileworks::core::storage::{
    FileFamilyReport, GuardianContent, GuardianStatus, MAX_FAMILY_PASSPORTS, PassportRecord,
    PassportStore, ScanCancellation, assess_last_copy, build_file_family,
};
use std::fs;
use std::path::Path;
use tempfile::tempdir;

fn open_store(root: &Path) -> PassportStore {
    PassportStore::open(root.join("passports.sqlite")).unwrap()
}

fn track(store: &mut PassportStore, path: &Path, bytes: &[u8]) -> PassportRecord {
    fs::write(path, bytes).unwrap();

    store.track(path, &ScanCancellation::new()).unwrap()
}

fn family(store: &mut PassportStore, id: &str) -> FileFamilyReport {
    build_file_family(store, id, MAX_FAMILY_PASSPORTS).unwrap()
}

fn associate(
    store: &mut PassportStore,
    source: &PassportRecord,
    destination: &Path,
) -> PassportRecord {
    fs::copy(&source.latest.observation.path_display, destination).unwrap();

    store
        .associate_copy(&source.id, destination, &ScanCancellation::new())
        .unwrap()
}

#[test]
fn isolated_passport_forms_single_member_family() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut store = open_store(db.path());

    let record = track(&mut store, &root.path().join("a"), b"hello");

    let report = family(&mut store, &record.id);

    assert_eq!(report.members.len(), 1);
    assert_eq!(report.focus(), Some(&record));
    assert!(report.associations.is_empty());
    assert!(report.content_groups.is_empty());
    assert_eq!(report.content_version_sequences, vec![1]);
}

#[test]
fn explicit_copy_association_preserves_direction() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut store = open_store(db.path());

    let source = track(&mut store, &root.path().join("a"), b"hello");

    let copy = associate(&mut store, &source, &root.path().join("b"));

    let report = family(&mut store, &copy.id);

    assert_eq!(report.members.len(), 2);
    assert_eq!(report.associations.len(), 1);

    let association = &report.associations[0];

    assert_eq!(association.source_id, source.id);
    assert_eq!(association.copy_id, copy.id);
    assert!(association.recorded_content_matches);
}

#[test]
fn independent_matching_files_share_content_group() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut store = open_store(db.path());

    let a = track(&mut store, &root.path().join("a"), b"hello");

    let b = track(&mut store, &root.path().join("b"), b"hello");

    let report = family(&mut store, &a.id);

    assert_eq!(report.members.len(), 2);
    assert!(report.associations.is_empty());
    assert_eq!(report.content_groups.len(), 1);

    let group = &report.content_groups[0];

    assert_eq!(group.logical_bytes, 5);
    assert!(group.passport_ids.contains(&a.id));
    assert!(group.passport_ids.contains(&b.id));
}

#[test]
fn changed_copy_retains_explicit_association() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut store = open_store(db.path());

    let source = track(&mut store, &root.path().join("a"), b"hello");

    let path = root.path().join("b");

    let copy = associate(&mut store, &source, &path);

    fs::write(&path, b"world").unwrap();

    store
        .refresh(&copy.id, &path, &ScanCancellation::new())
        .unwrap();

    let report = family(&mut store, &source.id);

    assert_eq!(report.members.len(), 2);
    assert_eq!(report.associations.len(), 1);
    assert!(!report.associations[0].recorded_content_matches);
    assert!(report.content_groups.is_empty());
}

#[test]
fn traverses_transitive_family_relationships() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut store = open_store(db.path());

    let a = track(&mut store, &root.path().join("a"), b"hello");

    let path = root.path().join("b");
    let b = associate(&mut store, &a, &path);

    fs::write(&path, b"world").unwrap();

    store
        .refresh(&b.id, &path, &ScanCancellation::new())
        .unwrap();

    let c = track(&mut store, &root.path().join("c"), b"world");

    let report = family(&mut store, &a.id);

    assert_eq!(report.members.len(), 3);
    assert_eq!(report.associations.len(), 1);
    assert_eq!(report.content_groups.len(), 1);

    assert!(report.content_groups[0].passport_ids.contains(&c.id));
}

#[test]
fn unrelated_files_are_excluded() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut store = open_store(db.path());

    let a = track(&mut store, &root.path().join("a"), b"hello");

    track(&mut store, &root.path().join("b"), b"world");

    let report = family(&mut store, &a.id);

    assert_eq!(report.members.len(), 1);
    assert_eq!(report.members[0].id, a.id);
}

#[test]
fn deleting_source_removes_explicit_relationship() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut store = open_store(db.path());

    let source = track(&mut store, &root.path().join("a"), b"hello");

    let copy = associate(&mut store, &source, &root.path().join("b"));

    assert!(store.delete(&source.id).unwrap());

    let report = family(&mut store, &copy.id);

    assert_eq!(report.members.len(), 1);
    assert!(report.associations.is_empty());
    assert!(report.members[0].associated_source.is_none());

    assert!(root.path().join("a").exists());
    assert!(root.path().join("b").exists());
}

#[test]
fn historical_hash_is_not_a_current_content_match() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut store = open_store(db.path());

    let path = root.path().join("a");

    let a = track(&mut store, &path, b"hello");

    track(&mut store, &root.path().join("b"), b"hello");

    fs::write(&path, b"world").unwrap();

    store
        .refresh(&a.id, &path, &ScanCancellation::new())
        .unwrap();

    let report = family(&mut store, &a.id);

    assert_eq!(report.members.len(), 1);
    assert!(report.content_groups.is_empty());
    assert_eq!(report.focus_history.len(), 2);
    assert_eq!(report.content_version_sequences, vec![1, 2],);
}

#[test]
fn path_change_does_not_create_content_version() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut store = open_store(db.path());

    let old = root.path().join("a");
    let new = root.path().join("renamed");

    let a = track(&mut store, &old, b"hello");

    fs::rename(&old, &new).unwrap();

    store
        .refresh(&a.id, &new, &ScanCancellation::new())
        .unwrap();

    let report = family(&mut store, &a.id);

    assert_eq!(report.focus_history.len(), 2);
    assert!(report.focus_history[1].path_changed);
    assert_eq!(report.content_version_sequences, vec![1],);
}

#[test]
fn reverting_content_records_a_new_observed_version() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut store = open_store(db.path());

    let path = root.path().join("a");
    let a = track(&mut store, &path, b"hello");

    for bytes in [b"world", b"hello"] {
        fs::write(&path, bytes).unwrap();

        store
            .refresh(&a.id, &path, &ScanCancellation::new())
            .unwrap();
    }

    let report = family(&mut store, &a.id);

    assert_eq!(report.content_version_sequences, vec![1, 2, 3],);

    assert_eq!(
        report.focus_history[0].observation.blake3,
        report.focus_history[2].observation.blake3,
    );
}

#[test]
fn family_history_remains_available_for_missing_files() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut store = open_store(db.path());

    let path = root.path().join("a");
    let a = track(&mut store, &path, b"hello");

    fs::remove_file(&path).unwrap();

    let report = family(&mut store, &a.id);

    assert_eq!(report.members.len(), 1);
    assert_eq!(report.focus_history.len(), 1);
    assert!(!path.exists());
}

#[test]
fn unknown_passport_is_rejected() {
    let db = tempdir().unwrap();
    let mut store = open_store(db.path());

    assert!(build_file_family(&mut store, "unknown", MAX_FAMILY_PASSPORTS,).is_err());
}

#[test]
fn inventory_limits_fail_without_partial_family() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut store = open_store(db.path());

    let a = track(&mut store, &root.path().join("a"), b"hello");

    track(&mut store, &root.path().join("b"), b"hello");

    for limit in [0, 1, MAX_FAMILY_PASSPORTS + 1] {
        assert!(build_file_family(&mut store, &a.id, limit,).is_err());
    }

    let report = build_file_family(&mut store, &a.id, 2).unwrap();

    assert_eq!(report.members.len(), 2);
}

#[test]
fn family_output_is_deterministic_after_reopening() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut store = open_store(db.path());

    let a = track(&mut store, &root.path().join("a"), b"hello");

    associate(&mut store, &a, &root.path().join("b"));

    let first = family(&mut store, &a.id);

    drop(store);

    let mut reopened = open_store(db.path());

    let second = family(&mut reopened, &a.id);

    assert_eq!(first, second);
}

#[test]
fn guardian_revalidates_family_content_candidates() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let mut store = open_store(db.path());

    let a_path = root.path().join("a");
    let b_path = root.path().join("b");

    let a = track(&mut store, &a_path, b"hello");

    track(&mut store, &b_path, b"hello");

    fs::remove_file(&b_path).unwrap();

    let report = family(&mut store, &a.id);

    let candidates = report.guardian_candidates().unwrap();

    assert_eq!(candidates.len(), 2);

    let content = GuardianContent::from_passport(&a).unwrap();

    let assessment =
        assess_last_copy(&content, &candidates, &[a_path], &ScanCancellation::new()).unwrap();

    assert_eq!(assessment.status, GuardianStatus::BlockedNoVerifiedCopy,);

    assert_eq!(assessment.verified_remaining_identities, 0,);
}
