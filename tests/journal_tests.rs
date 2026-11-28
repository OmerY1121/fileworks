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

#[test]
fn archive_journal_preserves_multiple_inputs_after_reopen() {
    let fixture = tempfile::tempdir().unwrap();

    let inputs = vec![
        fixture.path().join("first.txt"),
        fixture.path().join("second.txt"),
    ];

    let destination = fixture.path().join("backup.zip");

    let root = fixture.path().join("journal");

    let id = {
        let journal = Journal::open(&root).unwrap();

        let id = journal
            .begin_archive(OperationKind::ArchiveCreate, &inputs, Some(&destination))
            .unwrap();

        journal
            .finish(
                &id,
                OperationOutcome::Completed,
                None,
                Some("Archive completed".into()),
            )
            .unwrap();

        id
    };

    let journal = Journal::open(&root).unwrap();
    let entry = journal.get(&id).unwrap();

    assert_eq!(entry.start.kind, OperationKind::ArchiveCreate);
    assert_eq!(entry.start.archive_inputs, inputs);
    assert_eq!(entry.start.destination, Some(destination));

    assert_eq!(entry.finish.unwrap().outcome, OperationOutcome::Completed);
}

#[test]
fn archive_journal_preserves_unresolved_operations() {
    let fixture = tempfile::tempdir().unwrap();

    let journal = Journal::open(fixture.path()).unwrap();

    let id = journal
        .begin_archive(
            OperationKind::ArchiveExtract,
            &[fixture.path().join("backup.zip")],
            Some(&fixture.path().join("output")),
        )
        .unwrap();

    let unresolved = journal.unresolved().unwrap();

    assert_eq!(unresolved.len(), 1);
    assert_eq!(unresolved[0].start.id, id);
    assert!(unresolved[0].unresolved());
}

#[test]
fn archive_journal_rejects_invalid_records() {
    let fixture = tempfile::tempdir().unwrap();
    let journal = Journal::open(fixture.path()).unwrap();

    assert!(
        journal
            .begin_archive(OperationKind::ArchiveCreate, &[], None,)
            .is_err()
    );

    assert!(
        journal
            .begin_archive(
                OperationKind::Copy,
                &[fixture.path().join("source.txt")],
                None,
            )
            .is_err()
    );

    let excessive = vec![fixture.path().join("source.txt"); 4097];

    assert!(
        journal
            .begin_archive(OperationKind::ArchiveCreate, &excessive, None,)
            .is_err()
    );

    assert!(journal.entries().unwrap().is_empty());
}

#[test]
fn legacy_journal_records_remain_compatible() {
    let fixture = tempfile::tempdir().unwrap();
    let journal = Journal::open(fixture.path()).unwrap();

    let id = journal
        .begin(
            OperationKind::Copy,
            &fixture.path().join("source.txt"),
            Some(&fixture.path().join("destination.txt")),
            100,
        )
        .unwrap();

    let raw = fs::read_to_string(fixture.path().join(format!("{id}.started.json"))).unwrap();

    assert!(!raw.contains("archive_inputs"));

    let record = journal.get(&id).unwrap();

    assert!(record.start.archive_inputs.is_empty());
    assert_eq!(record.start.kind, OperationKind::Copy);
}
