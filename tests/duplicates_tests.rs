use fileworks::core::duplicates::{DuplicateReport, find_duplicates};
use fileworks::core::hashing::HashAlgorithm;
use fileworks::core::scanner::ScanOptions;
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

            let path = std::env::temp_dir()
                .join(format!("fileworks-duplicates-{}-{id}", std::process::id()));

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

        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, data).unwrap();

        path
    }

    fn find(&self) -> DuplicateReport {
        find_duplicates(&self.0, &ScanOptions::default(), HashAlgorithm::Blake3).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn handles_empty_directory() {
    let fixture = Fixture::new();
    let report = fixture.find();

    assert!(report.groups.is_empty());
    assert_eq!(report.scanned_files, 0);
    assert_eq!(report.hashed_files, 0);
    assert!(report.errors.is_empty());
}

#[test]
fn skips_hashing_unique_file_sizes() {
    let fixture = Fixture::new();

    fixture.write("a.txt", b"a");
    fixture.write("b.txt", b"bb");
    fixture.write("c.txt", b"ccc");

    let report = fixture.find();

    assert_eq!(report.scanned_files, 3);
    assert_eq!(report.candidate_files, 0);
    assert_eq!(report.hashed_files, 0);
    assert!(report.groups.is_empty());
}

#[test]
fn rejects_same_size_different_content() {
    let fixture = Fixture::new();

    fixture.write("a.txt", b"abc");
    fixture.write("b.txt", b"xyz");

    let report = fixture.find();

    assert_eq!(report.candidate_files, 2);
    assert_eq!(report.hashed_files, 2);
    assert!(report.groups.is_empty());
}

#[test]
fn finds_duplicates_across_directories() {
    let fixture = Fixture::new();

    let first = fixture.write("original.txt", b"hello");
    let second = fixture.write("nested/copy.bin", b"hello");

    let report = fixture.find();

    assert_eq!(report.groups.len(), 1);
    assert_eq!(report.groups[0].paths.len(), 2);
    assert!(report.groups[0].paths.contains(&first));
    assert!(report.groups[0].paths.contains(&second));
    assert!(report.errors.is_empty());

    assert_eq!(fs::read(first).unwrap(), b"hello");
    assert_eq!(fs::read(second).unwrap(), b"hello");
}

#[test]
fn separates_distinct_duplicate_groups() {
    let fixture = Fixture::new();

    fixture.write("a.txt", b"abc");
    fixture.write("b.txt", b"abc");
    fixture.write("c.txt", b"xyz");
    fixture.write("d.txt", b"xyz");

    let report = fixture.find();

    assert_eq!(report.groups.len(), 2);
    assert_eq!(report.hashed_files, 4);
    assert_eq!(report.redundant_files(), 2);
    assert_eq!(report.logical_redundant_bytes(), 6);
}

#[test]
fn finds_empty_file_duplicates() {
    let fixture = Fixture::new();

    fixture.write("empty_a.txt", b"");
    fixture.write("empty_b.txt", b"");

    let report = fixture.find();

    assert_eq!(report.groups.len(), 1);
    assert_eq!(report.redundant_files(), 1);
    assert_eq!(report.logical_redundant_bytes(), 0);
}

#[test]
fn respects_scan_filters() {
    let fixture = Fixture::new();

    fixture.write("a.txt", b"abc");
    fixture.write("b.txt", b"abc");
    fixture.write("c.pdf", b"abc");

    let options = ScanOptions {
        extensions: vec!["txt".into()],
        ..Default::default()
    };

    let report = find_duplicates(&fixture.0, &options, HashAlgorithm::Sha256).unwrap();

    assert_eq!(report.scanned_files, 2);
    assert_eq!(report.filtered_entries, 1);
    assert_eq!(report.groups.len(), 1);
    assert_eq!(report.groups[0].paths.len(), 2);
}

#[test]
fn calculates_redundant_logical_size() {
    let fixture = Fixture::new();

    for index in 0..4 {
        fixture.write(&format!("copy_{index}.bin"), b"1234567890");
    }

    let report = fixture.find();

    assert_eq!(report.groups.len(), 1);
    assert_eq!(report.groups[0].size, 10);
    assert_eq!(report.redundant_files(), 3);
    assert_eq!(report.logical_redundant_bytes(), 30);
}

#[test]
fn rejects_missing_directory() {
    let fixture = Fixture::new();

    let error = find_duplicates(
        fixture.0.join("missing"),
        &ScanOptions::default(),
        HashAlgorithm::Blake3,
    )
    .unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

#[cfg(unix)]
#[test]
fn reports_hard_links_as_matching_paths() {
    let fixture = Fixture::new();
    let original = fixture.write("original.bin", b"abc");

    fs::hard_link(&original, fixture.0.join("linked.bin")).unwrap();

    let report = fixture.find();

    assert_eq!(report.groups.len(), 1);
    assert_eq!(report.groups[0].paths.len(), 2);
    assert_eq!(report.logical_redundant_bytes(), 3);
}
