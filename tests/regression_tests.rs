use fileworks::core::comparison::{ComparisonResult, compare_files};
use fileworks::core::duplicates::find_duplicates;
use fileworks::core::hashing::{BUFFER_SIZE, HashAlgorithm, hash_file, hash_reader};
use fileworks::core::scanner::ScanOptions;
use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        loop {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("fileworks-regression-{}-{id}", std::process::id()));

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
fn retries_interrupted_reads() {
    struct InterruptedReader {
        interrupted: bool,
        data: &'static [u8],
    }

    impl Read for InterruptedReader {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if !self.interrupted {
                self.interrupted = true;
                return Err(io::ErrorKind::Interrupted.into());
            }

            self.data.read(buffer)
        }
    }

    for algorithm in [HashAlgorithm::Sha256, HashAlgorithm::Blake3] {
        let reader = InterruptedReader {
            interrupted: false,
            data: b"abc",
        };

        assert_eq!(
            hash_reader(reader, algorithm).unwrap(),
            hash_reader(&b"abc"[..], algorithm).unwrap()
        );
    }
}

#[test]
fn supports_short_reads() {
    struct ShortReader<'a>(&'a [u8]);

    impl Read for ShortReader<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let count = buffer.len().min(3);
            self.0.read(&mut buffer[..count])
        }
    }

    let data = b"FileWorks regression test";

    for algorithm in [HashAlgorithm::Sha256, HashAlgorithm::Blake3] {
        assert_eq!(
            hash_reader(ShortReader(data), algorithm).unwrap(),
            hash_reader(&data[..], algorithm).unwrap()
        );
    }
}

#[test]
fn handles_unicode_paths() {
    let fixture = Fixture::new();

    let first = fixture.write("Ölçüm dosyası.txt", b"abc");
    let second = fixture.write("Überprüfung.bin", b"abc");

    assert_eq!(
        compare_files(&first, &second).unwrap(),
        ComparisonResult::Identical
    );

    assert_eq!(
        hash_file(first, HashAlgorithm::Blake3).unwrap(),
        hash_file(second, HashAlgorithm::Blake3).unwrap()
    );
}

#[test]
fn detects_difference_after_buffer_boundary() {
    let fixture = Fixture::new();

    let mut data = vec![0u8; BUFFER_SIZE * 2 + 1];

    let first = fixture.write("first.bin", &data);

    data[BUFFER_SIZE] = 1;

    let second = fixture.write("second.bin", &data);

    assert_eq!(
        compare_files(first, second).unwrap(),
        ComparisonResult::Different
    );
}

#[test]
fn duplicate_search_preserves_all_files() {
    let fixture = Fixture::new();

    let first = fixture.write("first.bin", b"abc");
    let second = fixture.write("second.bin", b"abc");
    let third = fixture.write("third.bin", b"xyz");

    let report =
        find_duplicates(&fixture.0, &ScanOptions::default(), HashAlgorithm::Blake3).unwrap();

    assert_eq!(report.groups.len(), 1);
    assert!(report.errors.is_empty());

    assert_eq!(fs::read(first).unwrap(), b"abc");
    assert_eq!(fs::read(second).unwrap(), b"abc");
    assert_eq!(fs::read(third).unwrap(), b"xyz");

    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 3);
}
