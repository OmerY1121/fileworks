use fileworks::core::compare_merge::*;
use fileworks::core::identity::FileFingerprint;
use fileworks::core::storage::ScanCancellation;
use std::{fs, path::PathBuf};
fn context() -> CompareContext {
    CompareContext::new(CompareOptions::default(), ScanCancellation::new())
}
struct Fixture {
    _temp: tempfile::TempDir,
    directory: PathBuf,
    destination: PathBuf,
    retained: PathBuf,
    original: FileFingerprint,
}
impl Fixture {
    fn new(move_original: bool) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let (a, b, state) = (root.join("a"), root.join("b"), root.join("state"));
        for p in [&a, &b, &state] {
            fs::create_dir(p).unwrap();
        }
        let destination = b.join("x");
        fs::write(a.join("x"), b"new").unwrap();
        fs::write(&destination, b"old").unwrap();
        let original = FileSnapshot::capture(&destination, &mut context())
            .unwrap()
            .fingerprint(&mut context())
            .unwrap();
        let preview =
            preview_folder_sync(&a, &b, None, SyncOptions::default(), &mut context()).unwrap();
        let plan = prepare_sync_plan(&preview, None, &mut context())
            .unwrap()
            .approve();
        let checkpoint = prepare_merge_checkpoint(plan, &state, &mut context()).unwrap();
        let directory = checkpoint.directory().to_path_buf();
        let retained = directory.join("original-00000000.bin");
        let intent = serde_json::json!({"event":"retain_original_intent","path":destination,"retained":retained,"expected":original});
        // Simulate loss of in-memory receipt at the retain-intent crash boundary.
        fs::write(
            directory.join("execution.jsonl"),
            format!("{{\"event\":\"started\"}}\n{intent}\n"),
        )
        .unwrap();
        if move_original {
            fs::rename(&destination, &retained).unwrap();
        }
        drop(checkpoint);
        Self {
            _temp: temp,
            directory,
            destination,
            retained,
            original,
        }
    }
    fn recover(&self) -> CompareResult<OriginalRecoveryOutcome> {
        restore_retained_original(&self.directory, 0, &self.destination, &mut context())
    }
    fn assert_retained(&self) {
        assert_eq!(fs::read(&self.retained).unwrap(), b"old");
    }
}
#[test]
fn restore_after_retain_move_and_retry() {
    let f = Fixture::new(true);
    assert_eq!(f.recover().unwrap(), OriginalRecoveryOutcome::Restored);
    assert_eq!(
        FileSnapshot::capture(&f.destination, &mut context())
            .unwrap()
            .fingerprint(&mut context())
            .unwrap(),
        f.original
    );
    assert!(!f.retained.exists());
    assert_eq!(
        f.recover().unwrap(),
        OriginalRecoveryOutcome::OriginalAlreadyPresent
    );
    assert_eq!(
        inspect_merge_checkpoint(&f.directory, &mut context())
            .unwrap()
            .status,
        RecoveryStatus::NeedsManualReview
    );
}
#[test]
fn crash_before_move_is_noop() {
    let f = Fixture::new(false);
    assert_eq!(
        f.recover().unwrap(),
        OriginalRecoveryOutcome::OriginalAlreadyPresent
    );
    assert!(!f.retained.exists());
    assert_eq!(fs::read(&f.destination).unwrap(), b"old");
}
#[test]
fn occupied_destination_keeps_both() {
    let f = Fixture::new(true);
    fs::write(&f.destination, b"external").unwrap();
    assert!(f.recover().is_err());
    f.assert_retained();
    assert_eq!(fs::read(&f.destination).unwrap(), b"external");
}
#[test]
fn rejects_changed_original() {
    let f = Fixture::new(true);
    fs::write(&f.retained, b"bad").unwrap();
    assert!(f.recover().is_err());
    assert!(!f.destination.exists());
    assert_eq!(fs::read(&f.retained).unwrap(), b"bad");
}
#[test]
fn rejects_corrupt_backup() {
    let f = Fixture::new(true);
    fs::write(f.directory.join("backup-00000000.bin"), b"bad").unwrap();
    assert!(f.recover().is_err());
    f.assert_retained();
    assert!(!f.destination.exists());
}
#[test]
fn rejects_unapproved_path_and_index() {
    let f = Fixture::new(true);
    let other = f.destination.with_file_name("other");
    assert!(restore_retained_original(&f.directory, 0, &other, &mut context()).is_err());
    assert!(restore_retained_original(&f.directory, 1, &f.destination, &mut context()).is_err());
    f.assert_retained();
    assert!(!other.exists());
    assert!(!f.destination.exists());
}
#[test]
fn rejects_missing_or_truncated_journal() {
    let f = Fixture::new(true);
    let path = f.directory.join("execution.jsonl");
    fs::remove_file(&path).unwrap();
    assert!(f.recover().is_err());
    fs::write(path, b"{\"event\":\"started\"}\n{").unwrap();
    assert!(f.recover().is_err());
    f.assert_retained();
    assert!(!f.destination.exists());
}
#[test]
fn rejects_mismatched_intent() {
    let f = Fixture::new(true);
    let path = f.directory.join("execution.jsonl");
    let bad = serde_json::json!({"event":"retain_original_intent","path":f.destination,"retained":f.directory.join("other"),"expected":f.original});
    fs::write(path, format!("{{\"event\":\"started\"}}\n{bad}\n")).unwrap();
    assert!(f.recover().is_err());
    f.assert_retained();
    assert!(!f.destination.exists());
}
#[test]
fn rejects_completed_execution() {
    use std::io::Write;
    let f = Fixture::new(true);
    let mut file = fs::OpenOptions::new()
        .append(true)
        .open(f.directory.join("execution.jsonl"))
        .unwrap();
    file.write_all(b"{\"event\":\"completed\"}\n").unwrap();
    drop(file);
    assert!(f.recover().is_err());
    f.assert_retained();
    assert!(!f.destination.exists());
}
#[test]
fn cancellation_and_metadata_mode_leave_original() {
    let f = Fixture::new(true);
    let cancel = ScanCancellation::new();
    cancel.cancel();
    assert!(matches!(
        restore_retained_original(
            &f.directory,
            0,
            &f.destination,
            &mut CompareContext::new(CompareOptions::default(), cancel)
        ),
        Err(CompareError::Cancelled)
    ));
    let mut metadata = CompareContext::new(
        CompareOptions {
            mode: CompareMode::Metadata,
            ..CompareOptions::default()
        },
        ScanCancellation::new(),
    );
    assert!(restore_retained_original(&f.directory, 0, &f.destination, &mut metadata).is_err());
    f.assert_retained();
    assert!(!f.destination.exists());
}
#[test]
fn rejects_case_alias_without_removing_it() {
    let f = Fixture::new(true);
    let alias = f.destination.with_file_name("X");
    fs::write(&alias, b"keep").unwrap();
    assert!(f.recover().is_err());
    f.assert_retained();
    assert_eq!(fs::read(alias).unwrap(), b"keep");
}
#[cfg(unix)]
#[test]
fn rejects_symlink_destination() {
    let f = Fixture::new(true);
    let other = f.destination.with_file_name("other");
    fs::write(&other, b"keep").unwrap();
    std::os::unix::fs::symlink(&other, &f.destination).unwrap();
    assert!(f.recover().is_err());
    f.assert_retained();
    assert_eq!(fs::read(other).unwrap(), b"keep");
    assert!(
        fs::symlink_metadata(&f.destination)
            .unwrap()
            .file_type()
            .is_symlink()
    );
}
#[test]
fn real_delete_journal_survives_lost_receipt() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let (a, b, state) = (root.join("a"), root.join("b"), root.join("state"));
    for p in [&a, &b, &state] {
        fs::create_dir(p).unwrap();
    }
    let destination = b.join("x");
    fs::write(a.join("x"), b"old").unwrap();
    fs::write(&destination, b"old").unwrap();
    let baseline = capture_sync_baseline(&a, &b, &mut context()).unwrap();
    fs::remove_file(a.join("x")).unwrap();
    let preview = preview_folder_sync(
        &a,
        &b,
        Some(&baseline),
        SyncOptions {
            mode: SyncMode::Bidirectional,
            propagate_file_deletions: true,
        },
        &mut context(),
    )
    .unwrap();
    let plan = prepare_sync_plan(&preview, Some(&baseline), &mut context())
        .unwrap()
        .approve();
    let checkpoint = prepare_merge_checkpoint(plan, &state, &mut context()).unwrap();
    let receipt =
        execute_merge_checkpoint_preserving_originals(checkpoint, &mut context()).unwrap();
    assert!(receipt.completed(), "{:?}", receipt.failure());
    let directory = receipt.checkpoint_directory().to_path_buf();
    drop(receipt);
    // Simulate a crash before the last completion record was persisted.
    let journal = directory.join("execution.jsonl");
    let bytes = fs::read(&journal).unwrap();
    let split = bytes.split_inclusive(|b| *b == b'\n').collect::<Vec<_>>();
    assert!(
        std::str::from_utf8(split.last().unwrap())
            .unwrap()
            .contains("completed")
    );
    let truncated = split[..split.len() - 1].concat();
    fs::write(journal, truncated).unwrap();
    assert_eq!(
        restore_retained_original(&directory, 0, &destination, &mut context()).unwrap(),
        OriginalRecoveryOutcome::Restored
    );
    assert_eq!(fs::read(destination).unwrap(), b"old");
    assert!(!directory.join("original-00000000.bin").exists());
}

#[test]
fn recovery_rejects_recreated_destination_parent() {
    let f = Fixture::new(true);
    let parent = f.destination.parent().unwrap();
    let moved = parent.with_file_name("b-original-directory");
    fs::rename(parent, &moved).unwrap();
    fs::create_dir(parent).unwrap();
    assert!(f.recover().is_err());
    f.assert_retained();
    assert!(!f.destination.exists());
    assert!(moved.is_dir());
}

#[test]
fn legacy_checkpoint_without_parent_identity_requires_manual_review() {
    let f = Fixture::new(true);
    let path = f.directory.join("manifest.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert!(manifest["entries"][0]["expected_parent"].is_object());
    manifest["entries"][0]
        .as_object_mut()
        .unwrap()
        .remove("expected_parent");
    fs::write(path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    assert!(f.recover().is_err());
    f.assert_retained();
    assert!(!f.destination.exists());
}
