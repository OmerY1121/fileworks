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
    state: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().canonicalize().unwrap();
        let (a, b, state) = (root.join("a"), root.join("b"), root.join("state"));
        for p in [&a, &b, &state] {
            fs::create_dir(p).unwrap();
        }
        Self {
            _temp: t,
            a,
            b,
            state,
        }
    }
    fn baseline(&self) -> SyncBaseline {
        capture_sync_baseline(&self.a, &self.b, &mut context()).unwrap()
    }
    fn checkpoint(&self) -> MergeCheckpoint {
        fs::write(self.a.join("file"), b"new").unwrap();
        let p = preview_folder_sync(
            &self.a,
            &self.b,
            None,
            SyncOptions::default(),
            &mut context(),
        )
        .unwrap();
        prepare_merge_checkpoint(
            prepare_sync_plan(&p, None, &mut context())
                .unwrap()
                .approve(),
            &self.state,
            &mut context(),
        )
        .unwrap()
    }
}
#[test]
fn baseline_roundtrip_and_changed_content() {
    let f = Fixture::new();
    for p in [&f.a, &f.b] {
        fs::create_dir(p.join("d")).unwrap();
        fs::write(p.join("d/ö.txt"), b"old").unwrap();
    }
    let base = f.baseline();
    let path = f.state.join("base");
    save_sync_baseline(&base, &path, &context()).unwrap();
    fs::write(f.a.join("d/ö.txt"), b"new").unwrap();
    let loaded = load_sync_baseline(&path, &mut context()).unwrap();
    assert_eq!(loaded, base);
    let p = preview_folder_sync(
        &f.a,
        &f.b,
        Some(&loaded),
        SyncOptions {
            mode: SyncMode::Bidirectional,
            ..SyncOptions::default()
        },
        &mut context(),
    )
    .unwrap();
    assert_eq!(p.summary.replacements, 1);
}
#[test]
fn baseline_native_paths_roundtrip_with_canonical_roots() {
    let temp = tempfile::tempdir().unwrap();
    // Unlike Fixture::new, do not canonicalize the caller's input first.
    let left = temp.path().join("left");
    let right = temp.path().join("right");
    let state = temp.path().join("state");
    for path in [&left, &right, &state] {
        fs::create_dir(path).unwrap();
    }
    fs::write(left.join("x"), b"same").unwrap();
    fs::write(right.join("x"), b"same").unwrap();
    let canonical = [left.canonicalize().unwrap(), right.canonicalize().unwrap()];
    let base = capture_sync_baseline(&left, &right, &mut context()).unwrap();
    assert_eq!(base.root_paths(), &canonical);
    let path = state.join("base");
    save_sync_baseline(&base, &path, &context()).unwrap();
    let loaded = load_sync_baseline(&path, &mut context()).unwrap();
    assert_eq!(base, loaded);
    let options = SyncOptions {
        mode: SyncMode::Bidirectional,
        ..SyncOptions::default()
    };
    let native =
        preview_folder_sync(&left, &right, Some(&loaded), options, &mut context()).unwrap();
    let resolved = preview_folder_sync(
        &canonical[0],
        &canonical[1],
        Some(&loaded),
        options,
        &mut context(),
    )
    .unwrap();
    assert_eq!(native, resolved);
    assert!(prepare_sync_plan(&native, Some(&loaded), &mut context()).is_ok());
}

#[test]
fn baseline_rejects_overlapping_roots_with_different_path_forms() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().join("parent");
    fs::create_dir_all(parent.join("nested")).unwrap();
    let nested = parent.canonicalize().unwrap().join("nested");
    assert!(matches!(
        capture_sync_baseline(&parent, &nested, &mut context()),
        Err(CompareError::InvalidInput(_))
    ));
}

#[test]
fn baseline_no_overwrite() {
    let f = Fixture::new();
    let b = f.baseline();
    let p = f.state.join("base");
    fs::write(&p, b"keep").unwrap();
    assert!(save_sync_baseline(&b, &p, &context()).is_err());
    assert_eq!(fs::read(p).unwrap(), b"keep");
}
#[test]
fn corrupt_baseline_is_rejected() {
    let f = Fixture::new();
    let p = f.state.join("base");
    save_sync_baseline(&f.baseline(), &p, &context()).unwrap();
    let mut data = fs::read(&p).unwrap();
    *data.last_mut().unwrap() ^= 1;
    fs::write(&p, data).unwrap();
    assert!(load_sync_baseline(&p, &mut context()).is_err());
}
#[test]
fn replaced_root_is_rejected() {
    let f = Fixture::new();
    let p = f.state.join("base");
    save_sync_baseline(&f.baseline(), &p, &context()).unwrap();
    fs::rename(&f.a, f.state.join("old-root")).unwrap();
    fs::create_dir(&f.a).unwrap();
    assert!(load_sync_baseline(&p, &mut context()).is_err());
}
#[test]
fn baseline_inside_sync_root_is_rejected() {
    let f = Fixture::new();
    let p = f.a.join("base");
    assert!(save_sync_baseline(&f.baseline(), &p, &context()).is_err());
    assert!(!p.exists());
}
#[test]
fn baseline_read_budget() {
    let f = Fixture::new();
    let p = f.state.join("base");
    save_sync_baseline(&f.baseline(), &p, &context()).unwrap();
    let mut ctx = CompareContext::new(
        CompareOptions {
            limits: CompareLimits::new(100, 100, 1).unwrap(),
            ..CompareOptions::default()
        },
        ScanCancellation::new(),
    );
    assert!(matches!(
        load_sync_baseline(&p, &mut ctx),
        Err(CompareError::LimitExceeded(_))
    ));
}
#[test]
fn inspect_prepared_only() {
    let f = Fixture::new();
    let c = f.checkpoint();
    let r = inspect_merge_checkpoint(c.directory(), &mut context()).unwrap();
    assert_eq!(r.status, RecoveryStatus::PreparedOnly);
    assert!(!f.b.join("file").exists());
}
#[test]
fn inspect_completed_and_rolled_back() {
    let f = Fixture::new();
    let mut e = execute_merge_checkpoint(f.checkpoint(), &mut context()).unwrap();
    assert!(e.completed());
    assert_eq!(
        inspect_merge_checkpoint(e.checkpoint_directory(), &mut context())
            .unwrap()
            .status,
        RecoveryStatus::ExecutionRecordedComplete
    );
    e.rollback(&mut context()).unwrap();
    assert_eq!(
        inspect_merge_checkpoint(e.checkpoint_directory(), &mut context())
            .unwrap()
            .status,
        RecoveryStatus::RollbackRecordedComplete
    );
}
#[test]
fn inspect_interrupted_journal_is_read_only() {
    let f = Fixture::new();
    let c = f.checkpoint();
    let p = c.directory().join("execution.jsonl");
    let data = b"{\"event\":\"started\"}\n{\"event\":\"intent\",\"path\":\"untrusted\"}\n";
    fs::write(&p, data).unwrap();
    assert_eq!(
        inspect_merge_checkpoint(c.directory(), &mut context())
            .unwrap()
            .status,
        RecoveryStatus::NeedsManualReview
    );
    assert_eq!(fs::read(p).unwrap(), data);
    assert!(!f.b.join("file").exists());
}
#[test]
fn inspect_truncated_record_never_reports_completion() {
    let f = Fixture::new();
    let c = f.checkpoint();
    fs::write(
        c.directory().join("execution.jsonl"),
        b"{\"event\":\"started\"}\n{\"event\":\"completed\"}",
    )
    .unwrap();
    let r = inspect_merge_checkpoint(c.directory(), &mut context()).unwrap();
    assert!(r.malformed_or_unknown_record);
    assert_eq!(r.status, RecoveryStatus::NeedsManualReview);
}
#[test]
fn cancelled_inspection() {
    let f = Fixture::new();
    let c = f.checkpoint();
    let cancel = ScanCancellation::new();
    cancel.cancel();
    assert!(matches!(
        inspect_merge_checkpoint(
            c.directory(),
            &mut CompareContext::new(CompareOptions::default(), cancel)
        ),
        Err(CompareError::Cancelled)
    ));
}
