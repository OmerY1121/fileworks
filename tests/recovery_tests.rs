use fileworks::core::journal::{Journal, OperationKind, OperationOutcome};
use fileworks::core::recovery::{PathState, RecoveryStatus, inspect_unresolved};
use std::fs;
use std::io;
use std::path::PathBuf;

struct Fixture {
    _directory: tempfile::TempDir,
    journal: Journal,
    source: PathBuf,
    destination: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();

        let journal = Journal::open(directory.path().join("history")).unwrap();

        let source = directory.path().join("source.txt");
        let destination = directory.path().join("destination.txt");

        Self {
            _directory: directory,
            journal,
            source,
            destination,
        }
    }

    fn begin(&self) -> String {
        self.journal
            .begin(
                OperationKind::Move,
                &self.source,
                Some(&self.destination),
                3,
            )
            .unwrap()
    }
}

#[test]
fn detects_source_only() {
    let fixture = Fixture::new();

    fs::write(&fixture.source, b"abc").unwrap();

    let id = fixture.begin();

    let report = inspect_unresolved(&fixture.journal, &id).unwrap();

    assert_eq!(report.status, RecoveryStatus::SourceOnly);

    assert_eq!(report.destination, PathState::Missing);

    assert_eq!(fs::read(&fixture.source).unwrap(), b"abc");

    assert!(!fixture.destination.exists());
}

#[test]
fn detects_destination_only() {
    let fixture = Fixture::new();

    fs::write(&fixture.destination, b"abc").unwrap();

    let id = fixture.begin();

    let report = inspect_unresolved(&fixture.journal, &id).unwrap();

    assert_eq!(report.status, RecoveryStatus::DestinationOnly);

    assert_eq!(report.source, PathState::Missing);
    assert!(!fixture.source.exists());

    assert_eq!(fs::read(&fixture.destination).unwrap(), b"abc");
}

#[test]
fn detects_matching_copies() {
    let fixture = Fixture::new();

    fs::write(&fixture.source, b"abc").unwrap();
    fs::write(&fixture.destination, b"abc").unwrap();

    let id = fixture.begin();

    let report = inspect_unresolved(&fixture.journal, &id).unwrap();

    assert_eq!(report.status, RecoveryStatus::BothMatching);

    assert_eq!(report.source, report.destination);
    assert!(fixture.source.exists());
    assert!(fixture.destination.exists());
}

#[test]
fn detects_different_content_with_same_size() {
    let fixture = Fixture::new();

    fs::write(&fixture.source, b"abc").unwrap();
    fs::write(&fixture.destination, b"xyz").unwrap();

    let id = fixture.begin();

    let report = inspect_unresolved(&fixture.journal, &id).unwrap();

    assert_eq!(report.status, RecoveryStatus::BothDifferent);

    assert_eq!(fs::read(&fixture.source).unwrap(), b"abc");

    assert_eq!(fs::read(&fixture.destination).unwrap(), b"xyz");
}

#[test]
fn detects_missing_source_and_destination() {
    let fixture = Fixture::new();

    let id = fixture.begin();

    let report = inspect_unresolved(&fixture.journal, &id).unwrap();

    assert_eq!(report.status, RecoveryStatus::BothMissing);
}

#[test]
fn rejects_finalized_operations() {
    let fixture = Fixture::new();

    let id = fixture.begin();

    fixture
        .journal
        .finish(&id, OperationOutcome::Completed, None, None)
        .unwrap();

    let error = inspect_unresolved(&fixture.journal, &id).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn rejects_unsupported_operation_kind() {
    let fixture = Fixture::new();

    let id = fixture
        .journal
        .begin(
            OperationKind::BatchCopy,
            &fixture.source,
            Some(&fixture.destination),
            3,
        )
        .unwrap();

    let error = inspect_unresolved(&fixture.journal, &id).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::Unsupported);
}

#[test]
fn inspection_does_not_finalize_journal() {
    let fixture = Fixture::new();

    fs::write(&fixture.source, b"abc").unwrap();
    fs::write(&fixture.destination, b"abc").unwrap();

    let id = fixture.begin();

    inspect_unresolved(&fixture.journal, &id).unwrap();

    let entry = fixture.journal.get(&id).unwrap();

    assert!(entry.unresolved());
    assert!(entry.finish.is_none());

    assert!(fixture.source.exists());
    assert!(fixture.destination.exists());
}

#[test]
fn rejects_directory_instead_of_regular_file() {
    let fixture = Fixture::new();

    fs::create_dir(&fixture.source).unwrap();

    let id = fixture.begin();

    let error = inspect_unresolved(&fixture.journal, &id).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
}

#[cfg(unix)]
#[test]
fn rejects_symbolic_link_during_recovery() {
    use std::os::unix::fs::symlink;

    let fixture = Fixture::new();

    fs::write(&fixture.source, b"abc").unwrap();

    symlink(&fixture.source, &fixture.destination).unwrap();

    let id = fixture.begin();

    assert!(inspect_unresolved(&fixture.journal, &id,).is_err());

    assert_eq!(fs::read(&fixture.source).unwrap(), b"abc");
}
