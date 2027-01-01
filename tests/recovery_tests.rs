use fileonaut::core::journal::{Journal, OperationKind, OperationOutcome};
use fileonaut::core::recovery::{PathState, RecoveryStatus, inspect_unresolved};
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

mod archive_recovery_tests {
    use super::*;

    use fileonaut::core::recovery::{
        ArchivePathState, acknowledge_archive, inspect_archive_unresolved,
    };

    #[test]
    fn inspects_interrupted_archive_creation() {
        let fixture = Fixture::new();

        fs::write(&fixture.source, b"abc").unwrap();

        let id = fixture
            .journal
            .begin_archive(
                OperationKind::ArchiveCreate,
                std::slice::from_ref(&fixture.source),
                Some(&fixture.destination),
            )
            .unwrap();

        let report = inspect_archive_unresolved(&fixture.journal, &id).unwrap();

        assert_eq!(report.inputs[0].state, ArchivePathState::File { bytes: 3 });

        assert_eq!(report.destination.unwrap().state, ArchivePathState::Missing);

        assert!(!report.completion_verified);
        assert!(!report.read_only_operation);

        assert!(fixture.journal.get(&id).unwrap().unresolved());

        assert_eq!(fs::read(&fixture.source).unwrap(), b"abc");
    }

    #[test]
    fn existing_destination_does_not_prove_completion() {
        let fixture = Fixture::new();

        fs::write(&fixture.source, b"source").unwrap();
        fs::write(&fixture.destination, b"unverified").unwrap();

        let id = fixture
            .journal
            .begin_archive(
                OperationKind::ArchiveCreate,
                std::slice::from_ref(&fixture.source),
                Some(&fixture.destination),
            )
            .unwrap();

        let report = inspect_archive_unresolved(&fixture.journal, &id).unwrap();

        assert_eq!(
            report.destination.unwrap().state,
            ArchivePathState::File { bytes: 10 }
        );

        assert!(!report.completion_verified);

        assert_eq!(fs::read(&fixture.destination).unwrap(), b"unverified");
    }

    #[test]
    fn inspects_extraction_destination_directories() {
        let fixture = Fixture::new();

        fs::write(&fixture.source, b"archive").unwrap();
        fs::create_dir(&fixture.destination).unwrap();

        fs::write(fixture.destination.join("data.txt"), b"retained").unwrap();

        let id = fixture
            .journal
            .begin_archive(
                OperationKind::ArchiveExtract,
                std::slice::from_ref(&fixture.source),
                Some(&fixture.destination),
            )
            .unwrap();

        let report = inspect_archive_unresolved(&fixture.journal, &id).unwrap();

        assert_eq!(
            report.destination.unwrap().state,
            ArchivePathState::Directory
        );

        assert!(!report.completion_verified);

        assert_eq!(
            fs::read(fixture.destination.join("data.txt")).unwrap(),
            b"retained"
        );
    }

    #[test]
    fn supports_read_only_archive_recovery() {
        let fixture = Fixture::new();

        fs::write(&fixture.source, b"archive").unwrap();

        let id = fixture
            .journal
            .begin_archive(
                OperationKind::ArchiveInspect,
                std::slice::from_ref(&fixture.source),
                None,
            )
            .unwrap();

        let report = inspect_archive_unresolved(&fixture.journal, &id).unwrap();

        assert!(report.read_only_operation);
        assert!(!report.completion_verified);
        assert!(report.destination.is_none());
    }

    #[test]
    fn preserves_all_archive_input_states() {
        let fixture = Fixture::new();

        fs::write(&fixture.source, b"abc").unwrap();

        let inputs = vec![fixture.source.clone(), fixture.destination.clone()];

        let id = fixture
            .journal
            .begin_archive(OperationKind::ArchiveDiff, &inputs, None)
            .unwrap();

        let report = inspect_archive_unresolved(&fixture.journal, &id).unwrap();

        assert_eq!(report.inputs.len(), 2);

        assert_eq!(report.inputs[0].state, ArchivePathState::File { bytes: 3 });

        assert_eq!(report.inputs[1].state, ArchivePathState::Missing);
    }

    #[test]
    fn acknowledges_without_modifying_user_files() {
        let fixture = Fixture::new();

        fs::write(&fixture.source, b"source").unwrap();
        fs::write(&fixture.destination, b"destination").unwrap();

        let id = fixture
            .journal
            .begin_archive(
                OperationKind::ArchiveCreate,
                std::slice::from_ref(&fixture.source),
                Some(&fixture.destination),
            )
            .unwrap();

        acknowledge_archive(&fixture.journal, &id).unwrap();

        let entry = fixture.journal.get(&id).unwrap();

        assert!(!entry.unresolved());

        assert_eq!(entry.finish.unwrap().outcome, OperationOutcome::Unconfirmed);

        assert_eq!(fs::read(&fixture.source).unwrap(), b"source");

        assert_eq!(fs::read(&fixture.destination).unwrap(), b"destination");

        assert!(fixture.journal.unresolved().unwrap().is_empty());

        assert!(acknowledge_archive(&fixture.journal, &id).is_err());

        assert!(inspect_archive_unresolved(&fixture.journal, &id).is_err());
    }

    #[test]
    fn rejects_legacy_operations_in_archive_recovery() {
        let fixture = Fixture::new();

        let id = fixture.begin();

        assert!(inspect_archive_unresolved(&fixture.journal, &id).is_err());

        assert!(acknowledge_archive(&fixture.journal, &id).is_err());

        assert!(fixture.journal.get(&id).unwrap().unresolved());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symbolic_link_inputs_and_ancestors() {
        use std::os::unix::fs::symlink;

        let fixture = Fixture::new();

        fs::write(&fixture.source, b"abc").unwrap();

        symlink(&fixture.source, &fixture.destination).unwrap();

        let linked_directory = fixture.source.parent().unwrap().join("linked-directory");

        symlink(fixture.source.parent().unwrap(), &linked_directory).unwrap();

        let inputs = vec![
            fixture.destination.clone(),
            linked_directory.join("source.txt"),
        ];

        let id = fixture
            .journal
            .begin_archive(OperationKind::ArchiveAdvise, &inputs, None)
            .unwrap();

        let report = inspect_archive_unresolved(&fixture.journal, &id).unwrap();

        for input in report.inputs {
            assert_eq!(input.state, ArchivePathState::LinkOrReparsePoint);
        }

        assert_eq!(fs::read(&fixture.source).unwrap(), b"abc");
    }
}
