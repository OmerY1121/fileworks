use fileonaut::core::conflicts::{
    CopyConflictPolicy, CopyOperationOutcome, CopyOperationPlan, execute_copy_operation,
    plan_copy_operation,
};
use fileonaut::core::journal::Journal;
use std::fs;
use std::io;
use std::path::PathBuf;

struct Fixture {
    _directory: tempfile::TempDir,
    journal: Journal,
    source: PathBuf,
    destination: PathBuf,
    backup: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();

        let journal = Journal::open(directory.path().join("history")).unwrap();

        let source = directory.path().join("source.txt");
        let destination = directory.path().join("target.txt");
        let backup = directory.path().join("backup.txt");

        fs::write(&source, b"new").unwrap();

        Self {
            _directory: directory,
            journal,
            source,
            destination,
            backup,
        }
    }

    fn plan(&self, policy: CopyConflictPolicy) -> io::Result<CopyOperationPlan> {
        plan_copy_operation(&self.source, &self.destination, &policy)
    }

    fn overwrite_policy(&self) -> CopyConflictPolicy {
        CopyConflictPolicy::Overwrite {
            backup: self.backup.clone(),
        }
    }
}

#[test]
fn unified_policy_defaults_to_reject() {
    assert_eq!(CopyConflictPolicy::default(), CopyConflictPolicy::Reject);
}

#[test]
fn unified_reject_preserves_destination() {
    let fixture = Fixture::new();

    fs::write(&fixture.destination, b"old").unwrap();

    let error = fixture.plan(CopyConflictPolicy::Reject).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);

    assert_eq!(fs::read(&fixture.destination).unwrap(), b"old");

    assert!(fixture.journal.entries().unwrap().is_empty());
}

#[test]
fn unified_skip_does_not_modify_files() {
    let fixture = Fixture::new();

    fs::write(&fixture.destination, b"old").unwrap();

    let plan = fixture.plan(CopyConflictPolicy::Skip).unwrap();

    let outcome = execute_copy_operation(&fixture.journal, &plan).unwrap();

    assert!(matches!(outcome, CopyOperationOutcome::Skipped { .. }));

    assert_eq!(fs::read(&fixture.source).unwrap(), b"new");

    assert_eq!(fs::read(&fixture.destination).unwrap(), b"old");

    assert!(fixture.journal.entries().unwrap().is_empty());
}

#[test]
fn unified_rename_creates_tracked_copy() {
    let fixture = Fixture::new();

    fs::write(&fixture.destination, b"old").unwrap();

    let plan = fixture.plan(CopyConflictPolicy::Rename).unwrap();

    let outcome = execute_copy_operation(&fixture.journal, &plan).unwrap();

    let CopyOperationOutcome::Copied(tracked) = outcome else {
        panic!("Expected tracked copy");
    };

    assert!(tracked.succeeded());
    assert!(tracked.recorded());

    let copy = tracked.result.unwrap();

    assert_eq!(copy.destination.file_name().unwrap(), "target (1).txt");

    assert_eq!(fs::read(copy.destination).unwrap(), b"new");

    assert_eq!(fs::read(&fixture.destination).unwrap(), b"old");

    assert_eq!(fixture.journal.entries().unwrap().len(), 1);
}

#[test]
fn unified_overwrite_preserves_original_backup() {
    let fixture = Fixture::new();

    fs::write(&fixture.destination, b"old").unwrap();

    let plan = fixture.plan(fixture.overwrite_policy()).unwrap();

    let outcome = execute_copy_operation(&fixture.journal, &plan).unwrap();

    let CopyOperationOutcome::Overwritten(report) = outcome else {
        panic!("Expected overwrite");
    };

    assert!(report.succeeded());
    assert!(report.recorded());

    assert_eq!(fs::read(&fixture.destination).unwrap(), b"new");

    assert_eq!(fs::read(&fixture.backup).unwrap(), b"old");

    assert_eq!(fs::read(&fixture.source).unwrap(), b"new");
}

#[test]
fn overwrite_without_conflict_uses_normal_copy() {
    let fixture = Fixture::new();

    let plan = fixture.plan(fixture.overwrite_policy()).unwrap();

    assert!(matches!(&plan, CopyOperationPlan::Copy(_)));

    let outcome = execute_copy_operation(&fixture.journal, &plan).unwrap();

    let CopyOperationOutcome::Copied(tracked) = outcome else {
        panic!("Expected regular copy");
    };

    assert!(tracked.succeeded());
    assert!(tracked.recorded());
    assert!(!fixture.backup.exists());

    assert_eq!(fs::read(&fixture.destination).unwrap(), b"new");
}

#[test]
fn overwrite_preserves_existing_backup() {
    let fixture = Fixture::new();

    fs::write(&fixture.destination, b"old").unwrap();
    fs::write(&fixture.backup, b"existing").unwrap();

    assert!(fixture.plan(fixture.overwrite_policy()).is_err());

    assert_eq!(fs::read(&fixture.destination).unwrap(), b"old");

    assert_eq!(fs::read(&fixture.backup).unwrap(), b"existing");
}

#[test]
fn late_conflict_does_not_trigger_unplanned_overwrite() {
    let fixture = Fixture::new();

    let plan = fixture.plan(fixture.overwrite_policy()).unwrap();

    fs::write(&fixture.destination, b"existing").unwrap();

    let outcome = execute_copy_operation(&fixture.journal, &plan).unwrap();

    let CopyOperationOutcome::Copied(tracked) = outcome else {
        panic!("Expected original copy plan");
    };

    assert!(!tracked.succeeded());
    assert!(tracked.recorded());

    assert_eq!(fs::read(&fixture.destination).unwrap(), b"existing");

    assert_eq!(fs::read(&fixture.source).unwrap(), b"new");

    assert!(!fixture.backup.exists());
}

#[test]
fn overwrite_rejects_directory_destination() {
    let fixture = Fixture::new();

    fs::create_dir(&fixture.destination).unwrap();

    assert!(fixture.plan(fixture.overwrite_policy()).is_err());

    assert!(fixture.destination.is_dir());
    assert!(!fixture.backup.exists());

    assert_eq!(fs::read(&fixture.source).unwrap(), b"new");
}
