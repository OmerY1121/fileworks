use fileworks::core::journal::{Journal, OperationKind};
use fileworks::core::recovery::{RecoveryStatus, inspect_unresolved};
use std::fs;

#[test]
fn absent_nested_destination_remains_missing() {
    let root = tempfile::tempdir().unwrap();
    let journal = Journal::open(root.path().join("history")).unwrap();
    let source = root.path().join("source");
    fs::write(&source, b"abc").unwrap();
    let dest = root.path().join("missing/target");
    let id = journal
        .begin(OperationKind::Move, &source, Some(&dest), 3)
        .unwrap();
    let report = inspect_unresolved(&journal, &id).unwrap();
    assert_eq!(report.status, RecoveryStatus::SourceOnly);
    assert!(!root.path().join("missing").exists());
}

#[cfg(any(unix, windows))]
#[test]
fn recovery_rejects_redirected_ancestors_even_for_missing_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let journal = Journal::open(root.join("history")).unwrap();
    fs::create_dir_all(root.join("real/sub")).unwrap();
    fs::write(root.join("real/sub/copied"), b"abc").unwrap();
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
    for name in ["copied", "missing"] {
        let dest = root.join("alias/sub").join(name);
        let id = journal
            .begin(OperationKind::Copy, &root.join("input"), Some(&dest), 3)
            .unwrap();
        assert!(inspect_unresolved(&journal, &id).is_err());
        assert!(journal.get(&id).unwrap().unresolved());
    }
    assert_eq!(fs::read(root.join("real/sub/copied")).unwrap(), b"abc");
}
