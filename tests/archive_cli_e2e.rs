use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BINARY: &str = env!("CARGO_BIN_EXE_fileworks");

fn call(args: &[&str]) -> Output {
    Command::new(BINARY)
        .args(args)
        .output()
        .expect("Failed to execute FileWorks")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn assert_code(output: &Output, expected: i32) {
    assert_eq!(
        output.status.code(),
        Some(expected),
        "stdout: {}\nstderr: {}",
        stdout(output),
        stderr(output),
    );
}

fn path_arg(path: &Path) -> &str {
    path.to_str().expect("Invalid test path")
}

fn make_archive(root: &Path, name: &str, payload: &[u8]) -> PathBuf {
    let directory = root.join(name);

    fs::create_dir(&directory).unwrap();

    let source = directory.join("data.txt");
    let archive = directory.join("archive.zip");

    fs::write(&source, payload).unwrap();

    let output = call(&[
        "archive",
        "create",
        "zip",
        "balanced",
        path_arg(&archive),
        path_arg(&source),
    ]);

    assert_code(&output, 0);

    archive
}

#[test]
fn archive_help_is_accessible_from_binary() {
    let output = call(&["archive", "help"]);

    assert_code(&output, 0);

    let text = stdout(&output);

    for command in [
        "create",
        "extract",
        "inspect",
        "verify",
        "hash",
        "diff",
        "deep-diff",
        "manifest-create",
        "manifest-verify",
        "xray",
        "simulate",
        "advise",
    ] {
        assert!(
            text.contains(&format!("archive {command}")),
            "Missing command: {command}"
        );
    }

    assert!(output.stderr.is_empty());
}

#[test]
fn invalid_arguments_return_usage_exit_code() {
    for args in [
        &["archive", "unknown"][..],
        &["archive", "create"][..],
        &["archive", "extract"][..],
        &["archive", "manifest-verify"][..],
        &["archive", "advise", "unknown", "file.txt"][..],
    ] {
        let output = call(args);

        assert_code(&output, 2);
        assert!(stderr(&output).contains("Archive error:"));
    }
}

#[test]
fn invalid_archive_returns_failure_exit_code() {
    let fixture = tempfile::tempdir().unwrap();

    let archive = fixture.path().join("invalid.zip");

    fs::write(&archive, b"Invalid archive").unwrap();

    let output = call(&["archive", "inspect", path_arg(&archive)]);

    assert_code(&output, 1);
    assert!(stderr(&output).contains("Archive error:"));
}

#[test]
fn binary_supports_all_archive_format_roundtrips() {
    for (format, level) in [
        ("zip", "balanced"),
        ("tar", "store"),
        ("tar.gz", "balanced"),
        ("gz", "balanced"),
    ] {
        let fixture = tempfile::tempdir().unwrap();

        let source = fixture.path().join("source.txt");

        let archive = fixture.path().join(format!("source.txt.{format}"));

        let destination = fixture.path().join("output");

        fs::write(&source, b"abc").unwrap();

        let output = call(&[
            "archive",
            "create",
            format,
            level,
            path_arg(&archive),
            path_arg(&source),
        ]);

        assert_code(&output, 0);
        assert!(archive.exists());

        for command in ["inspect", "verify", "hash"] {
            let output = call(&["archive", command, path_arg(&archive)]);

            assert_code(&output, 0);

            if command == "hash" {
                assert!(stdout(&output).contains(
                    "ba7816bf8f01cfea414140de5dae2223\
                     b00361a396177a9cb410ff61f20015ad"
                ));
            }
        }

        let output = call(&[
            "archive",
            "extract",
            path_arg(&archive),
            path_arg(&destination),
        ]);

        assert_code(&output, 0);

        let extracted = if format == "gz" {
            destination
        } else {
            destination.join("source.txt")
        };

        assert_eq!(fs::read(extracted).unwrap(), b"abc");

        assert_eq!(fs::read(source).unwrap(), b"abc");
    }
}

#[test]
fn archive_diff_returns_real_difference_exit_code() {
    let fixture = tempfile::tempdir().unwrap();

    let left = make_archive(fixture.path(), "left", b"abc");

    let right = make_archive(fixture.path(), "right", b"xyz");

    for command in ["diff", "deep-diff"] {
        let output = call(&["archive", command, path_arg(&left), path_arg(&right)]);

        assert_code(&output, 3);
        assert!(stdout(&output).contains("Changed: 1"));
        assert!(output.stderr.is_empty());

        let output = call(&["archive", command, path_arg(&left), path_arg(&left)]);

        assert_code(&output, 0);
    }
}

#[test]
fn manifest_verification_returns_correct_exit_codes() {
    let fixture = tempfile::tempdir().unwrap();

    let original = make_archive(fixture.path(), "original", b"abc");

    let modified = make_archive(fixture.path(), "modified", b"xyz");

    let manifest = original.with_file_name("archive.zip.fwmanifest.json");

    let output = call(&["archive", "manifest-create", path_arg(&original)]);

    assert_code(&output, 0);
    assert!(manifest.exists());

    let output = call(&[
        "archive",
        "manifest-verify",
        path_arg(&original),
        path_arg(&manifest),
    ]);

    assert_code(&output, 0);

    assert!(stdout(&output).contains("Integrity: VERIFIED"));

    let output = call(&[
        "archive",
        "manifest-verify",
        path_arg(&modified),
        path_arg(&manifest),
    ]);

    assert_code(&output, 3);
    assert!(stdout(&output).contains("Modified: 1"));
}

#[test]
fn advanced_read_only_commands_preserve_files() {
    let fixture = tempfile::tempdir().unwrap();

    let archive = make_archive(fixture.path(), "original", b"FileWorks");

    let original = fs::read(&archive).unwrap();

    let destination = fixture.path().join("output");

    let output = call(&["archive", "xray", path_arg(&archive), "--verify"]);

    assert_code(&output, 0);

    assert!(stdout(&output).contains("ChecksumVerified"));

    let output = call(&[
        "archive",
        "simulate",
        path_arg(&archive),
        path_arg(&destination),
    ]);

    assert!(matches!(output.status.code(), Some(0 | 1)));

    assert!(stdout(&output).contains("Required bytes: 9"));

    assert!(!destination.exists());

    let output = call(&["archive", "advise", "compatibility", path_arg(&archive)]);

    assert_code(&output, 0);

    assert!(stdout(&output).contains("Compression advice"));

    assert_eq!(fs::read(&archive).unwrap(), original);
}

#[test]
fn legacy_hash_command_remains_accessible() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("source.txt");

    fs::write(&source, b"abc").unwrap();

    let output = call(&["hash", path_arg(&source)]);

    assert_code(&output, 0);

    assert!(!output.stdout.is_empty());
    assert_eq!(fs::read(source).unwrap(), b"abc");
}
