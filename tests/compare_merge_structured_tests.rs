use fileonaut::core::compare_merge::{
    CompareContext, CompareError, CompareLimits, CompareMode, CompareOptions, CsvCompareOptions,
    CsvComparison, CsvRowId, JsonComparison, StructuredChange, compare_csv_files,
    compare_json_files,
};
use fileonaut::core::storage::ScanCancellation;
use std::fs;
use std::path::Path;

fn ctx() -> CompareContext {
    CompareContext::new(CompareOptions::default(), ScanCancellation::new())
}
fn inputs<T>(a: &[u8], b: &[u8], f: impl FnOnce(&Path, &Path) -> T) -> T {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let x = root.join("left.txt");
    let y = root.join("right.txt");
    fs::write(&x, a).unwrap();
    fs::write(&y, b).unwrap();
    let result = f(&x, &y);
    assert_eq!(fs::read(x).unwrap(), a);
    assert_eq!(fs::read(y).unwrap(), b);
    result
}
fn json(a: &str, b: &str) -> Result<JsonComparison, CompareError> {
    inputs(a.as_bytes(), b.as_bytes(), |x, y| {
        compare_json_files(x, y, &mut ctx())
    })
}
fn csv(a: &str, b: &str, keys: &[&str]) -> Result<CsvComparison, CompareError> {
    let options = CsvCompareOptions {
        key_columns: keys.iter().map(|s| (*s).to_owned()).collect(),
    };
    inputs(a.as_bytes(), b.as_bytes(), |x, y| {
        compare_csv_files(x, y, &options, &mut ctx())
    })
}
#[test]
fn json_object_order_and_whitespace() {
    assert!(
        json(r#"{"a":1,"b":true}"#, "{\n\"b\": true, \"a\": 1}")
            .unwrap()
            .equivalent()
    );
}
#[test]
fn json_unicode_and_escaped_strings() {
    assert!(
        json(r#"{"x":"\u00f6\ud83d\ude00"}"#, r#"{"x":"ö😀"}"#)
            .unwrap()
            .equivalent()
    );
}
#[test]
fn json_nested_added_removed_modified() {
    let r = json(r#"{"a":{"x":1,"y":2}}"#, r#"{"a":{"x":3,"z":null}}"#).unwrap();
    assert_eq!(
        r.differences
            .iter()
            .map(|d| (d.pointer.as_str(), d.change))
            .collect::<Vec<_>>(),
        vec![
            ("/a/x", StructuredChange::Modified),
            ("/a/y", StructuredChange::Removed),
            ("/a/z", StructuredChange::Added)
        ]
    );
}
#[test]
fn json_pointer_escaping() {
    assert_eq!(
        json(r#"{"a/b~":0}"#, r#"{"a/b~":1}"#).unwrap().differences[0].pointer,
        "/a~1b~0"
    );
}
#[test]
fn json_array_positional() {
    let r = json("[1,2]", "[2,1,3]").unwrap();
    assert_eq!(r.differences.len(), 3);
    assert_eq!(r.differences[2].change, StructuredChange::Added);
}
#[test]
fn json_root_type_change() {
    let r = json("null", "{} ").unwrap();
    assert_eq!(r.differences[0].pointer, "");
    assert_eq!(r.differences[0].change, StructuredChange::Modified);
}
#[test]
fn json_numeric_lexemes_no_rounding() {
    for (a, b) in [
        ("9007199254740992", "9007199254740993"),
        ("1.0", "1"),
        ("1e999", "2e999"),
    ] {
        assert!(!json(a, b).unwrap().equivalent());
    }
}
#[test]
fn json_duplicate_keys_rejected() {
    assert!(matches!(
        json(r#"{"a":1,"\u0061":2}"#, "{}"),
        Err(CompareError::InvalidInput(_))
    ));
}
#[test]
fn json_malformed_documents() {
    for a in [
        "01",
        "1.",
        "1e+",
        "[1,]",
        "{\"a\":1,}",
        "true false",
        "\"\\q\"",
        "\"\\ud800\"",
        "",
        "--1",
    ] {
        assert!(
            matches!(json(a, "null"), Err(CompareError::InvalidInput(_))),
            "{a}"
        );
    }
}
#[test]
fn json_depth_limit() {
    let a = format!("{}0{}", "[".repeat(66), "]".repeat(66));
    assert!(matches!(
        json(&a, "null"),
        Err(CompareError::LimitExceeded(_))
    ));
}
#[test]
fn csv_reordered_headers() {
    assert!(
        csv("id,name\n1,Ömer\n", "name,id\r\nÖmer,1\r\n", &[])
            .unwrap()
            .equivalent()
    );
}
#[test]
fn csv_quotes_multiline_and_escaped_quote() {
    assert!(
        csv(
            "id,note\n1,\"a,\"\"b\"\"\nc\"\n",
            "id,note\r\n1,\"a,\"\"b\"\"\nc\"",
            &[]
        )
        .unwrap()
        .equivalent()
    );
}
#[test]
fn csv_keyed_row_reordering() {
    assert!(
        csv("id,n\n1,a\n2,b", "n,id\nb,2\na,1", &["id"])
            .unwrap()
            .equivalent()
    );
}
#[test]
fn csv_composite_keys() {
    assert!(
        csv("a,b,v\nx,1,A\nx,2,B", "a,b,v\nx,2,B\nx,1,A", &["a", "b"])
            .unwrap()
            .equivalent()
    );
}
#[test]
fn csv_row_changes() {
    let r = csv("id,v\n1,A\n2,B", "id,v\n1,C\n3,D", &["id"]).unwrap();
    assert_eq!(r.rows.len(), 3);
    assert_eq!(r.rows[0].row, CsvRowId::Key(vec!["1".into()]));
    assert_eq!(r.rows[0].columns, vec!["v".to_owned()]);
    assert_eq!(r.rows[0].change, StructuredChange::Modified);
    assert_eq!(r.rows[1].change, StructuredChange::Removed);
    assert_eq!(r.rows[2].change, StructuredChange::Added);
}
#[test]
fn csv_schema_changes() {
    let r = csv("id,a\n1,x", "id,b\n1,y", &["id"]).unwrap();
    assert_eq!(r.added_columns, vec!["b".to_owned()]);
    assert_eq!(r.removed_columns, vec!["a".to_owned()]);
    assert!(r.rows.is_empty());
}
#[test]
fn csv_positional_rows() {
    let r = csv("id,v\n1,a", "id,v\n1,b\n2,c", &[]).unwrap();
    assert_eq!(r.rows[0].row, CsvRowId::Position(0));
    assert_eq!(r.rows[1].change, StructuredChange::Added);
}
#[test]
fn csv_duplicate_and_missing_keys() {
    for (a, keys) in [
        ("id,v\n1,a\n1,b", vec!["id"]),
        ("id,v\n1,a", vec!["missing"]),
        ("id,v\n1,a", vec!["id", "id"]),
    ] {
        assert!(matches!(
            csv(a, "id,v\n2,b", &keys),
            Err(CompareError::InvalidInput(_))
        ));
    }
}
#[test]
fn csv_malformed_inputs() {
    for a in [
        "",
        "id,id\n1,2",
        "id,\n1,2",
        "a,b\n1",
        "a\n\"unclosed",
        "a\n\"x\"z",
        "a\nx\"y",
        "a\n\0",
    ] {
        assert!(
            matches!(csv(a, "a\nx", &[]), Err(CompareError::InvalidInput(_))),
            "{a:?}"
        );
    }
}
#[test]
fn csv_trailing_empty_cell() {
    assert!(csv("a,b\nx,", "a,b\nx,\"\"\n", &[]).unwrap().equivalent());
}
#[test]
fn csv_column_limit() {
    let a = (0..257)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(",");
    assert!(matches!(
        csv(&a, "x", &[]),
        Err(CompareError::LimitExceeded(_))
    ));
}
#[test]
fn structured_utf8_bom_and_invalid_encoding() {
    inputs(b"\xef\xbb\xbfnull", b"null", |a, b| {
        assert!(compare_json_files(a, b, &mut ctx()).unwrap().equivalent())
    });
    inputs(b"\xff", b"null", |a, b| {
        assert!(matches!(
            compare_json_files(a, b, &mut ctx()),
            Err(CompareError::InvalidInput(_))
        ))
    });
}
#[test]
fn structured_input_and_read_limits() {
    let data = vec![b' '; 4 * 1024 * 1024 + 1];
    inputs(&data, b"null", |a, b| {
        assert!(matches!(
            compare_json_files(a, b, &mut ctx()),
            Err(CompareError::LimitExceeded(_))
        ))
    });
    let mut c = CompareContext::new(
        CompareOptions {
            mode: CompareMode::Content,
            limits: CompareLimits::new(100, 100, 7).unwrap(),
        },
        ScanCancellation::new(),
    );
    inputs(b"null", b"null", |a, b| {
        assert!(matches!(
            compare_json_files(a, b, &mut c),
            Err(CompareError::LimitExceeded(_))
        ))
    });
    assert_eq!(c.progress().bytes_read, 0);
}
#[test]
fn structured_entry_and_difference_limits() {
    let mut c = CompareContext::new(
        CompareOptions {
            mode: CompareMode::Content,
            limits: CompareLimits::new(3, 10, 100).unwrap(),
        },
        ScanCancellation::new(),
    );
    inputs(b"[1,2]", b"[]", |a, b| {
        assert!(matches!(
            compare_json_files(a, b, &mut c),
            Err(CompareError::LimitExceeded(_))
        ))
    });
    let mut c = CompareContext::new(
        CompareOptions {
            mode: CompareMode::Content,
            limits: CompareLimits::new(100, 1, 100).unwrap(),
        },
        ScanCancellation::new(),
    );
    inputs(b"[1,2]", b"[3,4]", |a, b| {
        assert!(matches!(
            compare_json_files(a, b, &mut c),
            Err(CompareError::LimitExceeded(_))
        ))
    });
}
#[test]
fn structured_metadata_mode_rejected() {
    let mut c = CompareContext::new(
        CompareOptions {
            mode: CompareMode::Metadata,
            limits: CompareLimits::default(),
        },
        ScanCancellation::new(),
    );
    inputs(b"null", b"null", |a, b| {
        assert!(matches!(
            compare_json_files(a, b, &mut c),
            Err(CompareError::InvalidInput(_))
        ))
    });
}
#[test]
fn structured_cancellation() {
    let cancel = ScanCancellation::new();
    cancel.cancel();
    let mut c = CompareContext::new(CompareOptions::default(), cancel);
    inputs(b"null", b"null", |a, b| {
        assert!(matches!(
            compare_json_files(a, b, &mut c),
            Err(CompareError::Cancelled)
        ))
    });
    assert_eq!(c.progress().bytes_read, 0);
}
#[test]
fn structured_output_amplification_limit() {
    let name = "a".repeat(1024 * 1024);
    let a = format!("{name}\n{}", "x\n".repeat(9));
    let b = format!("{name}\n{}", "y\n".repeat(9));
    assert!(matches!(
        csv(&a, &b, &[]),
        Err(CompareError::LimitExceeded(_))
    ));
}
