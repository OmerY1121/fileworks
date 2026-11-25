use fileworks::core::journal::{Journal, OperationKind, OperationOutcome};
use fileworks::core::overwrite::{
    OverwriteOutcome, OverwritePlan, execute_overwrite, plan_overwrite,
};
use std::fs;
use std::path::PathBuf;

struct Fixture {
    _directory: tempfile::TempDir,
    history: PathBuf,
    journal: Journal,
    source: PathBuf,
    destination: PathBuf,
    backup: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();

        let history = directory.path().join("history");
        let journal = Journal::open(&history).unwrap();

        let source = directory.path().join("source.txt");
        let destination = directory.path().join("target.txt");

        let backup = directory.path().join("target.backup.txt");

        fs::write(&source, b"new").unwrap();
        fs::write(&destination, b"old").unwrap();

        Self {
            _directory: directory,
            history,
            journal,
            source,
            destination,
            backup,
        }
    }

    fn plan(&self) -> OverwritePlan {
        plan_overwrite(&self.source, &self.destination, &self.backup).unwrap()
    }
}

#[test]
fn overwrite_planning_is_read_only() {
    let fixture = Fixture::new();
    let plan = fixture.plan();

    assert_eq!(plan.bytes(), 3);

    assert_eq!(fs::read(&fixture.source).unwrap(), b"new");

    assert_eq!(fs::read(&fixture.destination).unwrap(), b"old");

    assert!(!fixture.backup.exists());
    assert!(fixture.journal.entries().unwrap().is_empty());
}

#[test]
fn replaces_destination_and_preserves_backup() {
    let fixture = Fixture::new();
    let plan = fixture.plan();

    let report = execute_overwrite(&fixture.journal, &plan).unwrap();

    assert!(report.succeeded());
    assert!(report.recorded());

    assert_eq!(fs::read(&fixture.source).unwrap(), b"new");

    assert_eq!(fs::read(&fixture.destination).unwrap(), b"new");

    assert_eq!(fs::read(&fixture.backup).unwrap(), b"old");

    let entry = fixture.journal.get(&report.operation_id).unwrap();

    assert_eq!(entry.start.kind, OperationKind::Overwrite);

    assert_eq!(entry.start.backup, Some(fixture.backup.clone()));

    assert!(entry.start.fingerprint.is_some());

    assert_eq!(entry.finish.unwrap().outcome, OperationOutcome::Completed);
}

#[test]
fn rejects_changed_source_with_same_size() {
    let fixture = Fixture::new();
    let plan = fixture.plan();

    fs::write(&fixture.source, b"xyz").unwrap();

    let report = execute_overwrite(&fixture.journal, &plan).unwrap();

    assert!(matches!(
        report.outcome,
        OverwriteOutcome::OriginalNotMoved(_)
    ));

    assert_eq!(fs::read(&fixture.destination).unwrap(), b"old");

    assert!(!fixture.backup.exists());
}

#[test]
fn rejects_changed_destination_with_same_size() {
    let fixture = Fixture::new();
    let plan = fixture.plan();

    fs::write(&fixture.destination, b"xyz").unwrap();

    let report = execute_overwrite(&fixture.journal, &plan).unwrap();

    assert!(!report.succeeded());

    assert_eq!(fs::read(&fixture.destination).unwrap(), b"xyz");

    assert!(!fixture.backup.exists());
}

#[test]
fn preserves_existing_backup_file() {
    let fixture = Fixture::new();
    let plan = fixture.plan();

    fs::write(&fixture.backup, b"existing backup").unwrap();

    let report = execute_overwrite(&fixture.journal, &plan).unwrap();

    assert!(!report.succeeded());

    assert_eq!(fs::read(&fixture.backup).unwrap(), b"existing backup");

    assert_eq!(fs::read(&fixture.destination).unwrap(), b"old");
}

#[test]
fn rejects_overwriting_file_with_itself() {
    let fixture = Fixture::new();

    assert!(plan_overwrite(&fixture.source, &fixture.source, &fixture.backup,).is_err());

    assert_eq!(fs::read(&fixture.source).unwrap(), b"new");

    assert!(!fixture.backup.exists());
}

#[test]
fn rejects_backup_in_another_directory() {
    let fixture = Fixture::new();

    let backup = fixture.history.join("backup.txt");

    assert!(plan_overwrite(&fixture.source, &fixture.destination, &backup,).is_err());

    assert!(!backup.exists());
}

#[test]
fn refuses_overwrite_without_journal() {
    let fixture = Fixture::new();
    let plan = fixture.plan();

    fs::remove_dir(&fixture.history).unwrap();

    assert!(execute_overwrite(&fixture.journal, &plan,).is_err());

    assert_eq!(fs::read(&fixture.source).unwrap(), b"new");

    assert_eq!(fs::read(&fixture.destination).unwrap(), b"old");

    assert!(!fixture.backup.exists());
}
