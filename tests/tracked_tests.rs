use fileworks::core::journal::{Journal, OperationKind, OperationOutcome};
use fileworks::core::moving::{MoveDecision, MoveOutcome, plan_move};
use fileworks::core::operations::{ConflictPolicy, CopyPhase, plan_copy};
use fileworks::core::tracked::{tracked_copy, tracked_copy_with_progress, tracked_move};
use std::fs;
use std::sync::atomic::AtomicBool;

#[test]
fn records_successful_copy() {
    let fixture = tempfile::tempdir().unwrap();

    let journal = Journal::open(fixture.path().join("history")).unwrap();

    let source = fixture.path().join("source.txt");
    let destination = fixture.path().join("copy.txt");

    fs::write(&source, b"abc").unwrap();

    let plan = plan_copy(&source, &destination).unwrap();

    let tracked = tracked_copy(&journal, &plan).unwrap();

    assert!(tracked.succeeded());
    assert!(tracked.recorded());

    let entry = journal.get(&tracked.operation_id).unwrap();

    assert_eq!(entry.start.kind, OperationKind::Copy);
    assert_eq!(entry.start.bytes, 3);

    let finish = entry.finish.unwrap();

    assert_eq!(finish.outcome, OperationOutcome::Completed);

    assert_eq!(finish.hash, Some(tracked.result.unwrap().hash));

    assert_eq!(fs::read(source).unwrap(), b"abc");
    assert_eq!(fs::read(destination).unwrap(), b"abc");
}

#[test]
fn records_failed_copy() {
    let fixture = tempfile::tempdir().unwrap();

    let journal = Journal::open(fixture.path().join("history")).unwrap();

    let source = fixture.path().join("source.txt");
    let destination = fixture.path().join("copy.txt");

    fs::write(&source, b"abc").unwrap();

    let plan = plan_copy(&source, &destination).unwrap();

    fs::write(&destination, b"existing").unwrap();

    let tracked = tracked_copy(&journal, &plan).unwrap();

    assert!(!tracked.succeeded());
    assert!(tracked.recorded());

    let finish = journal.get(&tracked.operation_id).unwrap().finish.unwrap();

    assert_eq!(finish.outcome, OperationOutcome::Failed);

    assert!(finish.message.is_some());

    assert_eq!(fs::read(source).unwrap(), b"abc");
    assert_eq!(fs::read(destination).unwrap(), b"existing");
}

#[test]
fn records_cancelled_copy() {
    let fixture = tempfile::tempdir().unwrap();

    let journal = Journal::open(fixture.path().join("history")).unwrap();

    let source = fixture.path().join("source.txt");
    let destination = fixture.path().join("copy.txt");

    fs::write(&source, b"abc").unwrap();

    let plan = plan_copy(&source, &destination).unwrap();

    let cancel = AtomicBool::new(true);

    let tracked = tracked_copy_with_progress(&journal, &plan, &cancel, |_| {}).unwrap();

    assert!(!tracked.succeeded());
    assert!(tracked.recorded());

    let finish = journal.get(&tracked.operation_id).unwrap().finish.unwrap();

    assert_eq!(finish.outcome, OperationOutcome::Cancelled);

    assert!(!destination.exists());
    assert_eq!(fs::read(source).unwrap(), b"abc");
}

#[test]
fn records_successful_move() {
    let fixture = tempfile::tempdir().unwrap();

    let journal = Journal::open(fixture.path().join("history")).unwrap();

    let source = fixture.path().join("source.txt");
    let destination = fixture.path().join("moved.txt");

    fs::write(&source, b"abc").unwrap();

    let MoveDecision::Planned(plan) =
        plan_move(&source, &destination, ConflictPolicy::Reject).unwrap()
    else {
        panic!("Expected move plan");
    };

    let tracked = tracked_move(&journal, &plan).unwrap();

    assert!(tracked.recorded());

    assert!(matches!(tracked.result, Ok(MoveOutcome::Moved(_))));

    let entry = journal.get(&tracked.operation_id).unwrap();

    assert_eq!(entry.start.kind, OperationKind::Move);

    assert_eq!(entry.finish.unwrap().outcome, OperationOutcome::Completed);

    assert!(!source.exists());
    assert_eq!(fs::read(destination).unwrap(), b"abc");
}

#[test]
fn records_failed_move() {
    let fixture = tempfile::tempdir().unwrap();

    let journal = Journal::open(fixture.path().join("history")).unwrap();

    let source = fixture.path().join("source.txt");
    let destination = fixture.path().join("moved.txt");

    fs::write(&source, b"abc").unwrap();

    let MoveDecision::Planned(plan) =
        plan_move(&source, &destination, ConflictPolicy::Reject).unwrap()
    else {
        panic!("Expected move plan");
    };

    fs::write(&destination, b"existing").unwrap();

    let tracked = tracked_move(&journal, &plan).unwrap();

    assert!(!tracked.succeeded());
    assert!(tracked.recorded());

    let finish = journal.get(&tracked.operation_id).unwrap().finish.unwrap();

    assert_eq!(finish.outcome, OperationOutcome::Failed);

    assert_eq!(fs::read(source).unwrap(), b"abc");

    assert_eq!(fs::read(destination).unwrap(), b"existing");
}

#[test]
fn refuses_operation_when_journal_cannot_start() {
    let fixture = tempfile::tempdir().unwrap();

    let history = fixture.path().join("history");
    let journal = Journal::open(&history).unwrap();

    let source = fixture.path().join("source.txt");
    let destination = fixture.path().join("copy.txt");

    fs::write(&source, b"abc").unwrap();

    let plan = plan_copy(&source, &destination).unwrap();

    fs::remove_dir(&history).unwrap();

    assert!(tracked_copy(&journal, &plan).is_err());

    assert!(!destination.exists());
    assert_eq!(fs::read(source).unwrap(), b"abc");
}

#[test]
fn journal_start_exists_before_copying() {
    let fixture = tempfile::tempdir().unwrap();

    let journal = Journal::open(fixture.path().join("history")).unwrap();

    let source = fixture.path().join("source.txt");
    let destination = fixture.path().join("copy.txt");

    fs::write(&source, b"abc").unwrap();

    let plan = plan_copy(&source, &destination).unwrap();

    let cancel = AtomicBool::new(false);
    let mut checked = false;

    let tracked = tracked_copy_with_progress(&journal, &plan, &cancel, |event| {
        if !checked && event.phase == CopyPhase::Copying {
            let unresolved = journal.unresolved().unwrap();

            assert_eq!(unresolved.len(), 1);
            assert!(!destination.exists());

            checked = true;
        }
    })
    .unwrap();

    assert!(checked);
    assert!(tracked.succeeded());
    assert!(journal.unresolved().unwrap().is_empty());
}

#[test]
fn preserves_completed_copy_when_journal_finish_fails() {
    let fixture = tempfile::tempdir().unwrap();

    let history = fixture.path().join("history");
    let backup = fixture.path().join("history-backup");

    let journal = Journal::open(&history).unwrap();

    let source = fixture.path().join("source.txt");
    let destination = fixture.path().join("copy.txt");

    fs::write(&source, b"abc").unwrap();

    let plan = plan_copy(&source, &destination).unwrap();

    let cancel = AtomicBool::new(false);

    let tracked = tracked_copy_with_progress(&journal, &plan, &cancel, |event| {
        if event.phase == CopyPhase::Completed {
            fs::rename(&history, &backup).unwrap();
        }
    })
    .unwrap();

    assert!(tracked.succeeded());
    assert!(!tracked.recorded());
    assert!(tracked.journal_error.is_some());

    assert_eq!(fs::read(source).unwrap(), b"abc");
    assert_eq!(fs::read(destination).unwrap(), b"abc");

    fs::rename(&backup, &history).unwrap();

    let entry = journal.get(&tracked.operation_id).unwrap();

    assert!(entry.unresolved());
}
