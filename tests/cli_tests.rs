use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        loop {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);

            let path =
                std::env::temp_dir().join(format!("fileworks-cli-{}-{id}", std::process::id()));

            match fs::create_dir(&path) {
                Ok(()) => {
                    let fixture = Self(path);

                    fs::write(fixture.0.join("one.txt"), b"123").unwrap();

                    fs::write(fixture.0.join("two.pdf"), b"12345").unwrap();

                    return fixture;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    continue;
                }
                Err(error) => panic!("{error}"),
            }
        }
    }

    fn scan(&self, args: &[&str]) -> Output {
        binary()
            .arg("scan")
            .arg(&self.0)
            .args(args)
            .output()
            .unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_fileworks"))
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn displays_version() {
    let output = binary().arg("--version").output().unwrap();

    assert!(output.status.success());
    assert_eq!(
        stdout(&output).trim(),
        format!("FileWorks {}", fileworks::VERSION)
    );
}

#[test]
fn displays_help() {
    let output = binary().arg("--help").output().unwrap();

    assert!(output.status.success());
    assert!(stdout(&output).contains("USAGE:"));
    assert!(stdout(&output).contains("--max-depth"));
}

#[test]
fn scans_directory() {
    let fixture = Fixture::new();
    let output = fixture.scan(&[]);

    assert!(output.status.success());
    assert!(stdout(&output).contains("Files: 2"));
    assert!(stdout(&output).contains("Total size: 8 bytes"));
}

#[test]
fn applies_extension_filter() {
    let fixture = Fixture::new();
    let output = fixture.scan(&["--ext", ".pdf"]);

    assert!(output.status.success());
    assert!(stdout(&output).contains("Files: 1"));
    assert!(stdout(&output).contains("Total size: 5 bytes"));
}

#[test]
fn lists_matching_files() {
    let fixture = Fixture::new();
    let output = fixture.scan(&["--ext", "txt", "--list"]);
    let text = stdout(&output);

    assert!(output.status.success());
    assert!(text.contains("one.txt"));
    assert!(!text.contains("two.pdf"));
}

#[test]
fn rejects_invalid_number() {
    let fixture = Fixture::new();
    let output = fixture.scan(&["--max-depth", "abc"]);

    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn rejects_invalid_size_range() {
    let fixture = Fixture::new();

    let output = fixture.scan(&["--min-size", "100", "--max-size", "10"]);

    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn rejects_unknown_option() {
    let fixture = Fixture::new();
    let output = fixture.scan(&["--unknown"]);

    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn rejects_missing_path() {
    let output = binary().arg("scan").output().unwrap();

    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn handles_nonexistent_directory() {
    let fixture = Fixture::new();

    let output = binary()
        .arg("scan")
        .arg(fixture.0.join("missing"))
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn hashes_file_with_default_algorithm() {
    let fixture = Fixture::new();
    let path = fixture.0.join("hash.txt");

    fs::write(&path, b"abc").unwrap();

    let output = binary().arg("hash").arg(&path).output().unwrap();

    assert!(output.status.success());
    assert!(stdout(&output).contains("Algorithm: blake3"));
    assert!(
        stdout(&output)
            .contains("6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85")
    );
}

#[test]
fn hashes_file_with_sha256() {
    let fixture = Fixture::new();
    let path = fixture.0.join("hash.txt");

    fs::write(&path, b"abc").unwrap();

    let output = binary()
        .arg("hash")
        .arg(&path)
        .args(["--algorithm", "sha256"])
        .output()
        .unwrap();

    assert!(output.status.success());
    assert!(stdout(&output).contains("Algorithm: sha256"));
    assert!(
        stdout(&output)
            .contains("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
    );
}

#[test]
fn rejects_unknown_hash_algorithm() {
    let fixture = Fixture::new();

    let output = binary()
        .arg("hash")
        .arg(fixture.0.join("one.txt"))
        .args(["--algorithm", "invalid"])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn rejects_missing_hash_path() {
    let output = binary().arg("hash").output().unwrap();

    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn compares_identical_files_from_cli() {
    let fixture = Fixture::new();
    let copy = fixture.0.join("copy.txt");

    fs::write(&copy, b"123").unwrap();

    let output = binary()
        .arg("compare")
        .arg(fixture.0.join("one.txt"))
        .arg(&copy)
        .output()
        .unwrap();

    assert!(output.status.success());
    assert!(stdout(&output).contains("Result: Identical"));
}

#[test]
fn compares_different_files_from_cli() {
    let fixture = Fixture::new();

    let output = binary()
        .arg("compare")
        .arg(fixture.0.join("one.txt"))
        .arg(fixture.0.join("two.pdf"))
        .output()
        .unwrap();

    assert!(output.status.success());
    assert!(stdout(&output).contains("Result: Different"));
}

#[test]
fn handles_missing_comparison_file() {
    let fixture = Fixture::new();

    let output = binary()
        .arg("compare")
        .arg(fixture.0.join("one.txt"))
        .arg(fixture.0.join("missing.txt"))
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn finds_duplicates_from_cli() {
    let fixture = Fixture::new();

    fs::write(fixture.0.join("copy.txt"), b"123").unwrap();

    let output = binary().arg("duplicates").arg(&fixture.0).output().unwrap();

    assert!(output.status.success());

    let text = stdout(&output);

    assert!(text.contains("Duplicate groups: 1"));
    assert!(text.contains("Redundant paths: 1"));
    assert!(text.contains("Redundant logical size: 3 bytes"));
    assert!(text.contains("one.txt"));
    assert!(text.contains("copy.txt"));

    assert_eq!(fs::read(fixture.0.join("copy.txt")).unwrap(), b"123");
}

#[test]
fn duplicate_command_respects_filters() {
    let fixture = Fixture::new();

    fs::write(fixture.0.join("copy.txt"), b"123").unwrap();
    fs::write(fixture.0.join("copy.pdf"), b"123").unwrap();

    let output = binary()
        .arg("duplicates")
        .arg(&fixture.0)
        .args(["--ext", "txt"])
        .output()
        .unwrap();

    assert!(output.status.success());

    let text = stdout(&output);

    assert!(text.contains("Scanned files: 2"));
    assert!(text.contains("Duplicate groups: 1"));
    assert!(!text.contains("copy.pdf"));
}

#[test]
fn duplicate_command_handles_no_matches() {
    let fixture = Fixture::new();

    let output = binary().arg("duplicates").arg(&fixture.0).output().unwrap();

    assert!(output.status.success());
    assert!(stdout(&output).contains("Duplicate groups: 0"));
}

#[test]
fn duplicate_command_supports_sha256() {
    let fixture = Fixture::new();

    fs::write(fixture.0.join("copy.txt"), b"123").unwrap();

    let output = binary()
        .arg("duplicates")
        .arg(&fixture.0)
        .args(["--algorithm", "sha256"])
        .output()
        .unwrap();

    assert!(output.status.success());
    assert!(stdout(&output).contains("Algorithm: sha256"));
    assert!(stdout(&output).contains("Duplicate groups: 1"));
}

#[test]
fn rejects_unknown_duplicate_option() {
    let fixture = Fixture::new();

    let output = binary()
        .arg("duplicates")
        .arg(&fixture.0)
        .arg("--unknown")
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
}
