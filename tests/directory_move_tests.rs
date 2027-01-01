use fileonaut::core::directory_move::{execute_directory_move, plan_directory_move};
use fileonaut::core::journal::{Journal, OperationKind, OperationOutcome};
use std::fs;
use std::path::PathBuf;

struct Fixture {
    _directory: tempfile::TempDir,
    journal: Journal,
    history: PathBuf,
    source: PathBuf,
    destination: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();

        let history = directory.path().join("history");
        let journal = Journal::open(&history).unwrap();

        let source = directory.path().join("source");
        let destination = directory.path().join("target");

        fs::create_dir(&source).unwrap();

        Self {
            _directory: directory,
            journal,
            history,
            source,
            destination,
        }
    }
}

#[test]
fn directory_move_planning_is_read_only() {
    let fixture = Fixture::new();

    let plan = plan_directory_move(&fixture.source, &fixture.destination).unwrap();

    assert_eq!(plan.source(), fixture.source);
    assert_eq!(plan.destination(), fixture.destination);

    assert!(fixture.source.is_dir());
    assert!(!fixture.destination.exists());

    assert!(fixture.journal.entries().unwrap().is_empty());
}

#[test]
fn moves_nested_directory_and_records_operation() {
    let fixture = Fixture::new();

    let nested = fixture.source.join("a/b");

    fs::create_dir_all(&nested).unwrap();
    fs::write(nested.join("file.txt"), b"abc").unwrap();

    let plan = plan_directory_move(&fixture.source, &fixture.destination).unwrap();

    let tracked = execute_directory_move(&fixture.journal, &plan).unwrap();

    assert!(tracked.succeeded());
    assert!(tracked.recorded());
    assert!(!fixture.source.exists());

    assert_eq!(
        fs::read(fixture.destination.join("a/b/file.txt")).unwrap(),
        b"abc"
    );

    let entry = fixture.journal.get(&tracked.operation_id).unwrap();

    assert_eq!(entry.start.kind, OperationKind::DirectoryMove);

    assert_eq!(entry.finish.unwrap().outcome, OperationOutcome::Completed);
}

#[test]
fn moves_empty_directory() {
    let fixture = Fixture::new();

    let plan = plan_directory_move(&fixture.source, &fixture.destination).unwrap();

    let tracked = execute_directory_move(&fixture.journal, &plan).unwrap();

    assert!(tracked.succeeded());
    assert!(!fixture.source.exists());
    assert!(fixture.destination.is_dir());

    assert_eq!(fs::read_dir(&fixture.destination).unwrap().count(), 0);
}

#[test]
fn refuses_existing_directory_destination() {
    let fixture = Fixture::new();

    fs::create_dir(&fixture.destination).unwrap();

    fs::write(fixture.destination.join("existing.txt"), b"existing").unwrap();

    assert!(plan_directory_move(&fixture.source, &fixture.destination,).is_err());

    assert!(fixture.source.is_dir());

    assert_eq!(
        fs::read(fixture.destination.join("existing.txt")).unwrap(),
        b"existing"
    );
}

#[test]
fn rejects_moving_directory_into_itself() {
    let fixture = Fixture::new();

    let nested = fixture.source.join("nested");
    fs::create_dir(&nested).unwrap();

    let destination = nested.join("moved");

    assert!(plan_directory_move(&fixture.source, &destination,).is_err());

    assert!(fixture.source.is_dir());
    assert!(nested.is_dir());
    assert!(!destination.exists());
}

#[test]
fn rejects_replaced_source_directory() {
    let fixture = Fixture::new();

    fs::write(fixture.source.join("original.txt"), b"original").unwrap();

    let plan = plan_directory_move(&fixture.source, &fixture.destination).unwrap();

    let retained = fixture.source.with_file_name("retained");

    fs::rename(&fixture.source, &retained).unwrap();
    fs::create_dir(&fixture.source).unwrap();

    let tracked = execute_directory_move(&fixture.journal, &plan).unwrap();

    assert!(!tracked.succeeded());
    assert!(tracked.recorded());

    assert!(fixture.source.is_dir());
    assert!(!fixture.destination.exists());

    assert_eq!(
        fs::read(retained.join("original.txt")).unwrap(),
        b"original"
    );
}

#[test]
fn preserves_late_destination_conflict() {
    let fixture = Fixture::new();

    let plan = plan_directory_move(&fixture.source, &fixture.destination).unwrap();

    fs::create_dir(&fixture.destination).unwrap();

    fs::write(fixture.destination.join("existing.txt"), b"existing").unwrap();

    let tracked = execute_directory_move(&fixture.journal, &plan).unwrap();

    assert!(!tracked.succeeded());
    assert!(fixture.source.is_dir());

    assert_eq!(
        fs::read(fixture.destination.join("existing.txt")).unwrap(),
        b"existing"
    );
}

#[test]
fn refuses_directory_move_without_journal() {
    let fixture = Fixture::new();

    let plan = plan_directory_move(&fixture.source, &fixture.destination).unwrap();

    fs::remove_dir(&fixture.history).unwrap();

    assert!(execute_directory_move(&fixture.journal, &plan,).is_err());

    assert!(fixture.source.is_dir());
    assert!(!fixture.destination.exists());
}

#[test]
fn rejects_journal_inside_moved_directory() {
    let fixture = Fixture::new();

    let history = Journal::open(fixture.source.join("history")).unwrap();

    let plan = plan_directory_move(&fixture.source, &fixture.destination).unwrap();

    assert!(execute_directory_move(&history, &plan).is_err());

    assert!(fixture.source.exists());
    assert!(!fixture.destination.exists());
    assert!(history.entries().unwrap().is_empty());
}
