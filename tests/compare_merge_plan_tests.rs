use fileonaut::core::compare_merge::*;
use fileonaut::core::storage::ScanCancellation;
use std::fs;
use std::path::PathBuf;

fn context() -> CompareContext {
    CompareContext::new(CompareOptions::default(), ScanCancellation::new())
}
struct Fixture {
    _temp: tempfile::TempDir,
    roots: [PathBuf; 3],
}
impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let roots = [root.join("a"), root.join("b"), root.join("c")];
        for path in &roots {
            fs::create_dir(path).unwrap();
        }
        Self { _temp: temp, roots }
    }
    fn write(&self, index: usize, name: &str, bytes: &[u8]) {
        fs::write(self.roots[index].join(name), bytes).unwrap();
    }
    fn sync(&self) -> SyncPreview {
        preview_folder_sync(
            &self.roots[0],
            &self.roots[1],
            None,
            SyncOptions::default(),
            &mut context(),
        )
        .unwrap()
    }
    fn multi(&self) -> MultiMergePreview {
        preview_multi_merge(
            &self.roots[..2],
            &MultiMergeOptions::default(),
            &mut context(),
        )
        .unwrap()
    }
    fn text(&self) -> [PathBuf; 3] {
        self.write(0, "base", b"a\nb\n");
        self.write(0, "local", b"A\nb\n");
        self.write(0, "incoming", b"a\nB\n");
        [
            self.roots[0].join("base"),
            self.roots[0].join("local"),
            self.roots[0].join("incoming"),
        ]
    }
}
#[test]
fn sync_plan_read_only_copy_and_replace() {
    let f = Fixture::new();
    f.write(0, "new", b"x");
    f.write(0, "replace", b"a");
    f.write(1, "replace", b"b");
    let p = prepare_sync_plan(&f.sync(), None, &mut context()).unwrap();
    assert_eq!(p.operations().len(), 2);
    assert!(matches!(
        &p.operations()[0],
        PlannedMergeOperation::CopyFile {
            expected_destination: None,
            ..
        }
    ));
    assert!(matches!(
        &p.operations()[1],
        PlannedMergeOperation::CopyFile {
            expected_destination: Some(_),
            ..
        }
    ));
    p.approve().revalidate(&mut context()).unwrap();
    assert!(!f.roots[1].join("new").exists());
    assert_eq!(fs::read(f.roots[1].join("replace")).unwrap(), b"b");
}
#[test]
fn forged_sync_action_rejected() {
    let f = Fixture::new();
    f.write(0, "a", b"x");
    let mut p = f.sync();
    p.entries[0].action = SyncAction::DeleteFile {
        target: SyncSide::Left,
    };
    assert!(prepare_sync_plan(&p, None, &mut context()).is_err());
}
#[test]
fn stale_sync_source_rejected() {
    let f = Fixture::new();
    f.write(0, "a", b"x");
    let plan = prepare_sync_plan(&f.sync(), None, &mut context())
        .unwrap()
        .approve();
    f.write(0, "a", b"y");
    assert!(plan.revalidate(&mut context()).is_err());
}
#[test]
fn unexpected_sync_destination_rejected() {
    let f = Fixture::new();
    f.write(0, "a", b"x");
    let plan = prepare_sync_plan(&f.sync(), None, &mut context())
        .unwrap()
        .approve();
    f.write(1, "a", b"z");
    assert!(plan.revalidate(&mut context()).is_err());
    assert_eq!(fs::read(f.roots[1].join("a")).unwrap(), b"z");
}
#[test]
fn unresolved_sync_rejected() {
    let f = Fixture::new();
    f.write(0, "a", b"x");
    f.write(1, "a", b"y");
    let p = preview_folder_sync(
        &f.roots[0],
        &f.roots[1],
        None,
        SyncOptions {
            mode: SyncMode::Bidirectional,
            ..SyncOptions::default()
        },
        &mut context(),
    )
    .unwrap();
    assert!(prepare_sync_plan(&p, None, &mut context()).is_err());
}
#[test]
fn deletion_plan_requires_matching_baseline() {
    let f = Fixture::new();
    f.write(0, "a", b"x");
    f.write(1, "a", b"x");
    let baseline = capture_sync_baseline(&f.roots[0], &f.roots[1], &mut context()).unwrap();
    fs::remove_file(f.roots[0].join("a")).unwrap();
    let p = preview_folder_sync(
        &f.roots[0],
        &f.roots[1],
        Some(&baseline),
        SyncOptions {
            mode: SyncMode::Bidirectional,
            propagate_file_deletions: true,
        },
        &mut context(),
    )
    .unwrap();
    assert!(prepare_sync_plan(&p, None, &mut context()).is_err());
    let plan = prepare_sync_plan(&p, Some(&baseline), &mut context())
        .unwrap()
        .approve();
    assert!(matches!(
        &plan.operations()[0],
        PlannedMergeOperation::DeleteFile { .. }
    ));
    plan.revalidate(&mut context()).unwrap();
    assert!(f.roots[1].join("a").exists());
}
#[test]
fn multi_plan_empty_destination_and_no_writes() {
    let f = Fixture::new();
    f.write(0, "a", b"x");
    f.write(1, "b", b"y");
    let p = prepare_multi_plan(
        &f.multi(),
        &MultiMergeOptions::default(),
        &f.roots[2],
        &mut context(),
    )
    .unwrap()
    .approve();
    assert_eq!(p.operations().len(), 2);
    p.revalidate(&mut context()).unwrap();
    assert_eq!(fs::read_dir(&f.roots[2]).unwrap().count(), 0);
}
#[test]
fn multi_nonempty_destination_rejected() {
    let f = Fixture::new();
    f.write(2, "keep", b"x");
    assert!(
        prepare_multi_plan(
            &f.multi(),
            &MultiMergeOptions::default(),
            &f.roots[2],
            &mut context()
        )
        .is_err()
    );
}
#[test]
fn multi_overlapping_destination_rejected() {
    let f = Fixture::new();
    let nested = f.roots[0].join("nested");
    fs::create_dir(&nested).unwrap();
    assert!(
        prepare_multi_plan(
            &f.multi(),
            &MultiMergeOptions::default(),
            &nested,
            &mut context()
        )
        .is_err()
    );
}
#[test]
fn forged_multi_fingerprint_rejected() {
    let f = Fixture::new();
    f.write(0, "a", b"x");
    let mut p = f.multi();
    if let MultiProposal::CopyFile { fingerprint, .. } = &mut p.entries[0].proposal {
        fingerprint.hash = "forged".into();
    } else {
        panic!("expected copy");
    }
    assert!(
        prepare_multi_plan(
            &p,
            &MultiMergeOptions::default(),
            &f.roots[2],
            &mut context()
        )
        .is_err()
    );
}
#[test]
fn multi_conflict_rejected() {
    let f = Fixture::new();
    f.write(0, "a", b"x");
    f.write(1, "a", b"y");
    assert!(
        prepare_multi_plan(
            &f.multi(),
            &MultiMergeOptions::default(),
            &f.roots[2],
            &mut context()
        )
        .is_err()
    );
}
#[test]
fn multi_changed_destination_rejected() {
    let f = Fixture::new();
    f.write(0, "a", b"x");
    let plan = prepare_multi_plan(
        &f.multi(),
        &MultiMergeOptions::default(),
        &f.roots[2],
        &mut context(),
    )
    .unwrap()
    .approve();
    f.write(2, "a", b"other");
    assert!(plan.revalidate(&mut context()).is_err());
}
#[test]
fn text_plan_resolved_utf8_without_writes() {
    let f = Fixture::new();
    let inputs = f.text();
    let p = merge_text_files(&inputs[0], &inputs[1], &inputs[2], &mut context()).unwrap();
    let target = f.roots[2].join("out");
    let plan = prepare_text_plan(&inputs, &p, &[], &target, &mut context())
        .unwrap()
        .approve();
    assert!(
        matches!(&plan.operations()[0],PlannedMergeOperation::WriteNewUtf8{contents,..} if contents=="A\nB\n")
    );
    plan.revalidate(&mut context()).unwrap();
    assert!(!target.exists());
}
#[test]
fn text_existing_destination_rejected() {
    let f = Fixture::new();
    let inputs = f.text();
    let p = merge_text_files(&inputs[0], &inputs[1], &inputs[2], &mut context()).unwrap();
    assert!(prepare_text_plan(&inputs, &p, &[], &inputs[1], &mut context()).is_err());
}
#[test]
fn text_source_changed_after_approval_rejected() {
    let f = Fixture::new();
    let inputs = f.text();
    let p = merge_text_files(&inputs[0], &inputs[1], &inputs[2], &mut context()).unwrap();
    let target = f.roots[2].join("out");
    let plan = prepare_text_plan(&inputs, &p, &[], &target, &mut context())
        .unwrap()
        .approve();
    f.write(0, "local", b"different\n");
    assert!(plan.revalidate(&mut context()).is_err());
}
#[test]
fn cancellation_rejected() {
    let f = Fixture::new();
    let p = f.sync();
    let cancellation = ScanCancellation::new();
    cancellation.cancel();
    let mut ctx = CompareContext::new(CompareOptions::default(), cancellation);
    assert!(matches!(
        prepare_sync_plan(&p, None, &mut ctx),
        Err(CompareError::Cancelled)
    ));
}
#[test]
fn metadata_only_rejected() {
    let f = Fixture::new();
    let mut ctx = CompareContext::new(
        CompareOptions {
            mode: CompareMode::Metadata,
            ..CompareOptions::default()
        },
        ScanCancellation::new(),
    );
    assert!(prepare_sync_plan(&f.sync(), None, &mut ctx).is_err());
}
#[test]
fn preflight_read_budget_enforced() {
    let f = Fixture::new();
    f.write(0, "a", b"long");
    let p = f.sync();
    let mut ctx = CompareContext::new(
        CompareOptions {
            limits: CompareLimits::new(100, 100, 1).unwrap(),
            ..CompareOptions::default()
        },
        ScanCancellation::new(),
    );
    assert!(matches!(
        prepare_sync_plan(&p, None, &mut ctx),
        Err(CompareError::LimitExceeded(_))
    ));
}
#[test]
fn text_conflict_needs_resolution() {
    let f = Fixture::new();
    let inputs = f.text();
    f.write(0, "incoming", b"X\nb\n");
    let p = merge_text_files(&inputs[0], &inputs[1], &inputs[2], &mut context()).unwrap();
    assert_eq!(p.conflict_count(), 1);
    let target = f.roots[2].join("out");
    assert!(prepare_text_plan(&inputs, &p, &[], &target, &mut context()).is_err());
    let resolution = MergeResolution {
        conflict_id: 1,
        choice: MergeChoice::Local,
    };
    let plan = prepare_text_plan(&inputs, &p, &[resolution], &target, &mut context()).unwrap();
    assert!(
        matches!(&plan.operations()[0],PlannedMergeOperation::WriteNewUtf8{contents,..} if contents=="A\nb\n")
    );
}
#[test]
fn sync_root_replacement_rejected() {
    let f = Fixture::new();
    let p = prepare_sync_plan(&f.sync(), None, &mut context())
        .unwrap()
        .approve();
    fs::rename(&f.roots[1], f.roots[2].join("previous")).unwrap();
    fs::create_dir(&f.roots[1]).unwrap();
    assert!(p.revalidate(&mut context()).is_err());
}
#[cfg(unix)]
#[test]
fn symlink_destination_parent_rejected() {
    let f = Fixture::new();
    let inputs = f.text();
    let p = merge_text_files(&inputs[0], &inputs[1], &inputs[2], &mut context()).unwrap();
    let link = f.roots[1].join("link");
    std::os::unix::fs::symlink(&f.roots[2], &link).unwrap();
    assert!(prepare_text_plan(&inputs, &p, &[], link.join("out"), &mut context()).is_err());
}
