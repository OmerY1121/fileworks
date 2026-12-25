use fileworks::core::hashing::HashAlgorithm;
use fileworks::core::journal::Journal;
use fileworks::core::storage::{
    AdvancedDuplicateReport, CleanupPreview, ScanCancellation, ScanLimits,
    execute_duplicate_cleanup, find_advanced_duplicates, restore_cleanup_move,
    simulate_duplicate_cleanup,
};
use std::{fs, path::Path};

fn scan(dir: &Path) -> AdvancedDuplicateReport {
    find_advanced_duplicates(
        &[dir.to_path_buf()],
        &Default::default(),
        ScanLimits::default(),
        HashAlgorithm::Blake3,
        &ScanCancellation::new(),
    )
    .unwrap()
}

fn review(report: &AdvancedDuplicateReport) -> CleanupPreview {
    let preview = simulate_duplicate_cleanup(report, &[(0, 0)], &ScanCancellation::new()).unwrap();
    assert!(preview.ready_for_review());
    preview
}

fn pair(root: &Path) -> AdvancedDuplicateReport {
    fs::create_dir(root.join("files")).unwrap();
    fs::create_dir(root.join("vault")).unwrap();
    for name in ["files/a", "files/b"] {
        fs::write(root.join(name), b"hello").unwrap();
    }
    scan(&root.join("files"))
}

#[test]
fn equal_length_rescan_requires_fresh_approval() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let journal = Journal::open(root.join("journal")).unwrap();
    let approved = review(&pair(root));
    for name in ["files/a", "files/b"] {
        fs::write(root.join(name), b"world").unwrap();
    }
    let fresh = scan(&root.join("files"));
    let current = review(&fresh);
    assert_ne!(
        approved.groups[0].expected_content,
        current.groups[0].expected_content
    );
    assert!(
        execute_duplicate_cleanup(
            &journal,
            &fresh,
            &approved,
            root.join("vault"),
            true,
            &ScanCancellation::new()
        )
        .is_err()
    );
    assert!(journal.entries().unwrap().is_empty());
    assert_eq!(fs::read_dir(root.join("vault")).unwrap().count(), 0);
    for name in ["files/a", "files/b"] {
        assert_eq!(fs::read(root.join(name)).unwrap(), b"world");
    }
}

#[test]
fn unchanged_rescan_preserves_approval() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    assert_eq!(review(&pair(root)), review(&scan(&root.join("files"))));
}

fn swap_journal(root: &Path) -> Journal {
    let path = root.join("journal");
    let journal = Journal::open(&path).unwrap();
    fs::rename(&path, root.join("parked")).unwrap();
    fs::create_dir(path).unwrap();
    journal
}

#[test]
fn cleanup_never_locks_a_replacement_journal() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let report = pair(root);
    let journal = swap_journal(root);
    assert!(
        execute_duplicate_cleanup(
            &journal,
            &report,
            &review(&report),
            root.join("vault"),
            true,
            &ScanCancellation::new()
        )
        .is_err()
    );
    assert_eq!(fs::read_dir(root.join("journal")).unwrap().count(), 0);
    assert_eq!(fs::read_dir(root.join("vault")).unwrap().count(), 0);
    assert_eq!(fs::read_dir(root.join("files")).unwrap().count(), 2);
}

#[test]
fn restore_never_locks_a_replacement_journal() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("vault")).unwrap();
    let journal = swap_journal(root);
    assert!(restore_cleanup_move(&journal, "op-missing", root.join("vault")).is_err());
    assert_eq!(fs::read_dir(root.join("journal")).unwrap().count(), 0);
}

#[cfg(any(unix, windows))]
#[test]
fn overwrite_rejects_redirected_source_before_execution() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("real/sub")).unwrap();
    fs::write(root.join("real/sub/source"), b"new").unwrap();
    fs::write(root.join("destination"), b"old").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("real"), root.join("alias")).unwrap();
    #[cfg(windows)]
    assert!(
        std::process::Command::new("cmd.exe")
            .current_dir(root)
            .args(["/D", "/C", "mklink", "/J", "alias", "real"])
            .status()
            .unwrap()
            .success()
    );
    assert!(
        fileworks::core::overwrite::plan_overwrite(
            root.join("alias/sub/source"),
            root.join("destination"),
            root.join("backup")
        )
        .is_err()
    );
    assert_eq!(fs::read(root.join("destination")).unwrap(), b"old");
    assert!(!root.join("backup").exists());
}
