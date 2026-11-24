use fileworks::core::comparison::{ComparisonResult, compare_files};
use fileworks::core::hashing::BUFFER_SIZE;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        loop {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);

            let path =
                std::env::temp_dir().join(format!("fileworks-compare-{}-{id}", std::process::id()));

            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    continue;
                }
                Err(error) => panic!("{error}"),
            }
        }
    }

    fn write(&self, name: &str, data: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, data).unwrap();
        path
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn compares_identical_files_with_different_names() {
    let fixture = Fixture::new();
    let first = fixture.write("original.txt", b"hello");
    let second = fixture.write("copy.bin", b"hello");

    assert_eq!(
        compare_files(&first, &second).unwrap(),
        ComparisonResult::Identical
    );

    assert_eq!(fs::read(first).unwrap(), b"hello");
    assert_eq!(fs::read(second).unwrap(), b"hello");
}

#[test]
fn detects_different_file_sizes() {
    let fixture = Fixture::new();
    let first = fixture.write("a.txt", b"abc");
    let second = fixture.write("b.txt", b"abcd");

    assert_eq!(
        compare_files(first, second).unwrap(),
        ComparisonResult::Different
    );
}

#[test]
fn detects_different_content_with_same_size() {
    let fixture = Fixture::new();
    let first = fixture.write("a.txt", b"abc");
    let second = fixture.write("b.txt", b"xyz");

    assert_eq!(
        compare_files(first, second).unwrap(),
        ComparisonResult::Different
    );
}

#[test]
fn compares_empty_files() {
    let fixture = Fixture::new();
    let first = fixture.write("a.txt", b"");
    let second = fixture.write("b.txt", b"");

    assert_eq!(
        compare_files(first, second).unwrap(),
        ComparisonResult::Identical
    );
}

#[test]
fn compares_multiple_chunks() {
    let fixture = Fixture::new();
    let mut data = vec![42u8; BUFFER_SIZE * 3 + 17];

    let first = fixture.write("a.bin", &data);
    let second = fixture.write("b.bin", &data);

    assert_eq!(
        compare_files(&first, &second).unwrap(),
        ComparisonResult::Identical
    );

    let last = data.len() - 1;
    data[last] = 99;

    fs::write(&second, &data).unwrap();

    assert_eq!(
        compare_files(first, second).unwrap(),
        ComparisonResult::Different
    );
}

#[test]
fn compares_file_with_itself() {
    let fixture = Fixture::new();
    let path = fixture.write("a.txt", b"abc");

    assert_eq!(
        compare_files(&path, &path).unwrap(),
        ComparisonResult::Identical
    );
}

#[test]
fn rejects_missing_file() {
    let fixture = Fixture::new();
    let first = fixture.write("a.txt", b"abc");

    let error = compare_files(first, fixture.0.join("missing.txt")).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

#[test]
fn rejects_directory() {
    let fixture = Fixture::new();
    let first = fixture.write("a.txt", b"abc");

    let error = compare_files(first, &fixture.0).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
}

#[cfg(unix)]
#[test]
fn rejects_symbolic_links() {
    use std::os::unix::fs::symlink;

    let fixture = Fixture::new();
    let first = fixture.write("a.txt", b"abc");
    let link = fixture.0.join("link.txt");

    symlink(&first, &link).unwrap();

    assert!(compare_files(&first, &link).is_err());
}
