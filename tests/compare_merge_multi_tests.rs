use fileonaut::core::compare_merge::{
    CompareContext, CompareError, CompareLimits, CompareMode, CompareOptions, MultiConflictPolicy,
    MultiEntryKind, MultiMergeOptions, MultiMergePreview, MultiProposal, preview_multi_merge,
};
use fileonaut::core::storage::ScanCancellation;
use std::fs;
use std::path::PathBuf;

struct Fixture {
    _temp: tempfile::TempDir,
    sources: Vec<PathBuf>,
}
impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let sources: Vec<_> = (0..3).map(|i| root.join(format!("source{i}"))).collect();
        for source in &sources {
            fs::create_dir(source).unwrap();
        }
        Self {
            _temp: temp,
            sources,
        }
    }
    fn write(&self, source: usize, path: &str, bytes: &[u8]) {
        let path = self.sources[source].join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    fn preview(&self, options: &MultiMergeOptions, ctx: &mut CompareContext) -> MultiMergePreview {
        preview_multi_merge(&self.sources, options, ctx).unwrap()
    }
}
fn context() -> CompareContext {
    CompareContext::new(CompareOptions::default(), ScanCancellation::new())
}
fn manual() -> MultiMergeOptions {
    MultiMergeOptions::default()
}
fn priority() -> MultiMergeOptions {
    MultiMergeOptions {
        policy: MultiConflictPolicy::PreferFirstSource,
        ..manual()
    }
}
fn choice(path: &str, index: usize) -> MultiMergeOptions {
    let mut options = manual();
    options.choices.insert(PathBuf::from(path), index);
    options
}

#[test]
fn empty_sources() {
    let f = Fixture::new();
    let result = f.preview(&manual(), &mut context());
    assert!(result.entries.is_empty());
    assert!(result.source_conflicts_resolved());
}
#[test]
fn three_source_union_and_order() {
    let f = Fixture::new();
    f.write(0, "c", b"123");
    f.write(1, "a", b"1");
    f.write(2, "b", b"12");
    let result = f.preview(&manual(), &mut context());
    assert_eq!(
        result
            .entries
            .iter()
            .map(|e| e.relative_path.clone())
            .collect::<Vec<_>>(),
        ["a", "b", "c"].map(PathBuf::from).to_vec()
    );
    assert_eq!(result.summary.proposed_files, 3);
    assert_eq!(result.summary.proposed_bytes, 6);
    assert!(result.source_conflicts_resolved());
}
#[test]
fn shared_and_empty_directories() {
    let f = Fixture::new();
    fs::create_dir(f.sources[0].join("empty")).unwrap();
    fs::create_dir(f.sources[1].join("empty")).unwrap();
    f.write(2, "empty/inside", b"a");
    let result = f.preview(&manual(), &mut context());
    assert_eq!(result.summary.proposed_directories, 1);
    assert_eq!(result.entries[0].candidates.len(), 3);
    assert_eq!(result.entries[0].proposal, MultiProposal::CreateDirectory);
}
#[test]
fn identical_files_are_hashed_once_per_candidate() {
    let f = Fixture::new();
    for i in 0..3 {
        f.write(i, "same", b"abc");
    }
    let mut ctx = context();
    let result = f.preview(&manual(), &mut ctx);
    assert_eq!(result.entries[0].kind, MultiEntryKind::IdenticalFiles);
    assert_eq!(ctx.progress().bytes_read, 9);
    assert_eq!(result.summary.proposed_bytes, 3);
    assert!(matches!(
        result.entries[0].proposal,
        MultiProposal::CopyFile {
            source_index: 0,
            ..
        }
    ));
}
#[test]
fn different_same_size_is_unresolved() {
    let f = Fixture::new();
    f.write(0, "same", b"abc");
    f.write(1, "same", b"xyz");
    let result = f.preview(&manual(), &mut context());
    assert_eq!(result.entries[0].kind, MultiEntryKind::ContentConflict);
    assert_eq!(result.entries[0].proposal, MultiProposal::Unresolved);
    assert!(!result.source_conflicts_resolved());
    assert_eq!(result.entries[0].candidates.len(), 2);
}
#[test]
fn differing_sizes_skip_hashes_when_unresolved() {
    let f = Fixture::new();
    f.write(0, "same", b"a");
    f.write(1, "same", b"long");
    let mut ctx = context();
    let result = f.preview(&manual(), &mut ctx);
    assert_eq!(result.summary.unresolved, 1);
    assert_eq!(ctx.progress().bytes_read, 0);
}
#[test]
fn explicit_priority_picks_first_present_source() {
    let f = Fixture::new();
    f.write(1, "same", b"a");
    f.write(2, "same", b"long");
    let mut ctx = context();
    let result = f.preview(&priority(), &mut ctx);
    assert!(matches!(
        result.entries[0].proposal,
        MultiProposal::CopyFile {
            source_index: 1,
            ..
        }
    ));
    assert_eq!(ctx.progress().bytes_read, 1);
    assert!(result.source_conflicts_resolved());
}
#[test]
fn manual_choice_overrides_priority() {
    let f = Fixture::new();
    f.write(0, "same", b"a");
    f.write(2, "same", b"long");
    let mut options = choice("same", 2);
    options.policy = MultiConflictPolicy::PreferFirstSource;
    let result = f.preview(&options, &mut context());
    assert!(matches!(
        result.entries[0].proposal,
        MultiProposal::CopyFile {
            source_index: 2,
            ..
        }
    ));
    assert_eq!(result.summary.proposed_bytes, 4);
    assert_eq!(result.entries[0].candidates.len(), 2);
}
#[test]
fn invalid_source_choice_rejected() {
    let f = Fixture::new();
    f.write(0, "same", b"a");
    f.write(1, "same", b"long");
    assert!(matches!(
        preview_multi_merge(&f.sources, &choice("same", 2), &mut context()),
        Err(CompareError::InvalidInput(_))
    ));
}
#[test]
fn unknown_choice_rejected() {
    let f = Fixture::new();
    assert!(matches!(
        preview_multi_merge(&f.sources, &choice("missing", 0), &mut context()),
        Err(CompareError::InvalidInput(_))
    ));
}
#[test]
fn choice_for_identical_path_rejected() {
    let f = Fixture::new();
    f.write(0, "same", b"a");
    f.write(1, "same", b"a");
    assert!(matches!(
        preview_multi_merge(&f.sources, &choice("same", 1), &mut context()),
        Err(CompareError::InvalidInput(_))
    ));
}
#[test]
fn type_conflicts_block_descendants_even_with_priority() {
    let f = Fixture::new();
    f.write(0, "same", b"file");
    f.write(1, "same/sub/file", b"payload");
    let mut ctx = context();
    let result = f.preview(&priority(), &mut ctx);
    assert_eq!(result.entries[0].kind, MultiEntryKind::TypeConflict);
    assert_eq!(result.entries[0].proposal, MultiProposal::Unresolved);
    assert_eq!(result.summary.blocked, 2);
    assert_eq!(result.summary.proposed_files, 0);
    assert_eq!(ctx.progress().bytes_read, 0);
    assert!(!result.source_conflicts_resolved());
}
#[test]
fn type_conflict_choice_rejected() {
    let f = Fixture::new();
    f.write(0, "same", b"file");
    f.write(1, "same/sub", b"payload");
    assert!(matches!(
        preview_multi_merge(&f.sources, &choice("same", 0), &mut context()),
        Err(CompareError::InvalidInput(_))
    ));
}
#[test]
fn portable_case_alias_rejected_across_sources() {
    let f = Fixture::new();
    f.write(0, "Report", b"a");
    f.write(1, "report", b"b");
    assert!(matches!(
        preview_multi_merge(&f.sources, &manual(), &mut context()),
        Err(CompareError::InvalidInput(_))
    ));
}
#[test]
fn unicode_and_fingerprinted_copy_remain_read_only() {
    let f = Fixture::new();
    f.write(2, "belgeler/çalışma.txt", b"abc");
    let result = f.preview(&manual(), &mut context());
    let MultiProposal::CopyFile {
        source_index,
        fingerprint,
    } = &result.entries[1].proposal
    else {
        panic!("missing proposed copy")
    };
    assert_eq!(*source_index, 2);
    assert_eq!(fingerprint.hash, blake3::hash(b"abc").to_hex().to_string());
    assert_eq!(
        fs::read(f.sources[2].join("belgeler/çalışma.txt")).unwrap(),
        b"abc"
    );
    assert_eq!(fs::read_dir(&f.sources[0]).unwrap().count(), 0);
    assert_eq!(fs::read_dir(&f.sources[1]).unwrap().count(), 0);
}
#[test]
fn invalid_source_count_and_duplicate_root() {
    let f = Fixture::new();
    assert!(preview_multi_merge(&f.sources[..1], &manual(), &mut context()).is_err());
    assert!(
        preview_multi_merge(&vec![f.sources[0].clone(); 33], &manual(), &mut context()).is_err()
    );
    assert!(
        preview_multi_merge(
            &[f.sources[0].clone(), f.sources[0].clone()],
            &manual(),
            &mut context()
        )
        .is_err()
    );
}
#[test]
fn nested_sources_rejected() {
    let f = Fixture::new();
    let nested = f.sources[0].join("nested");
    fs::create_dir(&nested).unwrap();
    assert!(
        preview_multi_merge(&[f.sources[0].clone(), nested], &manual(), &mut context()).is_err()
    );
}
#[test]
fn missing_source_aborts_preview() {
    let f = Fixture::new();
    fs::remove_dir(&f.sources[2]).unwrap();
    assert!(preview_multi_merge(&f.sources, &manual(), &mut context()).is_err());
}
#[test]
fn metadata_only_mode_rejected() {
    let f = Fixture::new();
    let mut ctx = CompareContext::new(
        CompareOptions {
            mode: CompareMode::Metadata,
            ..CompareOptions::default()
        },
        ScanCancellation::new(),
    );
    assert!(matches!(
        preview_multi_merge(&f.sources, &manual(), &mut ctx),
        Err(CompareError::InvalidInput(_))
    ));
}
#[test]
fn entry_and_read_budgets_fail_closed() {
    let f = Fixture::new();
    f.write(0, "large", b"abc");
    for limits in [
        CompareLimits::new(2, 100, 100).unwrap(),
        CompareLimits::new(100, 100, 2).unwrap(),
    ] {
        let mut ctx = CompareContext::new(
            CompareOptions {
                mode: CompareMode::Content,
                limits,
            },
            ScanCancellation::new(),
        );
        assert!(matches!(
            preview_multi_merge(&f.sources, &manual(), &mut ctx),
            Err(CompareError::LimitExceeded(_))
        ));
    }
}
#[test]
fn conflict_budget_enforced() {
    let f = Fixture::new();
    for path in ["a", "b"] {
        f.write(0, path, b"a");
        f.write(1, path, b"long");
    }
    let limits = CompareLimits::new(100, 1, 100).unwrap();
    let mut ctx = CompareContext::new(
        CompareOptions {
            mode: CompareMode::Content,
            limits,
        },
        ScanCancellation::new(),
    );
    assert!(matches!(
        preview_multi_merge(&f.sources, &manual(), &mut ctx),
        Err(CompareError::LimitExceeded(_))
    ));
}
#[test]
fn cancelled_preview() {
    let f = Fixture::new();
    let cancel = ScanCancellation::new();
    cancel.cancel();
    let mut ctx = CompareContext::new(CompareOptions::default(), cancel);
    assert!(matches!(
        preview_multi_merge(&f.sources, &manual(), &mut ctx),
        Err(CompareError::Cancelled)
    ));
}
