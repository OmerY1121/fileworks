use fileworks::core::journal::{Journal, OperationKind, OperationOutcome};
use std::fs;
use std::io;
use std::path::Path;

#[test]
fn creates_empty_journal() {
    let fixture = tempfile::tempdir().unwrap();

    let journal = Journal::open(fixture.path().join("history")).unwrap();

    assert!(journal.entries().unwrap().is_empty());
}

#[test]
fn records_operation_start() {
    let fixture = tempfile::tempdir().unwrap();
    let journal = Journal::open(fixture.path()).unwrap();

    let id = journal
        .begin(
            OperationKind::Copy,
            Path::new("source.txt"),
            Some(Path::new("copy.txt")),
            100,
        )
        .unwrap();

    let entry = journal.get(&id).unwrap();

    assert_eq!(entry.start.id, id);
    assert_eq!(entry.start.kind, OperationKind::Copy);
    assert_eq!(entry.start.bytes, 100);
    assert!(entry.start.source.is_absolute());
    assert!(entry.unresolved());
}

#[test]
fn records_completed_operation() {
    let fixture = tempfile::tempdir().unwrap();
    let journal = Journal::open(fixture.path()).unwrap();

    let id = journal
        .begin(
            OperationKind::Copy,
            Path::new("source.txt"),
            Some(Path::new("copy.txt")),
            3,
        )
        .unwrap();

    journal
        .finish(
            &id,
            OperationOutcome::Completed,
            Some("test-hash".into()),
            None,
        )
        .unwrap();

    let entry = journal.get(&id).unwrap();

    assert!(!entry.unresolved());

    let finish = entry.finish.unwrap();

    assert_eq!(finish.outcome, OperationOutcome::Completed);

    assert_eq!(finish.hash.as_deref(), Some("test-hash"));
}

#[test]
fn persists_history_after_reopening() {
    let fixture = tempfile::tempdir().unwrap();

    let id = {
        let journal = Journal::open(fixture.path()).unwrap();

        let id = journal
            .begin(
                OperationKind::Move,
                Path::new("source.txt"),
                Some(Path::new("target.txt")),
                42,
            )
            .unwrap();

        journal
            .finish(&id, OperationOutcome::SourceRetained, None, None)
            .unwrap();

        id
    };

    let reopened = Journal::open(fixture.path()).unwrap();

    let entry = reopened.get(&id).unwrap();

    assert_eq!(
        entry.finish.unwrap().outcome,
        OperationOutcome::SourceRetained
    );

    assert_eq!(reopened.entries().unwrap().len(), 1);
}

#[test]
fn detects_unresolved_operations() {
    let fixture = tempfile::tempdir().unwrap();
    let journal = Journal::open(fixture.path()).unwrap();

    let pending = journal
        .begin(
            OperationKind::Move,
            Path::new("pending.txt"),
            Some(Path::new("target.txt")),
            100,
        )
        .unwrap();

    let completed = journal
        .begin(
            OperationKind::Copy,
            Path::new("completed.txt"),
            Some(Path::new("copy.txt")),
            50,
        )
        .unwrap();

    journal
        .finish(&completed, OperationOutcome::Completed, None, None)
        .unwrap();

    let unresolved = journal.unresolved().unwrap();

    assert_eq!(unresolved.len(), 1);
    assert_eq!(unresolved[0].start.id, pending);
}

#[test]
fn prevents_overwriting_operation_result() {
    let fixture = tempfile::tempdir().unwrap();
    let journal = Journal::open(fixture.path()).unwrap();

    let id = journal
        .begin(OperationKind::Copy, Path::new("source.txt"), None, 0)
        .unwrap();

    journal
        .finish(&id, OperationOutcome::Completed, None, None)
        .unwrap();

    let error = journal
        .finish(&id, OperationOutcome::Failed, None, None)
        .unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);

    assert_eq!(
        journal.get(&id).unwrap().finish.unwrap().outcome,
        OperationOutcome::Completed
    );
}

#[test]
fn preserves_unicode_paths() {
    let fixture = tempfile::tempdir().unwrap();
    let journal = Journal::open(fixture.path()).unwrap();

    let source = fixture.path().join("Ölçüm.txt");
    let destination = fixture.path().join("Sonuçlar.txt");

    let id = journal
        .begin(OperationKind::Rename, &source, Some(&destination), 12)
        .unwrap();

    let entry = journal.get(&id).unwrap();

    assert_eq!(entry.start.source, source);
    assert_eq!(entry.start.destination, Some(destination));
}

#[test]
fn rejects_invalid_operation_ids() {
    let fixture = tempfile::tempdir().unwrap();
    let journal = Journal::open(fixture.path()).unwrap();

    for id in ["", "../outside", "op-/outside"] {
        assert_eq!(
            journal.get(id).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }
}

#[test]
fn ignores_unpublished_temporary_records() {
    let fixture = tempfile::tempdir().unwrap();
    let journal = Journal::open(fixture.path()).unwrap();

    fs::write(fixture.path().join("op-incomplete.tmp"), b"incomplete JSON").unwrap();

    assert!(journal.entries().unwrap().is_empty());
}

#[test]
fn reports_corrupted_operation_record() {
    let fixture = tempfile::tempdir().unwrap();
    let journal = Journal::open(fixture.path()).unwrap();

    fs::write(
        fixture.path().join("op-invalid.started.json"),
        b"invalid JSON",
    )
    .unwrap();

    assert!(journal.entries().is_err());
}
