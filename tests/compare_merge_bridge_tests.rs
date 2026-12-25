use fileworks::core::compare_merge::{CompareRequest, MAX_REQUEST_BYTES, run_comparison};
use fileworks::core::storage::ScanCancellation;
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

fn run(value: Value) -> Result<Value, String> {
    let request = CompareRequest::parse(&value.to_string())?;
    let result = run_comparison(request, ScanCancellation::new())?;
    serde_json::from_str(&result).map_err(|e| e.to_string())
}
fn fixture(a: &[u8], b: &[u8]) -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let left = root.join("left");
    let right = root.join("right");
    fs::write(&left, a).unwrap();
    fs::write(&right, b).unwrap();
    (temp, left, right)
}
#[test]
fn file_and_metadata_are_distinguished() {
    let (_temp, a, b) = fixture(b"same", b"same");
    let result = run(json!({"kind":"file","left":a,"right":b})).unwrap();
    assert_eq!(result["result"]["outcome"], "IdenticalContent");
    let meta = run(json!({"kind":"file","left":a,"right":a,"metadata":true})).unwrap();
    assert_eq!(meta["result"]["outcome"], "MetadataMatchUnverified");
    assert_eq!(meta["progress"]["bytes_read"], 0);
}
#[test]
fn binary_reports_ranges() {
    let (_temp, a, b) = fixture(b"abc", b"axc");
    let r = run(json!({"kind":"binary","left":a,"right":b})).unwrap();
    assert_eq!(r["result"]["ranges"][0]["offset"], 1);
}
#[test]
fn text_options_and_unicode() {
    let (_temp, a, b) = fixture("merhaba ç\n".as_bytes(), "merhaba ç \r\n".as_bytes());
    let r = run(json!({"kind":"text","left":a,"right":b,"whitespace":"IgnoreTrailing","ignore_line_endings":true})).unwrap();
    assert_eq!(r["result"]["line_edits"].as_array().unwrap().len(), 0);
}
#[test]
fn json_and_csv_dispatch() {
    let (_temp, a, b) = fixture(b"{\"a\":1}", b"{\"a\":2}");
    let r = run(json!({"kind":"json","left":a,"right":b})).unwrap();
    assert_eq!(r["result"]["differences"][0]["pointer"], "/a");
    fs::write(&a, b"id,value\n1,a\n").unwrap();
    fs::write(&b, b"id,value\n1,b\n").unwrap();
    let r = run(json!({"kind":"csv","left":a,"right":b,"key_columns":["id"]})).unwrap();
    assert_eq!(r["result"]["rows"].as_array().unwrap().len(), 1);
}
#[test]
fn folders_and_renames_dispatch() {
    let temp = tempfile::tempdir().unwrap();
    let a = temp.path().canonicalize().unwrap().join("a");
    let b = a.with_file_name("b");
    fs::create_dir(&a).unwrap();
    fs::create_dir(&b).unwrap();
    fs::write(a.join("old"), b"same").unwrap();
    fs::write(b.join("new"), b"same").unwrap();
    let r = run(json!({"kind":"folder","left":a,"right":b})).unwrap();
    assert_eq!(r["result"]["entries"].as_array().unwrap().len(), 2);
    let r = run(json!({"kind":"rename","left":a,"right":b})).unwrap();
    assert_eq!(r["result"]["matches"].as_array().unwrap().len(), 1);
}
#[test]
fn images_and_map_dispatch() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let a = root.join("a.png");
    let b = root.join("b.png");
    image::RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 0, 255]))
        .save(&a)
        .unwrap();
    image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 0, 0, 255]))
        .save(&b)
        .unwrap();
    let r = run(json!({"kind":"image","left":a,"right":b,"difference_map":true})).unwrap();
    assert_eq!(r["result"]["pixels"]["different_pixels"], 1);
    assert_eq!(
        r["result"]["pixels"]["map"]["rgba"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
}
#[test]
fn unknown_fields_and_write_operations_rejected() {
    assert!(
        CompareRequest::parse(r#"{"kind":"file","left":"a","right":"b","overwrite":true}"#)
            .is_err()
    );
    assert!(CompareRequest::parse(r#"{"kind":"execute","left":"a","right":"b"}"#).is_err());
    assert!(CompareRequest::parse(r#"{"kind":"file","left":"a","left":"b","right":"c"}"#).is_err());
}
#[test]
fn request_and_key_limits() {
    assert!(CompareRequest::parse(&" ".repeat(MAX_REQUEST_BYTES + 1)).is_err());
    let (_temp, a, b) = fixture(b"a", b"b");
    let r = run(json!({"kind":"csv","left":a,"right":b,"key_columns":[""]}));
    assert!(r.is_err());
}
#[test]
fn cancellation_and_invalid_paths() {
    let (_temp, a, b) = fixture(b"a", b"b");
    let cancellation = ScanCancellation::new();
    cancellation.cancel();
    let request = CompareRequest::File {
        left: a,
        right: b,
        metadata: false,
    };
    assert!(
        run_comparison(request, cancellation)
            .unwrap_err()
            .contains("cancelled")
    );
    assert!(run(json!({"kind":"file","left":"relative","right":"relative"})).is_err());
}
fn cli(args: &[&str], cwd: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_fileworks"))
        .current_dir(cwd)
        .arg("compare-studio")
        .args(args)
        .output()
        .unwrap()
}
#[test]
fn cli_relative_paths_and_differences_success() {
    let (temp, a, b) = fixture(b"a", b"b");
    let out = cli(&["file", "left", "right"], temp.path());
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let r: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(r["result"]["outcome"], "Different");
    assert_eq!(fs::read(a).unwrap(), b"a");
    assert_eq!(fs::read(b).unwrap(), b"b");
}
#[test]
fn cli_exit_codes_and_no_mutation() {
    let (temp, _, _) = fixture(b"a", b"b");
    assert_eq!(
        cli(&["file", "left", "missing"], temp.path()).status.code(),
        Some(1)
    );
    assert_eq!(
        cli(&["execute", "left", "right"], temp.path())
            .status
            .code(),
        Some(2)
    );
    assert_eq!(cli(&["file", "left"], temp.path()).status.code(), Some(2));
    assert!(cli(&["--help"], temp.path()).status.success());
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 2);
}

#[test]
fn duplicate_csv_keys_rejected_before_reading_inputs() {
    let (_dir, a, b) = fixture(b"", b"");
    let value = json!({"kind":"csv","left":a,"right":b,"key_columns":["id","id"]});
    let request = CompareRequest::parse(&value.to_string()).unwrap();
    assert!(request.validate().is_err());
}

#[cfg(any(unix, windows))]
#[test]
fn comparison_refuses_redirected_input_ancestors() {
    let (dir, a, _) = fixture(b"abc", b"abc");
    let root = dir.path().canonicalize().unwrap();
    fs::create_dir_all(root.join("real/nested")).unwrap();
    fs::write(root.join("real/nested/file"), b"abc").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("real"), root.join("alias")).unwrap();
    #[cfg(windows)]
    assert!(
        Command::new("cmd.exe")
            .current_dir(&root)
            .args(["/D", "/C", "mklink", "/J", "alias", "real"])
            .status()
            .unwrap()
            .success()
    );
    for kind in ["file", "binary", "text"] {
        assert!(run(json!({"kind":kind,"left":a,"right":root.join("alias/nested/file")})).is_err());
    }
    for kind in ["folder", "rename"] {
        assert!(run(json!({"kind":kind,"left":root.join("real/nested"),"right":root.join("alias/nested")})).is_err());
    }
}
