use fileonaut::core::compare_merge::*;
use fileonaut::core::storage::ScanCancellation;
use std::{fs, path::PathBuf};

fn context() -> CompareContext {
    CompareContext::new(CompareOptions::default(), ScanCancellation::new())
}
struct Fixture {
    _temp: tempfile::TempDir,
    a: PathBuf,
    b: PathBuf,
    checkpoints: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let a = root.join("a");
        let b = root.join("b");
        let checkpoints = root.join("checkpoints");
        for p in [&a, &b, &checkpoints] {
            fs::create_dir(p).unwrap();
        }
        Self {
            _temp: temp,
            a,
            b,
            checkpoints,
        }
    }
    fn plan(&self) -> ApprovedMergePlan {
        let p = preview_folder_sync(
            &self.a,
            &self.b,
            None,
            SyncOptions::default(),
            &mut context(),
        )
        .unwrap();
        prepare_sync_plan(&p, None, &mut context())
            .unwrap()
            .approve()
    }
    fn replacement(&self) -> ApprovedMergePlan {
        fs::write(self.a.join("x"), b"new").unwrap();
        fs::write(self.b.join("x"), b"original").unwrap();
        self.plan()
    }
}
#[test]
fn replacement_backup_verified_and_original_unchanged() {
    let f = Fixture::new();
    let plan = f.replacement();
    let checkpoint = prepare_merge_checkpoint(plan, &f.checkpoints, &mut context()).unwrap();
    assert_eq!(checkpoint.backup_count(), 1);
    assert_eq!(
        fs::read(checkpoint.backup_path(0).unwrap()).unwrap(),
        b"original"
    );
    assert_eq!(fs::read(f.b.join("x")).unwrap(), b"original");
    assert_eq!(fs::read(f.a.join("x")).unwrap(), b"new");
}
#[test]
fn create_only_has_no_backup_and_no_destination_write() {
    let f = Fixture::new();
    fs::write(f.a.join("new"), b"x").unwrap();
    let checkpoint = prepare_merge_checkpoint(f.plan(), &f.checkpoints, &mut context()).unwrap();
    assert_eq!(checkpoint.backup_count(), 0);
    assert!(checkpoint.backup_path(0).is_none());
    assert!(!f.b.join("new").exists());
}
#[test]
fn checkpoint_persists_and_manifest_is_not_execution_receipt() {
    let f = Fixture::new();
    let checkpoint =
        prepare_merge_checkpoint(f.replacement(), &f.checkpoints, &mut context()).unwrap();
    let path = checkpoint.directory().to_owned();
    drop(checkpoint);
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(path.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["schema"], 1);
    assert_eq!(manifest["state"], "prepared_not_executed");
    assert_eq!(manifest["entries"][0]["operation"], "copy_file");
}
#[test]
fn stale_destination_rejected_before_checkpoint() {
    let f = Fixture::new();
    let plan = f.replacement();
    fs::write(f.b.join("x"), b"changed").unwrap();
    assert!(prepare_merge_checkpoint(plan, &f.checkpoints, &mut context()).is_err());
    assert_eq!(fs::read_dir(&f.checkpoints).unwrap().count(), 0);
    assert_eq!(fs::read(f.b.join("x")).unwrap(), b"changed");
}
#[test]
fn checkpoint_inside_plan_root_rejected() {
    let f = Fixture::new();
    let plan = f.replacement();
    assert!(prepare_merge_checkpoint(plan, &f.b, &mut context()).is_err());
    assert_eq!(fs::read_dir(&f.b).unwrap().count(), 1);
}
#[test]
fn missing_source_rejected_without_changing_original() {
    let f = Fixture::new();
    let plan = f.replacement();
    fs::remove_file(f.a.join("x")).unwrap();
    assert!(prepare_merge_checkpoint(plan, &f.checkpoints, &mut context()).is_err());
    assert_eq!(fs::read(f.b.join("x")).unwrap(), b"original");
    assert_eq!(fs::read_dir(&f.checkpoints).unwrap().count(), 0);
}

#[test]
fn destination_name_collision_preserves_unreviewed_file() {
    let f = Fixture::new();
    fs::write(f.a.join("new"), b"planned").unwrap();
    let plan = f.plan();
    fs::write(f.b.join("new"), b"unreviewed").unwrap();
    assert!(prepare_merge_checkpoint(plan, &f.checkpoints, &mut context()).is_err());
    assert_eq!(fs::read(f.b.join("new")).unwrap(), b"unreviewed");
    assert_eq!(fs::read_dir(&f.checkpoints).unwrap().count(), 0);
}

#[test]
fn missing_destination_directory_rejects_plan_without_recreating_it() {
    let f = Fixture::new();
    fs::write(f.a.join("new"), b"planned").unwrap();
    let plan = f.plan();
    fs::remove_dir(&f.b).unwrap();
    assert!(prepare_merge_checkpoint(plan, &f.checkpoints, &mut context()).is_err());
    assert!(!f.b.exists());
    assert_eq!(fs::read_dir(&f.checkpoints).unwrap().count(), 0);
}
#[test]
fn deletion_preimage_preserved() {
    let f = Fixture::new();
    fs::write(f.a.join("x"), b"same").unwrap();
    fs::write(f.b.join("x"), b"same").unwrap();
    let baseline = capture_sync_baseline(&f.a, &f.b, &mut context()).unwrap();
    fs::remove_file(f.a.join("x")).unwrap();
    let preview = preview_folder_sync(
        &f.a,
        &f.b,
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
    let checkpoint = prepare_merge_checkpoint(plan, &f.checkpoints, &mut context()).unwrap();
    assert_eq!(
        fs::read(checkpoint.backup_path(0).unwrap()).unwrap(),
        b"same"
    );
    assert!(f.b.join("x").exists());
}
#[test]
fn checkpoints_do_not_overwrite_each_other() {
    let f = Fixture::new();
    let first = prepare_merge_checkpoint(f.replacement(), &f.checkpoints, &mut context()).unwrap();
    let second = prepare_merge_checkpoint(f.plan(), &f.checkpoints, &mut context()).unwrap();
    assert_ne!(first.directory(), second.directory());
    assert_eq!(
        fs::read(first.backup_path(0).unwrap()).unwrap(),
        b"original"
    );
}
#[test]
fn cancelled_checkpoint_does_not_publish() {
    let f = Fixture::new();
    let plan = f.replacement();
    let cancellation = ScanCancellation::new();
    cancellation.cancel();
    let mut ctx = CompareContext::new(CompareOptions::default(), cancellation);
    assert!(prepare_merge_checkpoint(plan, &f.checkpoints, &mut ctx).is_err());
    assert_eq!(fs::read_dir(&f.checkpoints).unwrap().count(), 0);
}

#[test]
fn volume_manifest_records_backup_and_does_not_authorize_execution() {
    let f = Fixture::new();
    let checkpoint =
        prepare_multi_volume_checkpoint(f.replacement(), &f.checkpoints, &[], &mut context())
            .unwrap();
    let directory = checkpoint.directory().to_path_buf();
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(directory.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["schema"], 2);
    assert_eq!(manifest["volumes"].as_array().unwrap().len(), 1);
    assert_eq!(manifest["entries"][0]["retention_volume"], 0);
    assert_eq!(
        fs::read(checkpoint.backup_path(0).unwrap()).unwrap(),
        b"original"
    );
    assert!(inspect_merge_checkpoint(&directory, &mut context()).is_err());
    assert!(execute_merge_checkpoint_preserving_originals(checkpoint, &mut context()).is_err());
    assert!(!directory.join("execution.jsonl").exists());
    assert_eq!(fs::read(f.b.join("x")).unwrap(), b"original");
}

#[test]
fn duplicate_volume_roots_rejected_before_preparation() {
    let f = Fixture::new();
    let extra = f.checkpoints.parent().unwrap().join("extra");
    fs::create_dir(&extra).unwrap();
    let plan = f.replacement();
    assert!(matches!(
        prepare_multi_volume_checkpoint(
            plan,
            &f.checkpoints,
            std::slice::from_ref(&extra),
            &mut context()
        ),
        Err(CompareError::InvalidInput("Duplicate checkpoint volume"))
    ));
    assert_eq!(fs::read_dir(&extra).unwrap().count(), 0);
    assert_eq!(fs::read_dir(&f.checkpoints).unwrap().count(), 0);
    assert_eq!(fs::read(f.b.join("x")).unwrap(), b"original");
}

#[test]
fn additional_checkpoint_root_inside_plan_rejected() {
    let f = Fixture::new();
    let plan = f.replacement();
    assert!(
        prepare_multi_volume_checkpoint(
            plan,
            &f.checkpoints,
            std::slice::from_ref(&f.b),
            &mut context()
        )
        .is_err()
    );
    assert_eq!(fs::read_dir(&f.checkpoints).unwrap().count(), 0);
    assert_eq!(fs::read(f.b.join("x")).unwrap(), b"original");
}

#[test]
fn volume_preparation_create_only_is_blocked_by_legacy_executor() {
    let f = Fixture::new();
    fs::write(f.a.join("new"), b"new").unwrap();
    let checkpoint =
        prepare_multi_volume_checkpoint(f.plan(), &f.checkpoints, &[], &mut context()).unwrap();
    let directory = checkpoint.directory().to_path_buf();
    assert!(matches!(
        execute_merge_checkpoint(checkpoint, &mut context()),
        Err(CompareError::InvalidInput(
            "Multi-volume execution is not supported yet"
        ))
    ));
    assert!(!directory.join("execution.jsonl").exists());
    assert!(!f.b.join("new").exists());
}

#[test]
#[ignore = "requires FW_TEST_OTHER_VOLUME on a different writable filesystem"]
fn multi_volume_preparation_places_backup_on_destination_volume() {
    let f = Fixture::new();
    let other = std::env::var_os("FW_TEST_OTHER_VOLUME").expect("Set FW_TEST_OTHER_VOLUME");
    let storage = tempfile::tempdir_in(other).unwrap();
    let central = storage.path().canonicalize().unwrap();
    let plan = f.replacement();
    assert!(matches!(
        prepare_multi_volume_checkpoint(plan, &central, &[], &mut context()),
        Err(CompareError::InvalidInput(
            "Rollback retention requires the same filesystem for every destination"
        ))
    ));
    assert_eq!(fs::read_dir(&central).unwrap().count(), 0);
    let checkpoint = prepare_multi_volume_checkpoint(
        f.plan(),
        &central,
        std::slice::from_ref(&f.checkpoints),
        &mut context(),
    )
    .unwrap();
    let directory = checkpoint.directory().to_path_buf();
    let backup = checkpoint.backup_path(0).unwrap();
    assert!(directory.starts_with(&central));
    assert!(backup.starts_with(&f.checkpoints));
    assert_eq!(fs::read(&backup).unwrap(), b"original");
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(directory.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["volumes"].as_array().unwrap().len(), 2);
    assert_eq!(manifest["entries"][0]["retention_volume"], 1);
    assert_eq!(fs::read(f.b.join("x")).unwrap(), b"original");
}
