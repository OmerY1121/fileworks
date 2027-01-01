use fileonaut::core::hashing::HashAlgorithm;
use fileonaut::core::journal::{Journal, OperationOutcome};
use fileonaut::core::scanner::ScanOptions;
use fileonaut::core::storage::{
    AdvancedDuplicateReport, CleanupExecutionStatus, CleanupPreview, ScanCancellation, ScanLimits,
    execute_duplicate_cleanup, find_advanced_duplicates, restore_cleanup_move,
    simulate_duplicate_cleanup,
};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

struct Fixture {
    _base: TempDir,
    root: PathBuf,
    vault: PathBuf,
    journal: Journal,
}

impl Fixture {
    fn new() -> Self {
        let base = tempfile::tempdir().unwrap();

        let root = base.path().join("files");
        let vault = base.path().join("recovery");

        fs::create_dir(&root).unwrap();
        fs::create_dir(&vault).unwrap();

        let journal = Journal::open(base.path().join("journal")).unwrap();

        Self {
            _base: base,
            root,
            vault,
            journal,
        }
    }

    fn pair(&self) -> AdvancedDuplicateReport {
        fs::write(self.root.join("a"), b"hello").unwrap();
        fs::write(self.root.join("b"), b"hello").unwrap();

        analyze(&self.root)
    }
}

fn analyze(root: &Path) -> AdvancedDuplicateReport {
    find_advanced_duplicates(
        &[root.to_path_buf()],
        &ScanOptions::default(),
        ScanLimits::default(),
        HashAlgorithm::Blake3,
        &ScanCancellation::new(),
    )
    .unwrap()
}

fn preview(report: &AdvancedDuplicateReport, selections: &[(usize, usize)]) -> CleanupPreview {
    simulate_duplicate_cleanup(report, selections, &ScanCancellation::new()).unwrap()
}

#[test]
fn execution_requires_explicit_confirmation() {
    let fixture = Fixture::new();
    let report = fixture.pair();
    let approved = preview(&report, &[(0, 0)]);

    assert!(
        execute_duplicate_cleanup(
            &fixture.journal,
            &report,
            &approved,
            &fixture.vault,
            false,
            &ScanCancellation::new(),
        )
        .is_err()
    );

    assert_eq!(fs::read_dir(&fixture.root).unwrap().count(), 2,);

    assert!(fixture.journal.entries().unwrap().is_empty());
}

#[test]
fn moves_selected_file_without_permanent_deletion() {
    let fixture = Fixture::new();
    let report = fixture.pair();
    let approved = preview(&report, &[(0, 0)]);

    let result = execute_duplicate_cleanup(
        &fixture.journal,
        &report,
        &approved,
        &fixture.vault,
        true,
        &ScanCancellation::new(),
    )
    .unwrap();

    assert_eq!(result.status, CleanupExecutionStatus::Completed,);

    assert_eq!(result.completed_paths, 1);
    assert_eq!(result.remaining_paths(), 0);

    let item = &result.items[0];

    assert!(!item.source.exists());
    assert!(item.completed);
    assert_eq!(fs::read(&item.destination).unwrap(), b"hello");

    assert_eq!(
        fs::read(&report.groups[0].copies[1].paths[0]).unwrap(),
        b"hello",
    );
}

#[test]
fn completed_move_has_recovery_journal_record() {
    let fixture = Fixture::new();
    let report = fixture.pair();
    let approved = preview(&report, &[(0, 0)]);

    let result = execute_duplicate_cleanup(
        &fixture.journal,
        &report,
        &approved,
        &fixture.vault,
        true,
        &ScanCancellation::new(),
    )
    .unwrap();

    let item = &result.items[0];

    let entry = fixture
        .journal
        .get(item.operation_id.as_deref().unwrap())
        .unwrap();

    assert_eq!(entry.start.source, item.source);

    assert_eq!(entry.start.destination.as_ref(), Some(&item.destination),);

    assert!(entry.start.fingerprint.is_some());

    assert_eq!(entry.finish.unwrap().outcome, OperationOutcome::Completed,);
}

#[test]
fn changed_selected_content_invalidates_approval() {
    let fixture = Fixture::new();
    let report = fixture.pair();
    let approved = preview(&report, &[(0, 0)]);

    let path = &report.groups[0].copies[0].paths[0];

    fs::write(path, b"world").unwrap();

    assert!(
        execute_duplicate_cleanup(
            &fixture.journal,
            &report,
            &approved,
            &fixture.vault,
            true,
            &ScanCancellation::new(),
        )
        .is_err()
    );

    assert_eq!(fs::read(path).unwrap(), b"world");
    assert!(fixture.journal.entries().unwrap().is_empty());
}

#[test]
fn missing_retained_copy_invalidates_approval() {
    let fixture = Fixture::new();
    let report = fixture.pair();
    let approved = preview(&report, &[(0, 0)]);

    fs::remove_file(&report.groups[0].copies[1].paths[0]).unwrap();

    assert!(
        execute_duplicate_cleanup(
            &fixture.journal,
            &report,
            &approved,
            &fixture.vault,
            true,
            &ScanCancellation::new(),
        )
        .is_err()
    );

    assert!(report.groups[0].copies[0].paths[0].exists());
}

#[test]
fn altered_preview_is_rejected() {
    let fixture = Fixture::new();
    let report = fixture.pair();
    let mut approved = preview(&report, &[(0, 0)]);

    approved.requested_logical_bytes += 100;

    assert!(
        execute_duplicate_cleanup(
            &fixture.journal,
            &report,
            &approved,
            &fixture.vault,
            true,
            &ScanCancellation::new(),
        )
        .is_err()
    );

    assert_eq!(fs::read_dir(&fixture.root).unwrap().count(), 2,);
}

#[test]
fn incomplete_scan_cannot_be_executed() {
    let fixture = Fixture::new();
    let mut report = fixture.pair();

    report.complete = false;

    let approved = preview(&report, &[(0, 0)]);

    assert!(
        execute_duplicate_cleanup(
            &fixture.journal,
            &report,
            &approved,
            &fixture.vault,
            true,
            &ScanCancellation::new(),
        )
        .is_err()
    );
}

#[test]
fn cancelled_cleanup_preserves_source_files() {
    let fixture = Fixture::new();
    let report = fixture.pair();
    let approved = preview(&report, &[(0, 0)]);

    let cancellation = ScanCancellation::new();

    cancellation.cancel();

    assert!(
        execute_duplicate_cleanup(
            &fixture.journal,
            &report,
            &approved,
            &fixture.vault,
            true,
            &cancellation,
        )
        .is_err()
    );

    assert_eq!(fs::read_dir(&fixture.root).unwrap().count(), 2,);
}

#[test]
fn restore_returns_file_to_original_location() {
    let fixture = Fixture::new();
    let report = fixture.pair();
    let approved = preview(&report, &[(0, 0)]);

    let result = execute_duplicate_cleanup(
        &fixture.journal,
        &report,
        &approved,
        &fixture.vault,
        true,
        &ScanCancellation::new(),
    )
    .unwrap();

    let item = &result.items[0];

    let restored = restore_cleanup_move(
        &fixture.journal,
        item.operation_id.as_deref().unwrap(),
        &fixture.vault,
    )
    .unwrap();

    assert!(restored.succeeded());
    assert!(restored.recorded());

    assert_eq!(fs::read(&item.source).unwrap(), b"hello");
    assert!(!item.destination.exists());
}

#[test]
fn restore_never_overwrites_existing_file() {
    let fixture = Fixture::new();
    let report = fixture.pair();
    let approved = preview(&report, &[(0, 0)]);

    let result = execute_duplicate_cleanup(
        &fixture.journal,
        &report,
        &approved,
        &fixture.vault,
        true,
        &ScanCancellation::new(),
    )
    .unwrap();

    let item = &result.items[0];

    fs::write(&item.source, b"new file").unwrap();

    assert!(
        restore_cleanup_move(
            &fixture.journal,
            item.operation_id.as_deref().unwrap(),
            &fixture.vault,
        )
        .is_err()
    );

    assert_eq!(fs::read(&item.source).unwrap(), b"new file");
    assert_eq!(fs::read(&item.destination).unwrap(), b"hello");
}

#[test]
fn modified_recovery_file_cannot_be_restored() {
    let fixture = Fixture::new();
    let report = fixture.pair();
    let approved = preview(&report, &[(0, 0)]);

    let result = execute_duplicate_cleanup(
        &fixture.journal,
        &report,
        &approved,
        &fixture.vault,
        true,
        &ScanCancellation::new(),
    )
    .unwrap();

    let item = &result.items[0];

    fs::write(&item.destination, b"changed").unwrap();

    assert!(
        restore_cleanup_move(
            &fixture.journal,
            item.operation_id.as_deref().unwrap(),
            &fixture.vault,
        )
        .is_err()
    );

    assert!(!item.source.exists());
    assert_eq!(fs::read(&item.destination).unwrap(), b"changed");
}

#[test]
fn multiple_duplicate_groups_have_unique_destinations() {
    let fixture = Fixture::new();

    for (name, bytes) in [
        ("a", &b"abc"[..]),
        ("b", &b"abc"[..]),
        ("c", &b"hello"[..]),
        ("d", &b"hello"[..]),
    ] {
        fs::write(fixture.root.join(name), bytes).unwrap();
    }

    let report = analyze(&fixture.root);
    let approved = preview(&report, &[(0, 0), (1, 0)]);

    let result = execute_duplicate_cleanup(
        &fixture.journal,
        &report,
        &approved,
        &fixture.vault,
        true,
        &ScanCancellation::new(),
    )
    .unwrap();

    assert_eq!(result.completed_paths, 2);
    assert_eq!(result.items.len(), 2);

    assert_ne!(result.items[0].destination, result.items[1].destination,);

    assert_eq!(fs::read_dir(&fixture.root).unwrap().count(), 2,);
}

#[test]
fn hard_link_aliases_remain_recoverable() {
    let fixture = Fixture::new();

    let a = fixture.root.join("a");
    let alias = fixture.root.join("alias");

    fs::write(&a, b"hello").unwrap();
    fs::hard_link(&a, &alias).unwrap();
    fs::write(fixture.root.join("b"), b"hello").unwrap();

    let report = analyze(&fixture.root);

    let selected = report.groups[0]
        .copies
        .iter()
        .position(|copy| copy.paths.len() == 2)
        .unwrap();

    let approved = preview(&report, &[(0, selected)]);

    let result = execute_duplicate_cleanup(
        &fixture.journal,
        &report,
        &approved,
        &fixture.vault,
        true,
        &ScanCancellation::new(),
    )
    .unwrap();

    assert_eq!(result.status, CleanupExecutionStatus::Completed,);

    assert_eq!(result.completed_paths, 2);

    for item in &result.items {
        assert_eq!(fs::read(&item.destination).unwrap(), b"hello",);
    }

    assert_eq!(fs::read(fixture.root.join("b")).unwrap(), b"hello",);
}

#[test]
fn operation_lock_prevents_concurrent_cleanup() {
    let fixture = Fixture::new();
    let report = fixture.pair();
    let approved = preview(&report, &[(0, 0)]);

    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(fixture._base.path().join("journal/operation.lock"))
        .unwrap();

    fs2::FileExt::try_lock_exclusive(&lock).unwrap();

    assert!(
        execute_duplicate_cleanup(
            &fixture.journal,
            &report,
            &approved,
            &fixture.vault,
            true,
            &ScanCancellation::new(),
        )
        .is_err()
    );

    assert_eq!(fs::read_dir(&fixture.root).unwrap().count(), 2,);
}

#[test]
fn recovery_files_are_not_valid_cleanup_sources() {
    let fixture = Fixture::new();

    fs::write(fixture.root.join("a"), b"hello").unwrap();
    fs::write(fixture.vault.join("b"), b"hello").unwrap();

    let report = find_advanced_duplicates(
        &[fixture.root.clone(), fixture.vault.clone()],
        &ScanOptions::default(),
        ScanLimits::default(),
        HashAlgorithm::Blake3,
        &ScanCancellation::new(),
    )
    .unwrap();

    let vault = fs::canonicalize(&fixture.vault).unwrap();

    let selected = report.groups[0]
        .copies
        .iter()
        .position(|copy| copy.paths[0].starts_with(&vault))
        .unwrap();

    let approved = preview(&report, &[(0, selected)]);

    assert!(
        execute_duplicate_cleanup(
            &fixture.journal,
            &report,
            &approved,
            &fixture.vault,
            true,
            &ScanCancellation::new(),
        )
        .is_err()
    );

    assert_eq!(fs::read(fixture.vault.join("b")).unwrap(), b"hello",);
}

#[test]
fn generic_undo_cannot_bypass_cleanup_restore() {
    let fixture = Fixture::new();
    let report = fixture.pair();
    let approved = preview(&report, &[(0, 0)]);
    let result = execute_duplicate_cleanup(
        &fixture.journal,
        &report,
        &approved,
        &fixture.vault,
        true,
        &ScanCancellation::new(),
    )
    .unwrap();
    let item = &result.items[0];
    let id = item.operation_id.as_deref().unwrap();
    assert!(fileonaut::core::undo::plan_undo_move(&fixture.journal, id).is_err());
    assert!(!item.source.exists());
    assert!(item.destination.is_file());
    assert!(
        restore_cleanup_move(&fixture.journal, id, &fixture.vault)
            .unwrap()
            .succeeded()
    );
    assert_eq!(fs::read(&item.source).unwrap(), b"hello");
}

#[test]
fn protected_retained_copy_blocks_all_groups_before_any_move() {
    let fixture = Fixture::new();
    for name in ["a", "b"] {
        fs::write(fixture.root.join(name), b"first group").unwrap();
    }
    fs::write(fixture.root.join("c"), b"second group").unwrap();
    fs::write(fixture.vault.join("d"), b"second group").unwrap();
    let report = find_advanced_duplicates(
        &[fixture.root.clone(), fixture.vault.clone()],
        &ScanOptions::default(),
        ScanLimits::default(),
        HashAlgorithm::Blake3,
        &ScanCancellation::new(),
    )
    .unwrap();
    assert_eq!(report.groups.len(), 2);
    let root = fs::canonicalize(&fixture.root).unwrap();
    let selections: Vec<_> = report
        .groups
        .iter()
        .enumerate()
        .map(|(index, group)| {
            let copy = group
                .copies
                .iter()
                .position(|copy| copy.paths[0].starts_with(&root))
                .unwrap();
            (index, copy)
        })
        .collect();
    let approved = preview(&report, &selections);
    assert!(approved.ready_for_review());
    assert!(
        execute_duplicate_cleanup(
            &fixture.journal,
            &report,
            &approved,
            &fixture.vault,
            true,
            &ScanCancellation::new(),
        )
        .is_err()
    );
    assert_eq!(fs::read_dir(&fixture.root).unwrap().count(), 3);
    assert_eq!(fs::read_dir(&fixture.vault).unwrap().count(), 1);
    assert!(fixture.journal.entries().unwrap().is_empty());
}
