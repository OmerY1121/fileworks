use fileonaut::core::journal::{Journal, OperationKind, OperationOutcome};
use fileonaut::core::operations::plan_copy;
use fileonaut::core::tracked::tracked_copy;
use fileonaut::core::undo::{execute_undo_copy, plan_undo_copy};
use std::fs;
use std::path::PathBuf;

struct Fixture {
    _directory: tempfile::TempDir,
    journal: Journal,
    source: PathBuf,
    copy: PathBuf,
    recovery: PathBuf,
    operation_id: String,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();

        let journal = Journal::open(directory.path().join("history")).unwrap();

        let source = directory.path().join("source.txt");
        let copy = directory.path().join("copy.txt");
        let recovery = directory.path().join("recovered.txt");

        fs::write(&source, b"abc").unwrap();

        let plan = plan_copy(&source, &copy).unwrap();

        let tracked = tracked_copy(&journal, &plan).unwrap();

        assert!(tracked.succeeded());
        assert!(tracked.recorded());

        Self {
            _directory: directory,
            journal,
            source,
            copy,
            recovery,
            operation_id: tracked.operation_id,
        }
    }
}

#[test]
fn undo_planning_is_read_only() {
    let fixture = Fixture::new();

    let plan = plan_undo_copy(&fixture.journal, &fixture.operation_id, &fixture.recovery).unwrap();

    assert_eq!(plan.bytes(), 3);
    assert_eq!(plan.original_id(), fixture.operation_id);

    assert!(fixture.source.exists());
    assert!(fixture.copy.exists());
    assert!(!fixture.recovery.exists());
}

#[test]
fn safely_undoes_completed_copy() {
    let fixture = Fixture::new();

    let plan = plan_undo_copy(&fixture.journal, &fixture.operation_id, &fixture.recovery).unwrap();

    let tracked = execute_undo_copy(&fixture.journal, &plan).unwrap();

    assert!(tracked.succeeded());
    assert!(tracked.recorded());

    assert_eq!(fs::read(&fixture.source).unwrap(), b"abc");

    assert!(!fixture.copy.exists());

    assert_eq!(fs::read(&fixture.recovery).unwrap(), b"abc");

    let entry = fixture.journal.get(&tracked.operation_id).unwrap();

    assert_eq!(entry.start.kind, OperationKind::Undo);

    assert_eq!(entry.finish.unwrap().outcome, OperationOutcome::Completed);
}

#[test]
fn rejects_modified_copy_after_planning() {
    let fixture = Fixture::new();

    let plan = plan_undo_copy(&fixture.journal, &fixture.operation_id, &fixture.recovery).unwrap();

    fs::write(&fixture.copy, b"xyz").unwrap();

    let tracked = execute_undo_copy(&fixture.journal, &plan).unwrap();

    assert!(!tracked.succeeded());
    assert!(tracked.recorded());

    assert_eq!(fs::read(&fixture.copy).unwrap(), b"xyz");

    assert!(!fixture.recovery.exists());
}

#[test]
fn rejects_modified_original_file() {
    let fixture = Fixture::new();

    fs::write(&fixture.source, b"xyz").unwrap();

    assert!(plan_undo_copy(&fixture.journal, &fixture.operation_id, &fixture.recovery,).is_err());

    assert_eq!(fs::read(&fixture.copy).unwrap(), b"abc");

    assert!(!fixture.recovery.exists());
}

#[test]
fn preserves_copy_when_original_is_missing() {
    let fixture = Fixture::new();

    fs::remove_file(&fixture.source).unwrap();

    assert!(plan_undo_copy(&fixture.journal, &fixture.operation_id, &fixture.recovery,).is_err());

    assert_eq!(fs::read(&fixture.copy).unwrap(), b"abc");
}

#[test]
fn preserves_existing_recovery_destination() {
    let fixture = Fixture::new();

    let plan = plan_undo_copy(&fixture.journal, &fixture.operation_id, &fixture.recovery).unwrap();

    fs::write(&fixture.recovery, b"existing content").unwrap();

    let tracked = execute_undo_copy(&fixture.journal, &plan).unwrap();

    assert!(!tracked.succeeded());

    assert_eq!(fs::read(&fixture.copy).unwrap(), b"abc");

    assert_eq!(fs::read(&fixture.recovery).unwrap(), b"existing content");
}

#[test]
fn rejects_operation_without_verification_hash() {
    let fixture = Fixture::new();

    let id = fixture
        .journal
        .begin(OperationKind::Copy, &fixture.source, Some(&fixture.copy), 3)
        .unwrap();

    fixture
        .journal
        .finish(&id, OperationOutcome::Completed, None, None)
        .unwrap();

    assert!(plan_undo_copy(&fixture.journal, &id, &fixture.recovery,).is_err());

    assert!(fixture.copy.exists());
}

#[test]
fn rejects_unsupported_undo_operation() {
    let fixture = Fixture::new();

    let id = fixture
        .journal
        .begin(OperationKind::Move, &fixture.source, Some(&fixture.copy), 3)
        .unwrap();

    fixture
        .journal
        .finish(&id, OperationOutcome::Completed, None, None)
        .unwrap();

    assert!(plan_undo_copy(&fixture.journal, &id, &fixture.recovery,).is_err());

    assert!(fixture.source.exists());
    assert!(fixture.copy.exists());
}

#[test]
fn rejects_copy_replaced_with_identical_content() {
    let fixture = Fixture::new();

    let original_copy = fixture.copy.with_file_name("original-copy.txt");

    fs::rename(&fixture.copy, &original_copy).unwrap();
    fs::write(&fixture.copy, b"abc").unwrap();

    assert!(plan_undo_copy(&fixture.journal, &fixture.operation_id, &fixture.recovery,).is_err());

    assert!(original_copy.exists());
    assert!(fixture.copy.exists());
    assert!(!fixture.recovery.exists());
}

#[test]
fn prevents_repeating_completed_copy_undo() {
    let fixture = Fixture::new();

    let plan = plan_undo_copy(&fixture.journal, &fixture.operation_id, &fixture.recovery).unwrap();

    let report = execute_undo_copy(&fixture.journal, &plan).unwrap();

    assert!(report.succeeded());
    assert!(report.recorded());

    fs::rename(&fixture.recovery, &fixture.copy).unwrap();

    assert!(plan_undo_copy(&fixture.journal, &fixture.operation_id, &fixture.recovery,).is_err());
}
