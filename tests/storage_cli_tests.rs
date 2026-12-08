use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn storage(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fileworks"))
        .arg("storage")
        .args(args)
        .output()
        .unwrap()
}

fn scan(command: &str, root: &Path, flags: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fileworks"))
        .args(["storage", command])
        .arg(root)
        .args(flags)
        .output()
        .unwrap()
}

fn json(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stderr)))
}

#[test]
fn storage_help_describes_read_only_contract() {
    let output = storage(&["--help"]);
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("storage analyze"));
    assert!(text.contains("No files are moved or deleted"));
}

#[test]
fn invalid_commands_and_arguments_return_usage() {
    for args in [
        vec!["unknown"],
        vec!["analyze"],
        vec!["volumes", "extra"],
        vec!["capacity"],
        vec!["analyze", "--max-entries"],
        vec!["help", "extra"],
    ] {
        assert_eq!(storage(&args).status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn scan_limits_are_validated_before_accessing_files() {
    for flags in [
        vec!["--max-entries", "0"],
        vec!["--max-entries", "100001"],
        vec!["--max-entries", "no"],
        vec!["--max-entries"],
        vec!["--unknown"],
        vec!["--max-entries", "2", "extra"],
    ] {
        assert_eq!(
            scan("analyze", Path::new("missing"), &flags).status.code(),
            Some(2)
        );
    }
}

#[test]
fn missing_directory_returns_processing_error() {
    let dir = tempfile::tempdir().unwrap();
    let output = scan("analyze", &dir.path().join("missing"), &[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
}

#[test]
fn directory_report_preserves_logical_bytes_and_input_files() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.txt");
    fs::write(&file, b"abc").unwrap();
    let output = scan("analyze", dir.path(), &[]);
    assert!(output.status.success());
    let report = json(&output);
    assert_eq!(report["complete"], true);
    assert_eq!(report["file_count"], 1);
    assert_eq!(report["logical_bytes"], "3");
    assert_eq!(fs::read(file).unwrap(), b"abc");
}

#[test]
fn entry_limit_is_reported_as_partial_and_nonzero() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a", "b", "c"] {
        fs::write(dir.path().join(name), b"abc").unwrap();
    }
    let output = scan("analyze", dir.path(), &["--max-entries", "1"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(json(&output)["complete"], false);
}

#[test]
fn treemap_returns_bounded_coordinates() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.txt"), b"abc").unwrap();
    let output = scan("treemap", dir.path(), &[]);
    assert!(output.status.success());
    let report = json(&output);
    assert_eq!(report["logical_bytes"], "3");
    assert_eq!(report["tiles"].as_array().unwrap().len(), 1);
    assert_eq!(
        report["tiles"][0]["rect"],
        serde_json::json!([0.0, 0.0, 1.0, 1.0])
    );
}

#[test]
fn duplicate_report_is_read_only() {
    let dir = tempfile::tempdir().unwrap();
    let contents = vec![42u8; 128 * 1024];
    for name in ["a", "b"] {
        fs::write(dir.path().join(name), &contents).unwrap();
    }
    let output = scan("duplicates", dir.path(), &[]);
    assert!(output.status.success());
    let report = json(&output);
    assert_eq!(report["groups"], 1);
    assert_eq!(report["independent_copies"], 2);
    assert_eq!(report["cleanup_authorization"], false);
    for name in ["a", "b"] {
        assert_eq!(fs::read(dir.path().join(name)).unwrap(), contents);
    }
}

#[test]
fn photos_report_does_not_authorize_cleanup() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.txt"), b"abc").unwrap();
    let output = scan("photos", dir.path(), &[]);
    assert!(output.status.success());
    assert_eq!(json(&output)["photos"], 0);
    assert_eq!(json(&output)["cleanup_authorization"], false);
}

#[test]
fn health_report_uses_private_advisory_schema() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.txt"), b"abc").unwrap();
    let output = scan("health", dir.path(), &[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = json(&output);
    assert_eq!(report["duplicates"]["available"], true);
    assert_eq!(report["privacy"]["includes_file_paths"], false);
    assert_eq!(report["limitations"]["cleanup_authorization"], false);
}

#[test]
fn unsupported_capacity_path_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let output = scan("capacity", &dir.path().join("not-a-volume"), &[]);
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn health_accepts_relative_directory_without_scope_mismatch() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.txt"), b"abc").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_fileworks"))
        .current_dir(dir.path())
        .args(["storage", "health", "."])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert_eq!(json(&output)["duplicates"]["available"], true);
}

#[cfg(unix)]
#[test]
fn symlink_ancestor_is_rejected_before_canonicalization() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("target");
    fs::create_dir_all(target.join("child")).unwrap();
    let alias = dir.path().join("alias");
    std::os::unix::fs::symlink(&target, &alias).unwrap();
    let output = scan("analyze", &alias.join("child"), &[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
}
