use fileworks::core::compare_merge::{
    CompareContext, CompareError, CompareLimits, CompareMode, CompareOptions, MergeChoice,
    MergeChunk, MergePreview, MergeResolution, TextEncoding, merge_text_files,
};
use fileworks::core::storage::ScanCancellation;
use std::fs;

fn context() -> CompareContext {
    CompareContext::new(CompareOptions::default(), ScanCancellation::new())
}

fn run(
    b: &[u8],
    l: &[u8],
    i: &[u8],
    ctx: &mut CompareContext,
) -> Result<MergePreview, CompareError> {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let paths = [root.join("base"), root.join("local"), root.join("incoming")];
    for (path, bytes) in paths.iter().zip([b, l, i]) {
        fs::write(path, bytes).unwrap();
    }
    let result = merge_text_files(&paths[0], &paths[1], &paths[2], ctx);
    for (path, bytes) in paths.iter().zip([b, l, i]) {
        assert_eq!(fs::read(path).unwrap().as_slice(), bytes);
    }
    result
}

fn preview(b: &str, l: &str, i: &str) -> MergePreview {
    run(b.as_bytes(), l.as_bytes(), i.as_bytes(), &mut context()).unwrap()
}

fn merged(b: &str, l: &str, i: &str) -> String {
    let p = preview(b, l, i);
    assert_eq!(p.conflict_count(), 0);
    p.resolve(&[], &context()).unwrap()
}

fn decision(id: usize, choice: MergeChoice) -> MergeResolution {
    MergeResolution {
        conflict_id: id,
        choice,
    }
}

#[test]
fn unchanged_and_empty() {
    assert_eq!(merged("", "", ""), "");
    assert_eq!(merged("a\n", "a\n", "a\n"), "a\n");
}

#[test]
fn local_only() {
    assert_eq!(merged("a\n", "b\n", "a\n"), "b\n");
}
#[test]
fn incoming_only() {
    assert_eq!(merged("a\n", "a\n", "b\n"), "b\n");
}
#[test]
fn identical_changes_only_once() {
    assert_eq!(merged("a\n", "x\na\n", "x\na\n"), "x\na\n");
}

#[test]
fn disjoint_replacements() {
    assert_eq!(merged("a\nb\nc\n", "A\nb\nc\n", "a\nb\nC\n"), "A\nb\nC\n");
}

#[test]
fn adjacent_replacements() {
    assert_eq!(merged("a\nb\n", "A\nb\n", "a\nB\n"), "A\nB\n");
}

#[test]
fn disjoint_insert_delete() {
    assert_eq!(
        merged("a\nb\nc\nd\n", "x\na\nb\nc\nd\n", "a\nb\nd\n"),
        "x\na\nb\nd\n"
    );
}

#[test]
fn identical_insertion_with_independent_edits() {
    assert_eq!(
        merged("a\nb\nc\nd\n", "A\nb\nx\nc\nd\n", "a\nb\nx\nc\nD\n"),
        "A\nb\nx\nc\nD\n"
    );
}

#[test]
fn same_line_conflict_has_all_three_versions() {
    let p = preview("a\nb\nc\n", "a\nL\nc\n", "a\nI\nc\n");
    assert_eq!(p.conflict_count(), 1);
    let c = p
        .chunks()
        .iter()
        .find_map(|chunk| match chunk {
            MergeChunk::Conflict(c) => Some(c),
            _ => None,
        })
        .unwrap();
    assert_eq!(c.id, 1);
    assert_eq!(c.base_lines, 1..2);
    assert_eq!((&*c.base, &*c.local, &*c.incoming), ("b\n", "L\n", "I\n"));
}

#[test]
fn same_gap_insertion_conflict() {
    let p = preview("a\nb\n", "a\nL\nb\n", "a\nI\nb\n");
    assert_eq!(p.conflict_count(), 1);
    assert_eq!(
        p.resolve(&[decision(1, MergeChoice::Base)], &context())
            .unwrap(),
        "a\nb\n"
    );
}

#[test]
fn empty_base_conflict() {
    let p = preview("", "L", "I");
    assert_eq!(p.conflict_count(), 1);
    assert_eq!(
        p.resolve(&[decision(1, MergeChoice::Incoming)], &context())
            .unwrap(),
        "I"
    );
}

#[test]
fn delete_modify_conflict() {
    let p = preview("a\nb\nc\n", "a\nc\n", "a\nB\nc\n");
    assert_eq!(p.conflict_count(), 1);
    assert_eq!(
        p.resolve(&[decision(1, MergeChoice::Local)], &context())
            .unwrap(),
        "a\nc\n"
    );
}

#[test]
fn insertion_at_replacement_boundary_is_conservative() {
    let p = preview("a\nb\n", "a\nx\nb\n", "a\nB\n");
    assert_eq!(p.conflict_count(), 1);
    assert_eq!(
        p.resolve(&[decision(1, MergeChoice::Incoming)], &context())
            .unwrap(),
        "a\nB\n"
    );
}

#[test]
fn overlapping_hunks_group_transitively() {
    let p = preview("a\nb\nc\nd\ne\n", "A\nB\nc\nD\nE\n", "a\nX\nY\nZ\ne\n");
    assert_eq!(p.conflict_count(), 1);
    assert_eq!(
        p.resolve(&[decision(1, MergeChoice::Local)], &context())
            .unwrap(),
        "A\nB\nc\nD\nE\n"
    );
    assert_eq!(
        p.resolve(&[decision(1, MergeChoice::Incoming)], &context())
            .unwrap(),
        "a\nX\nY\nZ\ne\n"
    );
}

#[test]
fn manual_choices_and_custom_text() {
    let p = preview("a\nb\nc\n", "a\nL\nc\n", "a\nI\nc\n");
    for (choice, expected) in [
        (MergeChoice::Base, "a\nb\nc\n"),
        (MergeChoice::Local, "a\nL\nc\n"),
        (MergeChoice::Incoming, "a\nI\nc\n"),
        (MergeChoice::Custom("Özel\n".into()), "a\nÖzel\nc\n"),
    ] {
        assert_eq!(
            p.resolve(&[decision(1, choice)], &context()).unwrap(),
            expected
        );
    }
}

#[test]
fn independent_conflicts_and_decision_order() {
    let p = preview("a\nb\nc\n", "L\nb\nM\n", "I\nb\nJ\n");
    assert_eq!(p.conflict_count(), 2);
    assert_eq!(
        p.resolve(
            &[
                decision(2, MergeChoice::Incoming),
                decision(1, MergeChoice::Local)
            ],
            &context()
        )
        .unwrap(),
        "L\nb\nJ\n"
    );
}

#[test]
fn reject_missing_duplicate_and_unknown_decisions() {
    let p = preview("a\nb\nc\n", "L\nb\nM\n", "I\nb\nJ\n");
    for decisions in [
        vec![],
        vec![
            decision(1, MergeChoice::Base),
            decision(1, MergeChoice::Local),
        ],
        vec![
            decision(0, MergeChoice::Base),
            decision(2, MergeChoice::Local),
        ],
        vec![
            decision(1, MergeChoice::Base),
            decision(3, MergeChoice::Local),
        ],
    ] {
        assert!(matches!(
            p.resolve(&decisions, &context()),
            Err(CompareError::InvalidInput(_))
        ));
    }
}

#[test]
fn preserves_unicode_line_endings_and_no_final_newline() {
    assert_eq!(
        merged("a\r\nb\rc", "Türkçe 😀\r\nb\rc", "a\r\nb\r最後"),
        "Türkçe 😀\r\nb\r最後"
    );
}

#[test]
fn reports_input_encodings() {
    let p = run(
        b"\xef\xbb\xbfa",
        b"\xff\xfea\0",
        b"\xfe\xff\0b",
        &mut context(),
    )
    .unwrap();
    assert_eq!(
        (p.base_encoding, p.local_encoding, p.incoming_encoding),
        (
            TextEncoding::Utf8Bom,
            TextEncoding::Utf16Le,
            TextEncoding::Utf16Be
        )
    );
    assert_eq!(p.resolve(&[], &context()).unwrap(), "b");
}

#[test]
fn invalid_text_and_custom_control_rejected() {
    assert!(matches!(
        run(b"a", b"\xff", b"b", &mut context()),
        Err(CompareError::InvalidInput(_))
    ));
    let p = preview("a", "b", "c");
    assert!(matches!(
        p.resolve(&[decision(1, MergeChoice::Custom("\0".into()))], &context()),
        Err(CompareError::InvalidInput(_))
    ));
}

#[test]
fn read_and_entry_limits() {
    for limits in [
        CompareLimits::new(2, 10, 100).unwrap(),
        CompareLimits::new(3, 10, 2).unwrap(),
    ] {
        let mut ctx = CompareContext::new(
            CompareOptions {
                limits,
                ..Default::default()
            },
            ScanCancellation::new(),
        );
        assert!(matches!(
            run(b"a", b"b", b"c", &mut ctx),
            Err(CompareError::LimitExceeded(_))
        ));
    }
}

#[test]
fn shared_diff_budget() {
    let b = "a\n".repeat(1500);
    let l = "b\n".repeat(1500);
    let i = "c\n".repeat(1500);
    assert!(matches!(
        run(b.as_bytes(), l.as_bytes(), i.as_bytes(), &mut context()),
        Err(CompareError::LimitExceeded(_))
    ));
}

#[test]
fn large_single_changed_side_uses_fast_path() {
    let b = "a\n".repeat(5000);
    let l = "b\n".repeat(5000);
    assert_eq!(merged(&b, &l, &b), l);
}

#[test]
fn custom_output_limit() {
    let p = preview("a", "b", "c");
    let decisions = [decision(
        1,
        MergeChoice::Custom("x".repeat(12 * 1024 * 1024 + 1)),
    )];
    assert!(matches!(
        p.resolve(&decisions, &context()),
        Err(CompareError::LimitExceeded(_))
    ));
}

#[test]
fn cancellation_and_metadata_mode() {
    let token = ScanCancellation::new();
    token.cancel();
    let mut cancelled = CompareContext::new(CompareOptions::default(), token);
    assert!(matches!(
        run(b"a", b"b", b"c", &mut cancelled),
        Err(CompareError::Cancelled)
    ));
    let p = preview("a", "b", "c");
    assert!(matches!(
        p.resolve(&[decision(1, MergeChoice::Base)], &cancelled),
        Err(CompareError::Cancelled)
    ));
    let mut meta = CompareContext::new(
        CompareOptions {
            mode: CompareMode::Metadata,
            ..Default::default()
        },
        ScanCancellation::new(),
    );
    assert!(matches!(
        run(b"a", b"b", b"c", &mut meta),
        Err(CompareError::InvalidInput(_))
    ));
}
