use fileworks::core::journal::{Journal, OperationKind};
use fileworks::core::operations::{CopyPhase, execute_copy_with_progress, plan_copy};
use std::{fs, io, path::Path, sync::atomic::AtomicBool};

fn interrupt(phase: CopyPhase, change: impl FnOnce(&Path)) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = root.join("source");
    let output = root.join("out");
    fs::create_dir(&output).unwrap();
    let destination = output.join("target");
    fs::write(&source, b"good").unwrap();
    let plan = plan_copy(&source, &destination).unwrap();
    let mut action = Some(change);
    let result = execute_copy_with_progress(&plan, &AtomicBool::new(false), |event| {
        if event.phase == phase
            && let Some(f) = action.take()
        {
            f(root);
        }
    });
    assert!(action.is_none());
    assert!(result.is_err());
    assert!(!destination.exists());
    if root.join("parked").exists() {
        assert_eq!(fs::read(stage(root)).unwrap(), b"good");
    }
}

fn stage(root: &Path) -> std::path::PathBuf {
    fs::read_dir(root.join("out"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|ext| ext == "part"))
        .unwrap()
}

#[test]
fn detects_equal_length_stage_tampering() {
    interrupt(CopyPhase::Publishing, |root| {
        fs::write(stage(root), b"evil").unwrap()
    });
}

#[test]
fn detects_changed_source_at_publication() {
    interrupt(CopyPhase::Publishing, |root| {
        fs::write(root.join("source"), b"evil").unwrap()
    });
}

#[cfg(unix)]
#[test]
fn preserves_foreign_file_at_staging_name() {
    interrupt(CopyPhase::Publishing, |root| {
        let path = stage(root);
        fs::rename(&path, root.join("parked")).unwrap();
        fs::write(path, b"good").unwrap();
    });
}

#[test]
fn detects_swapped_output_before_staging() {
    interrupt(CopyPhase::Copying, |root| {
        fs::rename(root.join("out"), root.join("old")).unwrap();
        fs::create_dir(root.join("out")).unwrap();
    });
}

#[test]
fn rejects_replaced_journal_directory() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("journal");
    let journal = Journal::open(&root).unwrap();
    fs::rename(&root, dir.path().join("old")).unwrap();
    fs::create_dir(&root).unwrap();
    assert!(journal.entries().is_err());
    assert!(
        journal
            .begin(
                OperationKind::Copy,
                Path::new("src"),
                Some(Path::new("dst")),
                4
            )
            .is_err()
    );
    assert_eq!(fs::read_dir(root).unwrap().count(), 0);
}

#[test]
fn rejects_oversized_record_before_json_parsing() {
    let dir = tempfile::tempdir().unwrap();
    let journal = Journal::open(dir.path()).unwrap();
    fs::File::create(dir.path().join("op-limit.started.json"))
        .unwrap()
        .set_len(8 * 1024 * 1024 + 1)
        .unwrap();
    assert_eq!(
        journal.get("op-limit").unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
}

#[test]
fn rejects_traversal_in_journal_id() {
    let dir = tempfile::tempdir().unwrap();
    let journal = Journal::open(dir.path()).unwrap();
    assert_eq!(
        journal.get("op-../../other").unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
}

#[cfg(any(unix, windows))]
#[test]
fn rejects_redirected_ancestor_before_creating_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("real/sub")).unwrap();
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
    let src = root.join("source");
    fs::write(&src, b"good").unwrap();
    let sub = root.join("alias/sub");
    fs::write(root.join("real/sub/input"), b"good").unwrap();
    assert!(plan_copy(&src, sub.join("copy")).is_err());
    assert!(plan_copy(sub.join("input"), root.join("target")).is_err());
    assert!(Journal::open(sub.join("nested/history")).is_err());
    assert!(!root.join("real/sub/nested").exists());
}

#[cfg(windows)]
#[test]
fn rejects_stream_destination() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("source");
    fs::write(&src, b"good").unwrap();
    assert!(plan_copy(src, dir.path().join("output:stream")).is_err());
}
