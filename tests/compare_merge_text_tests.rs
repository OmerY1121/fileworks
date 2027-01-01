use fileonaut::core::compare_merge::{
    CompareContext, CompareError, CompareLimits, CompareMode, CompareOptions, TextCompareOptions,
    TextComparison, TextDetail, TextEdit, TextEncoding, TextWhitespace, compare_text_files,
};
use fileonaut::core::storage::ScanCancellation;
use std::fs;

fn context() -> CompareContext {
    CompareContext::new(CompareOptions::default(), ScanCancellation::new())
}

fn run(
    a: &[u8],
    b: &[u8],
    options: TextCompareOptions,
    ctx: &mut CompareContext,
) -> Result<TextComparison, CompareError> {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let left = root.join("left.txt");
    let right = root.join("right.txt");
    fs::write(&left, a).unwrap();
    fs::write(&right, b).unwrap();
    let result = compare_text_files(&left, &right, options, ctx);
    assert_eq!(fs::read(left).unwrap(), a);
    assert_eq!(fs::read(right).unwrap(), b);
    result
}

fn exact(a: &[u8], b: &[u8]) -> TextComparison {
    run(a, b, TextCompareOptions::default(), &mut context()).unwrap()
}

fn utf16(text: &str, le: bool) -> Vec<u8> {
    let mut bytes = if le {
        vec![0xff, 0xfe]
    } else {
        vec![0xfe, 0xff]
    };
    for u in text.encode_utf16() {
        bytes.extend(if le { u.to_le_bytes() } else { u.to_be_bytes() });
    }
    bytes
}

#[test]
fn empty_and_identical_text() {
    assert!(exact(b"", b"").equivalent());
    assert!(exact(b"one\ntwo\n", b"one\ntwo\n").equivalent());
}

#[test]
fn utf8_bom_is_reported_not_compared_as_content() {
    let r = exact(b"\xef\xbb\xbfhello", b"hello");
    assert_eq!(r.left_encoding, TextEncoding::Utf8Bom);
    assert_eq!(r.right_encoding, TextEncoding::Utf8);
    assert!(r.equivalent());
}

#[test]
fn utf16_endianness_and_surrogate_pairs() {
    let r = exact(&utf16("Türkçe 😀\n", true), &utf16("Türkçe 😀\n", false));
    assert_eq!(r.left_encoding, TextEncoding::Utf16Le);
    assert_eq!(r.right_encoding, TextEncoding::Utf16Be);
    assert!(r.equivalent());
}

#[test]
fn insertion_and_deletion_are_aligned() {
    let r = exact(b"a\nb\nc\n", b"a\nx\nb\nc\n");
    assert_eq!(
        r.line_edits,
        vec![TextEdit {
            left: 1..1,
            right: 1..2
        }]
    );
    let r = exact(b"a\nx\nb\nc\n", b"a\nb\nc\n");
    assert_eq!(
        r.line_edits,
        vec![TextEdit {
            left: 1..2,
            right: 1..1
        }]
    );
}

#[test]
fn separated_replacements_are_separate_hunks() {
    let r = exact(b"a\nb\nc\nd\ne\n", b"a\nx\nc\ny\ne\n");
    assert_eq!(
        r.line_edits,
        vec![
            TextEdit {
                left: 1..2,
                right: 1..2
            },
            TextEdit {
                left: 3..4,
                right: 3..4
            }
        ]
    );
}

#[test]
fn repeated_lines_produce_reconstructable_edit_script() {
    let r = exact(b"a\nb\na\nc\n", b"b\na\na\nd\n");
    let mut reconstructed = String::new();
    let mut cursor = 0;
    for edit in &r.line_edits {
        for i in cursor..edit.left.start {
            reconstructed.push_str(&r.left_text[r.left_lines[i].clone()]);
        }
        for i in edit.right.clone() {
            reconstructed.push_str(&r.right_text[r.right_lines[i].clone()]);
        }
        cursor = edit.left.end;
    }
    for i in cursor..r.left_lines.len() {
        reconstructed.push_str(&r.left_text[r.left_lines[i].clone()]);
    }
    assert_eq!(reconstructed, r.right_text);
}

#[test]
fn line_ranges_preserve_crlf_cr_and_lf() {
    let r = exact(b"a\r\nb\rc\n", b"a\r\nb\rc\n");
    assert_eq!(r.left_lines, vec![0..3, 3..5, 5..7]);
}

#[test]
fn final_newline_remains_significant() {
    let options = TextCompareOptions {
        ignore_line_endings: true,
        ..Default::default()
    };
    assert!(
        !run(b"a\n", b"a", options, &mut context())
            .unwrap()
            .equivalent()
    );
    assert_eq!(exact(b"a\n", b"a\n").left_lines.len(), 1);
}

#[test]
fn ignores_terminator_style_when_requested() {
    let options = TextCompareOptions {
        ignore_line_endings: true,
        ..Default::default()
    };
    assert!(
        run(b"a\r\nb\r", b"a\nb\n", options, &mut context())
            .unwrap()
            .equivalent()
    );
    assert!(!exact(b"a\r\n", b"a\n").equivalent());
}

#[test]
fn ignores_trailing_but_not_internal_whitespace() {
    let options = TextCompareOptions {
        whitespace: TextWhitespace::IgnoreTrailing,
        ..Default::default()
    };
    assert!(
        run(b"a \t\n", b"a\n", options, &mut context())
            .unwrap()
            .equivalent()
    );
    assert!(
        !run(b"a b\n", b"ab\n", options, &mut context())
            .unwrap()
            .equivalent()
    );
}

#[test]
fn ignore_all_whitespace_handles_unicode() {
    let options = TextCompareOptions {
        whitespace: TextWhitespace::IgnoreAll,
        ..Default::default()
    };
    assert!(
        run("a\u{2003}b\n".as_bytes(), b"ab\n", options, &mut context())
            .unwrap()
            .equivalent()
    );
}

#[test]
fn word_diffs_use_byte_offsets() {
    let options = TextCompareOptions {
        detail: TextDetail::Word,
        ..Default::default()
    };
    let r = run(
        b"hello old world\n",
        b"hello new world\n",
        options,
        &mut context(),
    )
    .unwrap();
    assert_eq!(
        r.inline_edits,
        vec![TextEdit {
            left: 6..9,
            right: 6..9
        }]
    );
}

#[test]
fn character_diffs_preserve_utf8_boundaries_and_absolute_offsets() {
    let options = TextCompareOptions {
        detail: TextDetail::Character,
        ..Default::default()
    };
    let r = run(
        "a\n😀x\n".as_bytes(),
        "a\nöx\n".as_bytes(),
        options,
        &mut context(),
    )
    .unwrap();
    assert_eq!(
        r.inline_edits,
        vec![TextEdit {
            left: 2..6,
            right: 2..4
        }]
    );
    assert_eq!(&r.left_text[r.inline_edits[0].left.clone()], "😀");
}

#[test]
fn character_insertion_has_empty_left_span() {
    let options = TextCompareOptions {
        detail: TextDetail::Character,
        ..Default::default()
    };
    let r = run(b"abc\n", b"axbc\n", options, &mut context()).unwrap();
    assert_eq!(
        r.inline_edits,
        vec![TextEdit {
            left: 1..1,
            right: 1..2
        }]
    );
}

#[test]
fn invalid_utf8_is_rejected() {
    assert!(matches!(
        run(&[0xff], b"", Default::default(), &mut context()),
        Err(CompareError::InvalidInput(_))
    ));
}

#[test]
fn malformed_utf16_is_rejected() {
    for bytes in [&[0xff, 0xfe, 0x00][..], &[0xff, 0xfe, 0x00, 0xd8][..]] {
        assert!(matches!(
            run(bytes, b"", Default::default(), &mut context()),
            Err(CompareError::InvalidInput(_))
        ));
    }
}

#[test]
fn binary_controls_and_utf32_are_rejected() {
    for bytes in [&b"ab\0cd"[..], &[0xff, 0xfe, 0, 0, 65, 0, 0, 0][..]] {
        assert!(matches!(
            run(bytes, b"", Default::default(), &mut context()),
            Err(CompareError::InvalidInput(_))
        ));
    }
}

#[test]
fn large_equal_and_single_edit_inputs_skip_quadratic_work() {
    let prefix = "same\n".repeat(30_000);
    let a = format!("{prefix}old\n{prefix}");
    let b = format!("{prefix}new\n{prefix}");
    assert!(exact(a.as_bytes(), a.as_bytes()).equivalent());
    assert_eq!(
        exact(a.as_bytes(), b.as_bytes()).line_edits,
        vec![TextEdit {
            left: 30_000..30_001,
            right: 30_000..30_001
        }]
    );
}

#[test]
fn dissimilar_large_inputs_hit_work_cap() {
    let a = "a\n".repeat(2100);
    let b = "b\n".repeat(2100);
    assert!(matches!(
        run(
            a.as_bytes(),
            b.as_bytes(),
            Default::default(),
            &mut context()
        ),
        Err(CompareError::LimitExceeded(_))
    ));
}

#[test]
fn line_and_input_size_limits() {
    let a = "\n".repeat(100_001);
    assert!(matches!(
        run(a.as_bytes(), b"", Default::default(), &mut context()),
        Err(CompareError::LimitExceeded(_))
    ));
    let a = vec![b'a'; 4 * 1024 * 1024 + 1];
    let mut ctx = context();
    assert!(matches!(
        run(&a, b"", Default::default(), &mut ctx),
        Err(CompareError::LimitExceeded(_))
    ));
    assert_eq!(ctx.progress().bytes_read, 0);
}

#[test]
fn character_token_limit_is_enforced() {
    let a = "a".repeat(100_001);
    let options = TextCompareOptions {
        detail: TextDetail::Character,
        ..Default::default()
    };
    assert!(matches!(
        run(a.as_bytes(), b"b", options, &mut context()),
        Err(CompareError::LimitExceeded(_))
    ));
}

#[test]
fn shared_read_budget_fails_before_payload() {
    let mut ctx = CompareContext::new(
        CompareOptions {
            mode: CompareMode::Content,
            limits: CompareLimits::new(2, 10, 5).unwrap(),
        },
        ScanCancellation::new(),
    );
    assert!(matches!(
        run(b"abc", b"def", Default::default(), &mut ctx),
        Err(CompareError::LimitExceeded(_))
    ));
    assert_eq!(ctx.progress().bytes_read, 0);
}

#[test]
fn shared_difference_budget_includes_inline_hunks() {
    let mut ctx = CompareContext::new(
        CompareOptions {
            mode: CompareMode::Content,
            limits: CompareLimits::new(2, 1, 100).unwrap(),
        },
        ScanCancellation::new(),
    );
    let options = TextCompareOptions {
        detail: TextDetail::Character,
        ..Default::default()
    };
    assert!(matches!(
        run(b"abc", b"axc", options, &mut ctx),
        Err(CompareError::LimitExceeded(_))
    ));
    assert_eq!(ctx.progress().differences_recorded, 1);
}

#[test]
fn cancellation_and_metadata_mode_reject_text_comparison() {
    let cancellation = ScanCancellation::new();
    cancellation.cancel();
    let mut ctx = CompareContext::new(CompareOptions::default(), cancellation);
    assert!(matches!(
        run(b"a", b"b", Default::default(), &mut ctx),
        Err(CompareError::Cancelled)
    ));
    let mut ctx = CompareContext::new(
        CompareOptions {
            mode: CompareMode::Metadata,
            ..Default::default()
        },
        ScanCancellation::new(),
    );
    assert!(matches!(
        run(b"a", b"b", Default::default(), &mut ctx),
        Err(CompareError::InvalidInput(_))
    ));
}
