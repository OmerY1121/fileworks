//! Only disposable, private temporary folders. No CLI or desktop execution.
use fileonaut::core::compare_merge::*;
use fileonaut::core::storage::ScanCancellation;
use std::fs;
use std::path::{Path, PathBuf};

fn context() -> CompareContext {
    CompareContext::new(CompareOptions::default(), ScanCancellation::new())
}

struct Fixture {
    _temp: tempfile::TempDir,
    left: PathBuf,
    right: PathBuf,
    storage: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        Self::at(tempfile::tempdir().unwrap())
    }

    fn at(temp: tempfile::TempDir) -> Self {
        let root = temp.path().canonicalize().unwrap();
        let left = root.join("left");
        let right = root.join("right");
        let storage = root.join("storage");
        for dir in [&left, &right, &storage] {
            fs::create_dir(dir).unwrap();
        }
        Self {
            _temp: temp,
            left,
            right,
            storage,
        }
    }

    fn plan(&self) -> ApprovedMergePlan {
        sync(&self.left, &self.right, None, SyncOptions::default())
    }

    fn prepare(&self) -> MergeCheckpoint {
        prepare_multi_volume_checkpoint(self.plan(), &self.storage, &[], &mut context()).unwrap()
    }

    fn replacement(&self) -> MergeCheckpoint {
        fs::write(self.left.join("x"), b"new").unwrap();
        fs::write(self.right.join("x"), b"original").unwrap();
        self.prepare()
    }

    fn reject(&self, checkpoint: MergeCheckpoint) {
        let journal = checkpoint.directory().join("execution.jsonl");
        assert!(
            checkpoint
                .execute_multi_volume_preserving_originals(&mut context())
                .is_err()
        );
        assert!(!journal.exists());
        assert_eq!(fs::read(self.right.join("x")).unwrap(), b"original");
    }
}

fn sync(
    left: &Path,
    right: &Path,
    base: Option<&SyncBaseline>,
    options: SyncOptions,
) -> ApprovedMergePlan {
    let preview = preview_folder_sync(left, right, base, options, &mut context()).unwrap();
    prepare_sync_plan(&preview, base, &mut context())
        .unwrap()
        .approve()
}

fn execute(checkpoint: MergeCheckpoint) -> MergeExecution {
    let result = checkpoint
        .execute_multi_volume_preserving_originals(&mut context())
        .unwrap();
    assert!(result.completed(), "{:?}", result.failure());
    result
}

#[test]
fn legacy_checkpoint_cannot_authorize_multi_volume_execution() {
    let f = Fixture::new();
    fs::write(f.left.join("x"), b"new").unwrap();
    fs::write(f.right.join("x"), b"original").unwrap();
    f.reject(prepare_merge_checkpoint(f.plan(), &f.storage, &mut context()).unwrap());
}

#[test]
fn replacement_undo_keeps_both_versions() {
    let f = Fixture::new();
    let cp = f.replacement();
    let dir = cp.directory().to_owned();
    let mut receipt = execute(cp);
    assert_eq!(
        fs::read(dir.join("original-00000000.bin")).unwrap(),
        b"original"
    );
    assert_eq!(fs::read(f.right.join("x")).unwrap(), b"new");
    receipt.rollback(&mut context()).unwrap();
    assert_eq!(receipt.created_count(), 0);
    assert_eq!(fs::read(f.right.join("x")).unwrap(), b"original");
    assert_eq!(
        fs::read(dir.join("original-00000000.replacement.bin")).unwrap(),
        b"new"
    );
}

#[test]
fn nested_undo_retains_the_created_file() {
    let f = Fixture::new();
    fs::create_dir(f.left.join("nested")).unwrap();
    fs::write(f.left.join("nested/x"), b"new").unwrap();
    let mut receipt = execute(f.prepare());
    assert_eq!(fs::read(f.right.join("nested/x")).unwrap(), b"new");
    receipt.rollback(&mut context()).unwrap();
    assert!(!f.right.join("nested").exists());
    assert_eq!(
        fs::read(
            receipt
                .checkpoint_directory()
                .join("rollback-created-00000002.bin")
        )
        .unwrap(),
        b"new"
    );
}

#[test]
fn baseline_deletion_moves_original_and_can_be_undone() {
    let f = Fixture::new();
    for root in [&f.left, &f.right] {
        fs::write(root.join("x"), b"original").unwrap();
    }
    let baseline = capture_sync_baseline(&f.left, &f.right, &mut context()).unwrap();
    fs::remove_file(f.left.join("x")).unwrap();
    let plan = sync(
        &f.left,
        &f.right,
        Some(&baseline),
        SyncOptions {
            mode: SyncMode::Bidirectional,
            propagate_file_deletions: true,
        },
    );
    let cp = prepare_multi_volume_checkpoint(plan, &f.storage, &[], &mut context()).unwrap();
    let mut receipt = execute(cp);
    assert!(!f.right.join("x").exists());
    receipt.rollback(&mut context()).unwrap();
    assert_eq!(fs::read(f.right.join("x")).unwrap(), b"original");
    assert!(!f.left.join("x").exists());
}

#[test]
fn manifest_edit_rejected_before_writes() {
    let f = Fixture::new();
    let cp = f.replacement();
    fs::write(cp.directory().join("manifest.json"), b"{}").unwrap();
    f.reject(cp);
}

#[test]
fn damaged_backup_rejected_before_writes() {
    let f = Fixture::new();
    let cp = f.replacement();
    fs::write(cp.backup_path(0).unwrap(), b"tampered").unwrap();
    f.reject(cp);
}

#[test]
fn retention_collision_never_overwrites_existing_file() {
    let f = Fixture::new();
    let cp = f.replacement();
    let path = cp.directory().join("original-00000000.bin");
    fs::write(&path, b"external").unwrap();
    f.reject(cp);
    assert_eq!(fs::read(path).unwrap(), b"external");
}

#[test]
fn modified_replacement_stops_undo_without_moving_either_version() {
    let f = Fixture::new();
    let mut receipt = execute(f.replacement());
    fs::write(f.right.join("x"), b"edited").unwrap();
    assert!(receipt.rollback(&mut context()).is_err());
    assert_eq!(receipt.created_count(), 2);
    assert_eq!(fs::read(f.right.join("x")).unwrap(), b"edited");
    assert_eq!(
        fs::read(receipt.checkpoint_directory().join("original-00000000.bin")).unwrap(),
        b"original"
    );
}

#[test]
fn cancelled_undo_preserves_receipt_for_retry() {
    let f = Fixture::new();
    let mut receipt = execute(f.replacement());
    let cancel = ScanCancellation::new();
    cancel.cancel();
    let mut cancelled = CompareContext::new(CompareOptions::default(), cancel);
    assert!(receipt.rollback(&mut cancelled).is_err());
    assert_eq!(fs::read(f.right.join("x")).unwrap(), b"new");
    receipt.rollback(&mut context()).unwrap();
    assert_eq!(fs::read(f.right.join("x")).unwrap(), b"original");
}

fn second_volume() -> Fixture {
    let other = std::env::var_os("FW_TEST_OTHER_VOLUME").expect("Set FW_TEST_OTHER_VOLUME");
    Fixture::at(tempfile::tempdir_in(other).unwrap())
}

#[test]
#[ignore = "requires a second writable filesystem"]
fn replacement_on_secondary_volume_retains_locally() {
    let f = Fixture::new();
    let other = second_volume();
    fs::write(f.left.join("x"), b"new").unwrap();
    fs::write(f.right.join("x"), b"original").unwrap();
    let cp = prepare_multi_volume_checkpoint(
        f.plan(),
        &other.storage,
        std::slice::from_ref(&f.storage),
        &mut context(),
    )
    .unwrap();
    let local = cp.backup_path(0).unwrap().parent().unwrap().to_owned();
    assert!(local.starts_with(&f.storage));
    let mut receipt = execute(cp);
    assert!(
        receipt
            .checkpoint_directory()
            .join("execution.jsonl")
            .is_file()
    );
    assert!(
        !receipt
            .checkpoint_directory()
            .join("original-00000000.bin")
            .exists()
    );
    assert_eq!(
        fs::read(local.join("original-00000000.bin")).unwrap(),
        b"original"
    );
    receipt.rollback(&mut context()).unwrap();
    assert_eq!(fs::read(f.right.join("x")).unwrap(), b"original");
    assert_eq!(
        fs::read(local.join("original-00000000.replacement.bin")).unwrap(),
        b"new"
    );
}

#[test]
#[ignore = "requires a second writable filesystem"]
fn changed_secondary_directory_stops_undo_and_allows_retry() {
    let f = Fixture::new();
    let other = second_volume();
    fs::write(f.left.join("x"), b"new").unwrap();
    fs::write(f.right.join("x"), b"original").unwrap();
    let cp = prepare_multi_volume_checkpoint(
        f.plan(),
        &other.storage,
        std::slice::from_ref(&f.storage),
        &mut context(),
    )
    .unwrap();
    let local = cp.backup_path(0).unwrap().parent().unwrap().to_owned();
    let mut receipt = execute(cp);
    let saved = f.storage.join("saved");
    fs::rename(&local, &saved).unwrap();
    fs::create_dir(&local).unwrap();
    assert!(receipt.rollback(&mut context()).is_err());
    assert_eq!(fs::read(f.right.join("x")).unwrap(), b"new");
    assert_eq!(fs::read_dir(&local).unwrap().count(), 0);
    fs::remove_dir(&local).unwrap();
    fs::rename(saved, local).unwrap();
    receipt.rollback(&mut context()).unwrap();
    assert_eq!(fs::read(f.right.join("x")).unwrap(), b"original");
}

#[test]
#[ignore = "requires a second writable filesystem"]
fn bidirectional_plan_keeps_new_files_on_their_own_volumes() {
    let f = Fixture::new();
    let other = second_volume();
    fs::write(f.left.join("a"), b"from left").unwrap();
    fs::write(other.right.join("b"), b"from right").unwrap();
    let plan = sync(
        &f.left,
        &other.right,
        None,
        SyncOptions {
            mode: SyncMode::Bidirectional,
            propagate_file_deletions: false,
        },
    );
    let cp = prepare_multi_volume_checkpoint(
        plan,
        &f.storage,
        std::slice::from_ref(&other.storage),
        &mut context(),
    )
    .unwrap();
    let mut receipt = execute(cp);
    assert_eq!(fs::read(other.right.join("a")).unwrap(), b"from left");
    assert_eq!(fs::read(f.left.join("b")).unwrap(), b"from right");
    receipt.rollback(&mut context()).unwrap();
    assert!(!f.left.join("b").exists());
    assert!(!other.right.join("a").exists());
    assert_eq!(fs::read(f.left.join("a")).unwrap(), b"from left");
    assert_eq!(fs::read(other.right.join("b")).unwrap(), b"from right");
    for (storage, expected) in [(&f.storage, "from right"), (&other.storage, "from left")] {
        let dir = fs::read_dir(storage)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let retained: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|item| item.unwrap().path())
            .filter(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("rollback-created-")
            })
            .collect();
        assert_eq!(retained.len(), 1);
        assert_eq!(fs::read_to_string(&retained[0]).unwrap(), expected);
    }
}
