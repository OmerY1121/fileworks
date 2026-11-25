use fileworks::core::identity::{file_identity, fingerprint_file};
use fileworks::core::journal::Journal;
use fileworks::core::moving::{MoveDecision, execute_move, plan_move};
use fileworks::core::operations::ConflictPolicy;
use fileworks::core::tracked::tracked_move;
use fileworks::core::undo::{execute_undo_move, plan_undo_move};
use std::fs;
use std::path::PathBuf;

struct Fixture {
    _directory: tempfile::TempDir,
    journal: Journal,
    source: PathBuf,
    destination: PathBuf,
    id: String,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();

        let journal = Journal::open(directory.path().join("history")).unwrap();

        let source = directory.path().join("source.txt");
        let destination = directory.path().join("moved.txt");

        fs::write(&source, b"abc").unwrap();

        let MoveDecision::Planned(plan) =
            plan_move(&source, &destination, ConflictPolicy::Reject).unwrap()
        else {
            panic!("Expected move plan");
        };

        let tracked = tracked_move(&journal, &plan).unwrap();

        assert!(tracked.succeeded());
        assert!(tracked.recorded());

        Self {
            _directory: directory,
            journal,
            source,
            destination,
            id: tracked.operation_id,
        }
    }
}

#[test]
fn distinguishes_identical_files_by_identity() {
    let fixture = tempfile::tempdir().unwrap();

    let first = fixture.path().join("a.txt");
    let second = fixture.path().join("b.txt");

    fs::write(&first, b"abc").unwrap();
    fs::write(&second, b"abc").unwrap();

    let a = fingerprint_file(first).unwrap();
    let b = fingerprint_file(second).unwrap();

    assert_eq!(a.hash, b.hash);
    assert_ne!(a.identity, b.identity);
}

#[test]
fn move_preserves_file_identity() {
    let fixture = Fixture::new();

    let entry = fixture.journal.get(&fixture.id).unwrap();

    let fingerprint = entry.start.fingerprint.unwrap();

    assert_eq!(
        file_identity(&fixture.destination).unwrap(),
        fingerprint.identity
    );
}

#[test]
fn rejects_replaced_source_after_move_planning() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("source.txt");
    let destination = fixture.path().join("moved.txt");
    let original = fixture.path().join("original.txt");

    fs::write(&source, b"abc").unwrap();

    let MoveDecision::Planned(plan) =
        plan_move(&source, &destination, ConflictPolicy::Reject).unwrap()
    else {
        panic!("Expected move plan");
    };

    fs::rename(&source, &original).unwrap();
    fs::write(&source, b"abc").unwrap();

    assert!(execute_move(&plan).is_err());
    assert!(!destination.exists());
    assert!(original.exists());
    assert!(source.exists());
}

#[test]
fn restores_moved_file_to_original_path() {
    let fixture = Fixture::new();

    let plan = plan_undo_move(&fixture.journal, &fixture.id).unwrap();

    let tracked = execute_undo_move(&fixture.journal, &plan).unwrap();

    assert!(tracked.succeeded());
    assert!(tracked.recorded());

    assert_eq!(fs::read(&fixture.source).unwrap(), b"abc");

    assert!(!fixture.destination.exists());
}

#[test]
fn rejects_modified_moved_file() {
    let fixture = Fixture::new();

    fs::write(&fixture.destination, b"xyz").unwrap();

    assert!(plan_undo_move(&fixture.journal, &fixture.id,).is_err());

    assert!(!fixture.source.exists());

    assert_eq!(fs::read(&fixture.destination).unwrap(), b"xyz");
}

#[test]
fn rejects_replacement_with_identical_content() {
    let fixture = Fixture::new();

    let retained = fixture.destination.with_file_name("retained.txt");

    fs::rename(&fixture.destination, &retained).unwrap();

    fs::write(&fixture.destination, b"abc").unwrap();

    assert!(plan_undo_move(&fixture.journal, &fixture.id,).is_err());

    assert!(retained.exists());
    assert!(fixture.destination.exists());
    assert!(!fixture.source.exists());
}

#[test]
fn undo_preserves_occupied_original_path() {
    let fixture = Fixture::new();

    let plan = plan_undo_move(&fixture.journal, &fixture.id).unwrap();

    fs::write(&fixture.source, b"existing").unwrap();

    let tracked = execute_undo_move(&fixture.journal, &plan).unwrap();

    assert!(!tracked.succeeded());

    assert_eq!(fs::read(&fixture.source).unwrap(), b"existing");

    assert_eq!(fs::read(&fixture.destination).unwrap(), b"abc");
}

#[test]
fn prevents_repeating_completed_move_undo() {
    let fixture = Fixture::new();

    let plan = plan_undo_move(&fixture.journal, &fixture.id).unwrap();

    let tracked = execute_undo_move(&fixture.journal, &plan).unwrap();

    assert!(tracked.succeeded());
    assert!(tracked.recorded());

    fs::rename(&fixture.source, &fixture.destination).unwrap();

    assert!(plan_undo_move(&fixture.journal, &fixture.id,).is_err());

    assert!(fixture.destination.exists());
}
