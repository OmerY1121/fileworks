use fileworks::core::batch::{
    BatchStop, execute_tracked_batch_copy, execute_tracked_batch_move, plan_batch_copy,
    plan_batch_move, plan_directory_copy,
};
use fileworks::core::journal::{Journal, OperationKind, OperationOutcome};
use fileworks::core::operations::CopyPhase;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

struct Fixture {
    _directory: tempfile::TempDir,
    journal: Journal,
    source: PathBuf,
    target: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();

        let journal = Journal::open(directory.path().join("history")).unwrap();

        let source = directory.path().join("source");
        let target = directory.path().join("target");

        fs::create_dir(&source).unwrap();
        fs::create_dir(&target).unwrap();

        fs::write(source.join("a.txt"), b"abc").unwrap();
        fs::write(source.join("b.txt"), b"hello").unwrap();

        Self {
            _directory: directory,
            journal,
            source,
            target,
        }
    }

    fn files(&self) -> Vec<PathBuf> {
        vec![self.source.join("a.txt"), self.source.join("b.txt")]
    }
}

#[test]
fn tracks_every_file_in_batch_copy() {
    let fixture = Fixture::new();

    let plan = plan_batch_copy(&fixture.files(), &fixture.target).unwrap();

    let report =
        execute_tracked_batch_copy(&fixture.journal, &plan, &AtomicBool::new(false), |_, _| {});

    assert!(report.completed());
    assert_eq!(report.successful_files(), 2);

    let entries = fixture.journal.entries().unwrap();

    assert_eq!(entries.len(), 2);

    assert!(entries.iter().all(|entry| {
        entry.start.kind == OperationKind::Copy
            && entry
                .finish
                .as_ref()
                .is_some_and(|finish| finish.outcome == OperationOutcome::Completed)
    }));

    assert_eq!(fs::read(fixture.target.join("a.txt")).unwrap(), b"abc");
}

#[test]
fn tracks_directory_creation_and_nested_files() {
    let fixture = Fixture::new();

    let nested = fixture.source.join("nested");
    fs::create_dir(&nested).unwrap();
    fs::write(nested.join("c.txt"), b"nested").unwrap();

    let destination = fixture.target.join("tree");

    let plan = plan_directory_copy(&fixture.source, &destination).unwrap();

    let report =
        execute_tracked_batch_copy(&fixture.journal, &plan, &AtomicBool::new(false), |_, _| {});

    assert!(report.completed(), "Batch stopped: {:#?}", report.stop);
    assert_eq!(report.successful_files(), 3);
    assert_eq!(report.created_directories.len(), 2);
    assert_eq!(report.directory_operation_ids.len(), 2);

    assert_eq!(fixture.journal.entries().unwrap().len(), 5);

    assert_eq!(
        fs::read(destination.join("nested/c.txt")).unwrap(),
        b"nested"
    );
}

#[test]
fn tracked_copy_cancellation_preserves_completed_files() {
    let fixture = Fixture::new();

    let plan = plan_batch_copy(&fixture.files(), &fixture.target).unwrap();

    let cancel = AtomicBool::new(false);

    let report = execute_tracked_batch_copy(&fixture.journal, &plan, &cancel, |_, event| {
        if event.phase == CopyPhase::Completed {
            cancel.store(true, Ordering::Relaxed);
        }
    });

    assert!(report.cancelled());
    assert!(!report.completed());
    assert_eq!(report.successful_files(), 1);

    assert!(fixture.target.join("a.txt").exists());
    assert!(!fixture.target.join("b.txt").exists());

    assert_eq!(fixture.journal.entries().unwrap().len(), 1);
}

#[test]
fn tracked_batch_copy_stops_on_late_conflict() {
    let fixture = Fixture::new();

    let plan = plan_batch_copy(&fixture.files(), &fixture.target).unwrap();

    fs::write(fixture.target.join("b.txt"), b"existing").unwrap();

    let report =
        execute_tracked_batch_copy(&fixture.journal, &plan, &AtomicBool::new(false), |_, _| {});

    assert!(!report.completed());
    assert_eq!(report.successful_files(), 1);

    assert!(matches!(report.stop, Some(BatchStop::FileFailed { .. })));

    assert_eq!(fs::read(fixture.target.join("b.txt")).unwrap(), b"existing");

    assert!(fixture.source.join("a.txt").exists());
    assert!(fixture.source.join("b.txt").exists());
}

#[test]
fn batch_move_planning_is_read_only() {
    let fixture = Fixture::new();

    let plan = plan_batch_move(&fixture.files(), &fixture.target).unwrap();

    assert_eq!(plan.file_count(), 2);
    assert_eq!(plan.total_bytes(), 8);

    assert!(fixture.source.join("a.txt").exists());
    assert!(fixture.source.join("b.txt").exists());

    assert_eq!(fs::read_dir(&fixture.target).unwrap().count(), 0);

    assert!(fixture.journal.entries().unwrap().is_empty());
}

#[test]
fn moves_multiple_files_and_records_each_move() {
    let fixture = Fixture::new();

    let plan = plan_batch_move(&fixture.files(), &fixture.target).unwrap();

    let report = execute_tracked_batch_move(&fixture.journal, &plan, &AtomicBool::new(false));

    assert!(report.completed());
    assert_eq!(report.successful_files(), 2);

    assert!(!fixture.source.join("a.txt").exists());
    assert!(!fixture.source.join("b.txt").exists());

    assert_eq!(fs::read(fixture.target.join("a.txt")).unwrap(), b"abc");

    assert_eq!(fs::read(fixture.target.join("b.txt")).unwrap(), b"hello");

    let entries = fixture.journal.entries().unwrap();

    assert_eq!(entries.len(), 2);

    assert!(
        entries
            .iter()
            .all(|entry| { entry.start.kind == OperationKind::Move })
    );
}

#[test]
fn batch_move_preserves_files_on_cancellation() {
    let fixture = Fixture::new();

    let plan = plan_batch_move(&fixture.files(), &fixture.target).unwrap();

    let report = execute_tracked_batch_move(&fixture.journal, &plan, &AtomicBool::new(true));

    assert!(report.cancelled());
    assert!(!report.completed());
    assert!(report.files.is_empty());

    assert!(fixture.source.join("a.txt").exists());
    assert!(fixture.source.join("b.txt").exists());

    assert!(fixture.journal.entries().unwrap().is_empty());
}

#[test]
fn batch_move_preserves_partial_results() {
    let fixture = Fixture::new();

    let plan = plan_batch_move(&fixture.files(), &fixture.target).unwrap();

    fs::write(fixture.target.join("b.txt"), b"existing").unwrap();

    let report = execute_tracked_batch_move(&fixture.journal, &plan, &AtomicBool::new(false));

    assert!(!report.completed());
    assert_eq!(report.successful_files(), 1);

    assert!(!fixture.source.join("a.txt").exists());
    assert!(fixture.source.join("b.txt").exists());

    assert_eq!(fs::read(fixture.target.join("a.txt")).unwrap(), b"abc");

    assert_eq!(fs::read(fixture.target.join("b.txt")).unwrap(), b"existing");
}

#[test]
fn batch_move_rejects_duplicate_destinations() {
    let fixture = Fixture::new();

    let other = fixture.source.join("other");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("a.txt"), b"other").unwrap();

    let sources = vec![fixture.source.join("a.txt"), other.join("a.txt")];

    assert!(plan_batch_move(&sources, &fixture.target,).is_err());

    assert!(fixture.source.join("a.txt").exists());
    assert!(other.join("a.txt").exists());
}
