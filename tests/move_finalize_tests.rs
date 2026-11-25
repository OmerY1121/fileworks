use fileworks::core::identity::fingerprint_file;
use fileworks::core::journal::{Journal, OperationKind, OperationOutcome};
use fileworks::core::move_finalize::{execute_move_finalization, plan_move_finalization};
use std::fs;
use std::path::PathBuf;

struct Fixture {
    _directory: tempfile::TempDir,
    journal: Journal,
    source: PathBuf,
    destination: PathBuf,
    recovery: PathBuf,
    id: String,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();

        let journal = Journal::open(directory.path().join("history")).unwrap();

        let source = directory.path().join("source.txt");
        let destination = directory.path().join("target.txt");
        let recovery = directory.path().join("recovery.txt");

        fs::write(&source, b"abc").unwrap();
        fs::write(&destination, b"abc").unwrap();

        let original = fingerprint_file(&source).unwrap();

        let copied = fingerprint_file(&destination).unwrap();

        let id = journal
            .begin_with_fingerprint(
                OperationKind::Move,
                &source,
                Some(&destination),
                3,
                Some(original),
            )
            .unwrap();

        journal
            .finish_with_fingerprint(
                &id,
                OperationOutcome::SourceRetained,
                Some(copied.hash.clone()),
                None,
                Some(copied),
            )
            .unwrap();

        Self {
            _directory: directory,
            journal,
            source,
            destination,
            recovery,
            id,
        }
    }
}

#[test]
fn finalization_planning_is_read_only() {
    let fixture = Fixture::new();

    let plan = plan_move_finalization(&fixture.journal, &fixture.id, &fixture.recovery).unwrap();

    assert_eq!(plan.bytes(), 3);
    assert!(fixture.source.exists());
    assert!(fixture.destination.exists());
    assert!(!fixture.recovery.exists());
}

#[test]
fn finalizes_move_without_permanent_deletion() {
    let fixture = Fixture::new();

    let plan = plan_move_finalization(&fixture.journal, &fixture.id, &fixture.recovery).unwrap();

    let tracked = execute_move_finalization(&fixture.journal, &plan).unwrap();

    assert!(tracked.succeeded());
    assert!(tracked.recorded());
    assert!(!fixture.source.exists());

    assert_eq!(fs::read(&fixture.destination).unwrap(), b"abc");

    assert_eq!(fs::read(&fixture.recovery).unwrap(), b"abc");

    let entry = fixture.journal.get(&tracked.operation_id).unwrap();

    assert_eq!(entry.start.kind, OperationKind::MoveFinalization);

    assert_eq!(entry.start.backup, Some(fixture.recovery.clone()));

    assert_eq!(entry.finish.unwrap().outcome, OperationOutcome::Completed);
}

#[test]
fn refuses_modified_source_after_planning() {
    let fixture = Fixture::new();

    let plan = plan_move_finalization(&fixture.journal, &fixture.id, &fixture.recovery).unwrap();

    fs::write(&fixture.source, b"xyz").unwrap();

    assert!(execute_move_finalization(&fixture.journal, &plan,).is_err());

    assert_eq!(fs::read(&fixture.source).unwrap(), b"xyz");

    assert!(!fixture.recovery.exists());
}

#[test]
fn refuses_modified_destination() {
    let fixture = Fixture::new();

    fs::write(&fixture.destination, b"xyz").unwrap();

    assert!(plan_move_finalization(&fixture.journal, &fixture.id, &fixture.recovery,).is_err());

    assert!(fixture.source.exists());
    assert!(!fixture.recovery.exists());
}

#[test]
fn refuses_replaced_destination_with_identical_content() {
    let fixture = Fixture::new();

    let previous = fixture.destination.with_file_name("previous.txt");

    fs::rename(&fixture.destination, &previous).unwrap();

    fs::write(&fixture.destination, b"abc").unwrap();

    assert!(plan_move_finalization(&fixture.journal, &fixture.id, &fixture.recovery,).is_err());

    assert!(fixture.source.exists());
    assert!(previous.exists());
    assert!(!fixture.recovery.exists());
}

#[test]
fn preserves_existing_recovery_file() {
    let fixture = Fixture::new();

    let plan = plan_move_finalization(&fixture.journal, &fixture.id, &fixture.recovery).unwrap();

    fs::write(&fixture.recovery, b"existing").unwrap();

    assert!(execute_move_finalization(&fixture.journal, &plan,).is_err());

    assert_eq!(fs::read(&fixture.recovery).unwrap(), b"existing");

    assert!(fixture.source.exists());
    assert!(fixture.destination.exists());
}

#[test]
fn prevents_repeating_completed_finalization() {
    let fixture = Fixture::new();

    let plan = plan_move_finalization(&fixture.journal, &fixture.id, &fixture.recovery).unwrap();

    let tracked = execute_move_finalization(&fixture.journal, &plan).unwrap();

    assert!(tracked.succeeded());
    assert!(tracked.recorded());

    fs::rename(&fixture.recovery, &fixture.source).unwrap();

    assert!(plan_move_finalization(&fixture.journal, &fixture.id, &fixture.recovery,).is_err());

    assert!(fixture.source.exists());
    assert!(fixture.destination.exists());
}
