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
    assert!(stdout(&output).contains("FileWorks 0.1.0"));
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
