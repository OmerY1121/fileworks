use fileworks::core::compare_merge::{
    CompareContext, CompareError, CompareLimits, CompareMode, CompareOptions, RenameEvidence,
    RenameKind, RenameReport, detect_renames,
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

    fn write(&self, root: &Path, name: &str, bytes: &[u8]) {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    fn run(&self, ctx: &mut CompareContext) -> RenameReport {
        detect_renames(&self.left, &self.right, ctx).unwrap()
    }
}

fn context(mode: CompareMode, limits: CompareLimits) -> CompareContext {
    CompareContext::new(CompareOptions { mode, limits }, ScanCancellation::new())
}

fn content() -> CompareContext {
    context(CompareMode::Content, CompareLimits::default())
}

#[test]
fn empty_trees() {
    let f = Fixture::new();
    assert_eq!(f.run(&mut content()), RenameReport::default());
}

#[test]
fn matching_relative_paths_never_become_rename_candidates() {
    let f = Fixture::new();
    f.write(&f.left, "same", b"old");
    f.write(&f.right, "same", b"new");
    let mut ctx = content();
    assert_eq!(f.run(&mut ctx), RenameReport::default());
    assert_eq!(ctx.progress().bytes_read, 0);
}

#[test]
fn unique_hash_detects_rename_without_writes() {
    let f = Fixture::new();
    f.write(&f.left, "old", b"payload");
    f.write(&f.right, "new", b"payload");
    let mut ctx = content();
    let report = f.run(&mut ctx);
    assert_eq!(report.matches.len(), 1);
    assert_eq!(report.matches[0].kind, RenameKind::Rename);
    assert_eq!(report.matches[0].evidence, RenameEvidence::SameBlake3);
    assert_eq!(ctx.progress().bytes_read, 14);
    assert_eq!(fs::read(f.left.join("old")).unwrap(), b"payload");
    assert_eq!(fs::read(f.right.join("new")).unwrap(), b"payload");
    assert!(!f.left.join("new").exists());
}

#[test]
fn move_between_directories() {
    let f = Fixture::new();
    f.write(&f.left, "a/file", b"x");
    f.write(&f.right, "b/file", b"x");
    assert_eq!(f.run(&mut content()).matches[0].kind, RenameKind::Move);
}

#[test]
fn move_and_rename_with_unicode() {
    let f = Fixture::new();
    f.write(&f.left, "eski/ç.txt", b"x");
    f.write(&f.right, "yeni/ğ.txt", b"x");
    let report = f.run(&mut content());
    assert_eq!(report.matches[0].kind, RenameKind::MoveAndRename);
    assert_eq!(report.matches[0].right_path, Path::new("yeni/ğ.txt"));
}

#[test]
fn different_sizes_do_not_trigger_payload_reads() {
    let f = Fixture::new();
    f.write(&f.left, "old", b"a");
    f.write(&f.right, "new", b"bb");
    let mut ctx = content();
    let report = f.run(&mut ctx);
    assert!(report.matches.is_empty());
    assert_eq!(report.unmatched_left, vec![PathBuf::from("old")]);
    assert_eq!(report.unmatched_right, vec![PathBuf::from("new")]);
    assert_eq!(ctx.progress().bytes_read, 0);
}

#[test]
fn equal_size_is_not_content_evidence() {
    let f = Fixture::new();
    f.write(&f.left, "old", b"ab");
    f.write(&f.right, "new", b"ac");
    let report = f.run(&mut content());
    assert!(report.matches.is_empty());
    assert!(report.ambiguous.is_empty());
    assert_eq!(report.unmatched_left.len(), 1);
    assert_eq!(report.unmatched_right.len(), 1);
}

#[test]
fn metadata_mode_never_hashes() {
    let f = Fixture::new();
    f.write(&f.left, "old", b"same");
    f.write(&f.right, "new", b"same");
    let mut ctx = context(CompareMode::Metadata, CompareLimits::default());
    let report = f.run(&mut ctx);
    assert!(report.matches.is_empty());
    assert_eq!(ctx.progress().bytes_read, 0);
}

#[test]
fn duplicates_on_left_are_ambiguous() {
    let f = Fixture::new();
    f.write(&f.left, "a", b"same");
    f.write(&f.left, "b", b"same");
    f.write(&f.right, "c", b"same");
    let report = f.run(&mut content());
    assert!(report.matches.is_empty());
    assert_eq!(report.ambiguous.len(), 1);
    assert_eq!(report.ambiguous[0].left_paths.len(), 2);
    assert_eq!(report.ambiguous[0].right_paths.len(), 1);
    assert_eq!(report.ambiguous[0].evidence, RenameEvidence::SameBlake3);
    assert!(report.unmatched_left.is_empty());
}

#[test]
fn duplicates_on_right_are_ambiguous() {
    let f = Fixture::new();
    f.write(&f.left, "a", b"same");
    f.write(&f.right, "b", b"same");
    f.write(&f.right, "c", b"same");
    let report = f.run(&mut content());
    assert!(report.matches.is_empty());
    assert_eq!(report.ambiguous[0].right_paths.len(), 2);
}

#[test]
fn duplicate_empty_files_form_one_group_not_pair_product() {
    let f = Fixture::new();
    for i in 0..10 {
        f.write(&f.left, &format!("a{i}"), b"");
        f.write(&f.right, &format!("b{i}"), b"");
    }
    let report = f.run(&mut content());
    assert_eq!(report.ambiguous.len(), 1);
    assert_eq!(report.ambiguous[0].left_paths.len(), 10);
    assert_eq!(report.ambiguous[0].right_paths.len(), 10);
}

#[test]
fn identity_evidence_uses_no_payload_reads() {
    let f = Fixture::new();
    f.write(&f.left, "old", b"same");
    fs::hard_link(f.left.join("old"), f.right.join("new")).unwrap();
    let mut ctx = context(CompareMode::Metadata, CompareLimits::default());
    let report = f.run(&mut ctx);
    assert_eq!(report.matches[0].evidence, RenameEvidence::SameFileIdentity);
    assert_eq!(ctx.progress().bytes_read, 0);
}

#[test]
fn multiple_hard_link_aliases_are_ambiguous() {
    let f = Fixture::new();
    f.write(&f.left, "a", b"same");
    fs::hard_link(f.left.join("a"), f.left.join("b")).unwrap();
    fs::hard_link(f.left.join("a"), f.right.join("c")).unwrap();
    let report = f.run(&mut content());
    assert!(report.matches.is_empty());
    assert!(report.ambiguous[0].has_visible_aliases);
    assert_eq!(
        report.ambiguous[0].evidence,
        RenameEvidence::SameFileIdentity
    );
}

#[test]
fn retained_alias_prevents_unique_identity_pair() {
    let f = Fixture::new();
    f.write(&f.left, "a", b"same");
    fs::hard_link(f.left.join("a"), f.left.join("keep")).unwrap();
    fs::hard_link(f.left.join("a"), f.right.join("keep")).unwrap();
    fs::hard_link(f.left.join("a"), f.right.join("b")).unwrap();
    let report = f.run(&mut content());
    assert!(report.matches.is_empty());
    assert!(report.ambiguous[0].has_visible_aliases);
}

#[test]
fn same_size_candidates_are_hashed_once_each() {
    let f = Fixture::new();
    for (root, name, bytes) in [
        (&f.left, "a", b"aa"),
        (&f.left, "b", b"bb"),
        (&f.right, "c", b"bb"),
        (&f.right, "d", b"aa"),
    ] {
        f.write(root, name, bytes);
    }
    let mut ctx = content();
    let report = f.run(&mut ctx);
    assert_eq!(ctx.progress().bytes_read, 8);
    assert_eq!(report.matches.len(), 2);
    assert_eq!(report.matches[0].left_path, Path::new("a"));
    assert_eq!(report.matches[0].right_path, Path::new("d"));
}

#[test]
fn type_conflict_is_not_a_rename_candidate() {
    let f = Fixture::new();
    f.write(&f.left, "same", b"x");
    fs::create_dir(f.right.join("same")).unwrap();
    f.write(&f.right, "new", b"x");
    let report = f.run(&mut content());
    assert!(report.matches.is_empty());
    assert_eq!(report.unmatched_right, vec![PathBuf::from("new")]);
}

#[test]
fn read_budget_failure_returns_no_report() {
    let f = Fixture::new();
    f.write(&f.left, "a", b"abc");
    f.write(&f.right, "b", b"abc");
    let mut ctx = context(
        CompareMode::Content,
        CompareLimits::new(100, 100, 5).unwrap(),
    );
    assert!(matches!(
        detect_renames(&f.left, &f.right, &mut ctx),
        Err(CompareError::LimitExceeded(_))
    ));
}

#[test]
fn output_budget_bounds_ambiguity_paths() {
    let f = Fixture::new();
    f.write(&f.left, "a", b"x");
    f.write(&f.left, "b", b"x");
    f.write(&f.right, "c", b"x");
    let mut ctx = context(
        CompareMode::Content,
        CompareLimits::new(100, 2, 100).unwrap(),
    );
    assert!(matches!(
        detect_renames(&f.left, &f.right, &mut ctx),
        Err(CompareError::LimitExceeded(_))
    ));
}

#[test]
fn entry_limit_rejects_incomplete_inventory() {
    let f = Fixture::new();
    f.write(&f.left, "a", b"x");
    let mut ctx = context(
        CompareMode::Content,
        CompareLimits::new(2, 10, 100).unwrap(),
    );
    assert!(matches!(
        detect_renames(&f.left, &f.right, &mut ctx),
        Err(CompareError::LimitExceeded(_))
    ));
}

#[test]
fn cancellation_prevents_scanning() {
    let f = Fixture::new();
    let cancel = ScanCancellation::new();
    cancel.cancel();
    let mut ctx = CompareContext::new(CompareOptions::default(), cancel);
    assert!(matches!(
        detect_renames(&f.left, &f.right, &mut ctx),
        Err(CompareError::Cancelled)
    ));
    assert_eq!(ctx.progress().entries_seen, 0);
}
