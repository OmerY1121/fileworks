use fileworks::core::compare_merge::{
    CompareContext, CompareError, CompareLimits, CompareMode, CompareOptions, SyncAction,
    SyncBaseline, SyncChange, SyncConflict, SyncMode, SyncOptions, SyncPreview, SyncSide,
    capture_sync_baseline, preview_folder_sync,
};
use fileworks::core::storage::ScanCancellation;
use std::fs;
use std::path::{Path, PathBuf};

struct Fixture {
    _temp: tempfile::TempDir,
    left: PathBuf,
    right: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let left = root.join("left");
        let right = root.join("right");
        fs::create_dir(&left).unwrap();
        fs::create_dir(&right).unwrap();
        Self {
            _temp: temp,
            left,
            right,
        }
    }
    fn write(&self, side: SyncSide, name: &str, data: &[u8]) {
        let path = if side == SyncSide::Left {
            &self.left
        } else {
            &self.right
        }
        .join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
    fn both(&self, name: &str, data: &[u8]) {
        self.write(SyncSide::Left, name, data);
        self.write(SyncSide::Right, name, data);
    }
    fn base(&self) -> SyncBaseline {
        capture_sync_baseline(&self.left, &self.right, &mut context()).unwrap()
    }
    fn preview(&self, base: Option<&SyncBaseline>, options: SyncOptions) -> SyncPreview {
        preview_folder_sync(&self.left, &self.right, base, options, &mut context()).unwrap()
    }
}
fn context() -> CompareContext {
    CompareContext::new(CompareOptions::default(), ScanCancellation::new())
}
fn bidir() -> SyncOptions {
    SyncOptions {
        mode: SyncMode::Bidirectional,
        ..SyncOptions::default()
    }
}
fn deletes() -> SyncOptions {
    SyncOptions {
        propagate_file_deletions: true,
        ..bidir()
    }
}
fn action(plan: &SyncPreview, path: &str) -> SyncAction {
    plan.entries
        .iter()
        .find(|e| e.relative_path == Path::new(path))
        .unwrap()
        .action
}

#[test]
fn empty_roots() {
    let f = Fixture::new();
    let b = f.base();
    assert!(b.is_empty());
    let p = f.preview(Some(&b), bidir());
    assert!(p.entries.is_empty());
    assert!(p.conflicts_resolved());
}
#[test]
fn one_way_add_replace_retain() {
    let f = Fixture::new();
    f.write(SyncSide::Left, "add", b"a");
    f.both("replace", b"old");
    f.write(SyncSide::Left, "replace", b"new");
    f.write(SyncSide::Right, "keep", b"k");
    let p = f.preview(None, SyncOptions::default());
    assert_eq!(
        action(&p, "add"),
        SyncAction::CopyFile {
            source: SyncSide::Left,
            replace: false
        }
    );
    assert_eq!(
        action(&p, "replace"),
        SyncAction::CopyFile {
            source: SyncSide::Left,
            replace: true
        }
    );
    assert_eq!(action(&p, "keep"), SyncAction::RetainRight);
    assert_eq!(
        (
            p.summary.copies,
            p.summary.replacements,
            p.summary.retained,
            p.summary.copy_bytes
        ),
        (2, 1, 1, 4)
    );
    assert_eq!(fs::read(f.right.join("replace")).unwrap(), b"old");
    assert!(!f.right.join("add").exists());
}
#[test]
fn one_way_empty_directory_and_nested_unicode() {
    let f = Fixture::new();
    fs::create_dir(f.left.join("empty")).unwrap();
    f.write(SyncSide::Left, "çığ/ö.txt", b"x");
    let p = f.preview(None, SyncOptions::default());
    assert_eq!(
        action(&p, "empty"),
        SyncAction::CreateDirectory {
            target: SyncSide::Right
        }
    );
    assert_eq!(
        action(&p, "çığ/ö.txt"),
        SyncAction::CopyFile {
            source: SyncSide::Left,
            replace: false
        }
    );
    assert_eq!(p.summary.directories, 2);
}
#[test]
fn initial_bidir_copies_both_directions() {
    let f = Fixture::new();
    f.write(SyncSide::Left, "a", b"a");
    f.write(SyncSide::Right, "b", b"b");
    let p = f.preview(None, bidir());
    assert_eq!(
        action(&p, "a"),
        SyncAction::CopyFile {
            source: SyncSide::Left,
            replace: false
        }
    );
    assert_eq!(
        action(&p, "b"),
        SyncAction::CopyFile {
            source: SyncSide::Right,
            replace: false
        }
    );
}
#[test]
fn no_baseline_differing_content_is_conflict() {
    let f = Fixture::new();
    f.both("a", b"old");
    f.write(SyncSide::Right, "a", b"new");
    assert_eq!(
        action(&f.preview(None, bidir()), "a"),
        SyncAction::Conflict(SyncConflict::DifferentWithoutBaseline)
    );
}
#[test]
fn baseline_requires_identical_content_and_paths() {
    let f = Fixture::new();
    f.write(SyncSide::Left, "a", b"a");
    assert!(capture_sync_baseline(&f.left, &f.right, &mut context()).is_err());
    f.write(SyncSide::Right, "a", b"b");
    assert!(capture_sync_baseline(&f.left, &f.right, &mut context()).is_err());
}
#[test]
fn baseline_root_binding() {
    let f = Fixture::new();
    let b = f.base();
    assert!(preview_folder_sync(&f.right, &f.left, Some(&b), bidir(), &mut context()).is_err());
    let g = Fixture::new();
    assert!(preview_folder_sync(&g.left, &g.right, Some(&b), bidir(), &mut context()).is_err());
}
#[test]
fn independent_edits_and_change_labels() {
    let f = Fixture::new();
    f.both("a", b"0");
    f.both("b", b"0");
    let b = f.base();
    f.write(SyncSide::Left, "a", b"1");
    f.write(SyncSide::Right, "b", b"2");
    f.write(SyncSide::Left, "c", b"3");
    let p = f.preview(Some(&b), bidir());
    assert!(p.conflicts_resolved());
    assert_eq!(
        action(&p, "a"),
        SyncAction::CopyFile {
            source: SyncSide::Left,
            replace: true
        }
    );
    assert_eq!(
        action(&p, "b"),
        SyncAction::CopyFile {
            source: SyncSide::Right,
            replace: true
        }
    );
    assert_eq!(
        (p.entries[0].left_change, p.entries[0].right_change),
        (SyncChange::Modified, SyncChange::Unchanged)
    );
    assert_eq!(
        (p.entries[2].left_change, p.entries[2].right_change),
        (SyncChange::Added, SyncChange::Absent)
    );
}
#[test]
fn both_edits_same_content_no_copy() {
    let f = Fixture::new();
    f.both("a", b"old");
    let b = f.base();
    f.both("a", b"new");
    assert_eq!(
        action(&f.preview(Some(&b), bidir()), "a"),
        SyncAction::NoChange
    );
}
#[test]
fn both_edits_conflict() {
    let f = Fixture::new();
    f.both("a", b"0");
    let b = f.base();
    f.write(SyncSide::Left, "a", b"1");
    f.write(SyncSide::Right, "a", b"2");
    assert_eq!(
        action(&f.preview(Some(&b), bidir()), "a"),
        SyncAction::Conflict(SyncConflict::BothChanged)
    );
}
#[test]
fn deletion_disabled_by_default() {
    let f = Fixture::new();
    f.both("a", b"0");
    let b = f.base();
    fs::remove_file(f.left.join("a")).unwrap();
    let p = f.preview(Some(&b), bidir());
    assert_eq!(
        action(&p, "a"),
        SyncAction::Conflict(SyncConflict::DeletionDisabled)
    );
    assert_eq!(p.entries[0].left_change, SyncChange::Deleted);
    assert_eq!(p.summary.deletions, 0);
}
#[test]
fn opt_in_deletion_both_directions_never_writes() {
    let f = Fixture::new();
    f.both("a", b"0");
    f.both("b", b"0");
    let b = f.base();
    fs::remove_file(f.left.join("a")).unwrap();
    fs::remove_file(f.right.join("b")).unwrap();
    let p = f.preview(Some(&b), deletes());
    assert_eq!(
        action(&p, "a"),
        SyncAction::DeleteFile {
            target: SyncSide::Right
        }
    );
    assert_eq!(
        action(&p, "b"),
        SyncAction::DeleteFile {
            target: SyncSide::Left
        }
    );
    assert_eq!(p.summary.deletions, 2);
    assert!(f.right.join("a").exists());
    assert!(f.left.join("b").exists());
}
#[test]
fn delete_vs_modify_conflict_even_with_opt_in() {
    let f = Fixture::new();
    f.both("a", b"0");
    let b = f.base();
    fs::remove_file(f.left.join("a")).unwrap();
    f.write(SyncSide::Right, "a", b"1");
    assert_eq!(
        action(&f.preview(Some(&b), deletes()), "a"),
        SyncAction::Conflict(SyncConflict::DeleteVsChange)
    );
}
#[test]
fn both_deleted_no_action() {
    let f = Fixture::new();
    f.both("a", b"0");
    let b = f.base();
    fs::remove_file(f.left.join("a")).unwrap();
    fs::remove_file(f.right.join("a")).unwrap();
    let p = f.preview(Some(&b), deletes());
    assert_eq!(action(&p, "a"), SyncAction::NoChange);
    assert_eq!(
        (p.entries[0].left_change, p.entries[0].right_change),
        (SyncChange::Deleted, SyncChange::Deleted)
    );
}
#[test]
fn directory_deletion_blocks_descendants() {
    let f = Fixture::new();
    f.both("dir/a", b"0");
    let b = f.base();
    fs::remove_dir_all(f.left.join("dir")).unwrap();
    let p = f.preview(Some(&b), deletes());
    assert_eq!(
        action(&p, "dir"),
        SyncAction::Conflict(SyncConflict::DirectoryDeletion)
    );
    assert_eq!(
        action(&p, "dir/a"),
        SyncAction::Conflict(SyncConflict::BlockedByAncestor)
    );
    assert_eq!(p.summary.deletions, 0);
}
#[test]
fn file_directory_collision_blocks_children() {
    let f = Fixture::new();
    f.write(SyncSide::Left, "dir/a", b"x");
    f.write(SyncSide::Right, "dir", b"x");
    let p = f.preview(None, SyncOptions::default());
    assert_eq!(
        action(&p, "dir"),
        SyncAction::Conflict(SyncConflict::TypeMismatch)
    );
    assert_eq!(
        action(&p, "dir/a"),
        SyncAction::Conflict(SyncConflict::BlockedByAncestor)
    );
    assert_eq!(p.summary.copies, 0);
}
#[test]
fn case_aliases_rejected() {
    let f = Fixture::new();
    f.write(SyncSide::Left, "Name", b"a");
    f.write(SyncSide::Right, "name", b"a");
    assert!(preview_folder_sync(&f.left, &f.right, None, bidir(), &mut context()).is_err());
}
#[test]
fn hard_links_rejected() {
    let f = Fixture::new();
    f.write(SyncSide::Left, "a", b"x");
    fs::hard_link(f.left.join("a"), f.right.join("a")).unwrap();
    assert!(preview_folder_sync(&f.left, &f.right, None, bidir(), &mut context()).is_err());
}
#[test]
fn overlapping_roots_rejected() {
    let f = Fixture::new();
    fs::create_dir(f.left.join("child")).unwrap();
    assert!(
        preview_folder_sync(&f.left, f.left.join("child"), None, bidir(), &mut context()).is_err()
    );
}
#[test]
fn deletion_requires_explicit_mode_and_baseline() {
    let f = Fixture::new();
    assert!(preview_folder_sync(&f.left, &f.right, None, deletes(), &mut context()).is_err());
    let b = f.base();
    assert!(
        preview_folder_sync(
            &f.left,
            &f.right,
            Some(&b),
            SyncOptions::default(),
            &mut context()
        )
        .is_err()
    );
}
#[test]
fn metadata_mode_rejected() {
    let f = Fixture::new();
    let mut ctx = CompareContext::new(
        CompareOptions {
            mode: CompareMode::Metadata,
            ..CompareOptions::default()
        },
        ScanCancellation::new(),
    );
    assert!(preview_folder_sync(&f.left, &f.right, None, bidir(), &mut ctx).is_err());
}
#[test]
fn shared_read_budget_and_single_hash_per_file() {
    let f = Fixture::new();
    f.both("a", b"123");
    let mut ctx = context();
    preview_folder_sync(&f.left, &f.right, None, bidir(), &mut ctx).unwrap();
    assert_eq!(ctx.progress().bytes_read, 6);
    let mut limited = CompareContext::new(
        CompareOptions {
            limits: CompareLimits::new(10, 10, 5).unwrap(),
            ..CompareOptions::default()
        },
        ScanCancellation::new(),
    );
    assert!(matches!(
        preview_folder_sync(&f.left, &f.right, None, bidir(), &mut limited),
        Err(CompareError::LimitExceeded(_))
    ));
}
#[test]
fn entry_and_difference_limits() {
    let f = Fixture::new();
    f.write(SyncSide::Left, "a", b"x");
    f.write(SyncSide::Left, "b", b"y");
    for limits in [
        CompareLimits::new(2, 10, 100).unwrap(),
        CompareLimits::new(10, 1, 100).unwrap(),
    ] {
        let mut ctx = CompareContext::new(
            CompareOptions {
                limits,
                ..CompareOptions::default()
            },
            ScanCancellation::new(),
        );
        assert!(matches!(
            preview_folder_sync(&f.left, &f.right, None, bidir(), &mut ctx),
            Err(CompareError::LimitExceeded(_))
        ));
    }
}
#[test]
fn cancelled_scan_aborts() {
    let f = Fixture::new();
    let cancel = ScanCancellation::new();
    cancel.cancel();
    let mut ctx = CompareContext::new(CompareOptions::default(), cancel);
    assert!(matches!(
        preview_folder_sync(&f.left, &f.right, None, bidir(), &mut ctx),
        Err(CompareError::Cancelled)
    ));
}
#[cfg(unix)]
#[test]
fn reserved_windows_name_rejected_on_unix() {
    let f = Fixture::new();
    f.write(SyncSide::Left, "CON.txt", b"x");
    assert!(preview_folder_sync(&f.left, &f.right, None, bidir(), &mut context()).is_err());
}
#[cfg(unix)]
#[test]
fn incomplete_scan_with_symlink_fails_closed() {
    let f = Fixture::new();
    f.write(SyncSide::Left, "a", b"x");
    std::os::unix::fs::symlink(f.left.join("a"), f.right.join("link")).unwrap();
    assert!(preview_folder_sync(&f.left, &f.right, None, bidir(), &mut context()).is_err());
}
