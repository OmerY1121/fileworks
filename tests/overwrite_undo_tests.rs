use fileworks::core::journal::{Journal, OperationOutcome};
use fileworks::core::overwrite::{execute_overwrite, plan_overwrite};
use fileworks::core::overwrite_undo::{
    execute_undo_overwrite, inspect_overwrite, plan_undo_overwrite,
};
use std::fs;
use std::path::PathBuf;

struct Fixture {
    _directory: tempfile::TempDir,
    journal: Journal,
    source: PathBuf,
    destination: PathBuf,
    backup: PathBuf,
    retained: PathBuf,
    id: String,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();

        let journal = Journal::open(directory.path().join("history")).unwrap();

        let source = directory.path().join("source.txt");
        let destination = directory.path().join("target.txt");
        let backup = directory.path().join("backup.txt");
        let retained = directory.path().join("retained.txt");

        fs::write(&source, b"new").unwrap();
        fs::write(&destination, b"old").unwrap();

        let plan = plan_overwrite(&source, &destination, &backup).unwrap();

        let report = execute_overwrite(&journal, &plan).unwrap();

        assert!(report.succeeded());
        assert!(report.recorded());

        Self {
            _directory: directory,
            journal,
            source,
            destination,
            backup,
            retained,
            id: report.operation_id,
        }
    }
}

#[test]
fn records_replacement_fingerprint() {
    let fixture = Fixture::new();

    let entry = fixture.journal.get(&fixture.id).unwrap();

    let finish = entry.finish.unwrap();
    let fingerprint = finish.result_fingerprint.unwrap();

    assert_eq!(fingerprint.bytes, 3);
    assert_eq!(finish.hash, Some(fingerprint.hash));
}

#[test]
fn inspects_completed_overwrite() {
    let fixture = Fixture::new();

    let inspection = inspect_overwrite(&fixture.journal, &fixture.id).unwrap();

    assert!(inspection.original_at_backup);
    assert!(!inspection.original_at_destination);
    assert!(inspection.replacement_verified);
}

#[test]
fn undo_restores_original_and_retains_replacement() {
    let fixture = Fixture::new();

    let plan = plan_undo_overwrite(&fixture.journal, &fixture.id, &fixture.retained).unwrap();

    assert!(!fixture.retained.exists());

    let report = execute_undo_overwrite(&fixture.journal, &plan).unwrap();

    assert!(report.succeeded());
    assert!(report.recorded());
    assert!(report.replacement_retained);

    assert_eq!(fs::read(&fixture.destination).unwrap(), b"old");

    assert_eq!(fs::read(&fixture.retained).unwrap(), b"new");

    assert_eq!(fs::read(&fixture.source).unwrap(), b"new");

    assert!(!fixture.backup.exists());

    let entry = fixture.journal.get(&report.operation_id).unwrap();

    assert_eq!(entry.finish.unwrap().outcome, OperationOutcome::Completed);
}

#[test]
fn refuses_modified_replacement() {
    let fixture = Fixture::new();

    fs::write(&fixture.destination, b"xyz").unwrap();

    assert!(plan_undo_overwrite(&fixture.journal, &fixture.id, &fixture.retained,).is_err());

    assert_eq!(fs::read(&fixture.destination).unwrap(), b"xyz");

    assert_eq!(fs::read(&fixture.backup).unwrap(), b"old");
}

#[test]
fn refuses_modified_backup() {
    let fixture = Fixture::new();

    fs::write(&fixture.backup, b"xyz").unwrap();

    assert!(plan_undo_overwrite(&fixture.journal, &fixture.id, &fixture.retained,).is_err());

    assert!(!fixture.retained.exists());

    assert_eq!(fs::read(&fixture.destination).unwrap(), b"new");
}

#[test]
fn rejects_replaced_file_with_identical_content() {
    let fixture = Fixture::new();

    fs::rename(
        &fixture.destination,
        fixture.destination.with_file_name("other.txt"),
    )
    .unwrap();

    fs::write(&fixture.destination, b"new").unwrap();

    assert!(plan_undo_overwrite(&fixture.journal, &fixture.id, &fixture.retained,).is_err());

    assert!(fixture.backup.exists());
    assert!(fixture.destination.exists());
}

#[test]
fn protects_recovery_path_created_after_planning() {
    let fixture = Fixture::new();

    let plan = plan_undo_overwrite(&fixture.journal, &fixture.id, &fixture.retained).unwrap();

    fs::write(&fixture.retained, b"existing").unwrap();

    let report = execute_undo_overwrite(&fixture.journal, &plan).unwrap();

    assert!(!report.succeeded());
    assert!(!report.replacement_retained);

    assert_eq!(fs::read(&fixture.retained).unwrap(), b"existing");

    assert_eq!(fs::read(&fixture.destination).unwrap(), b"new");

    assert_eq!(fs::read(&fixture.backup).unwrap(), b"old");
}

#[test]
fn inspects_interrupted_overwrite_without_modification() {
    use fileworks::core::identity::fingerprint_file;

    let directory = tempfile::tempdir().unwrap();
    let journal = Journal::open(directory.path().join("history")).unwrap();

    let source = directory.path().join("source.txt");
    let destination = directory.path().join("target.txt");
    let backup = directory.path().join("backup.txt");

    fs::write(&source, b"new").unwrap();
    fs::write(&destination, b"old").unwrap();

    let original = fingerprint_file(&destination).unwrap();

    let id = journal
        .begin_overwrite(&source, &destination, &backup, 3, original)
        .unwrap();

    fs::rename(&destination, &backup).unwrap();

    let inspection = inspect_overwrite(&journal, &id).unwrap();

    assert!(inspection.original_at_backup);
    assert!(inspection.destination.is_none());
    assert!(!inspection.replacement_verified);
    assert!(journal.get(&id).unwrap().unresolved());

    assert_eq!(fs::read(backup).unwrap(), b"old");
    assert_eq!(fs::read(source).unwrap(), b"new");
}
