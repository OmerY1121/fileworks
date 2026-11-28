use super::*;

#[test]
fn detects_archive_formats() {
    for (name, expected) in [
        ("test.zip", ArchiveFormat::Zip),
        ("test.tar", ArchiveFormat::Tar),
        ("test.tar.gz", ArchiveFormat::TarGz),
        ("test.tgz", ArchiveFormat::TarGz),
        ("test.gz", ArchiveFormat::Gzip),
        ("TEST.ZIP", ArchiveFormat::Zip),
    ] {
        assert_eq!(ArchiveFormat::detect(Path::new(name)), Some(expected));
    }
}

#[test]
fn rejects_unknown_format() {
    assert_eq!(ArchiveFormat::detect(Path::new("document.pdf")), None);
}

#[test]
fn returns_correct_extensions() {
    assert_eq!(ArchiveFormat::Zip.extension(), "zip");
    assert_eq!(ArchiveFormat::Tar.extension(), "tar");
    assert_eq!(ArchiveFormat::TarGz.extension(), "tar.gz");
    assert_eq!(ArchiveFormat::Gzip.extension(), "gz");
}

#[test]
fn accepts_normal_paths() {
    let result = validate_entry_path("documents/report.pdf", false).unwrap();

    assert_eq!(result, PathBuf::from("documents").join("report.pdf"));
}

#[test]
fn accepts_unicode_paths() {
    assert!(validate_entry_path("Belgeler/Türkçe.pdf", false).is_ok());
}

#[test]
fn accepts_directory_entries() {
    assert_eq!(
        validate_entry_path("documents/", true).unwrap(),
        PathBuf::from("documents")
    );
}

#[test]
fn rejects_path_traversal() {
    for name in [
        "../secret.txt",
        "folder/../../secret.txt",
        "/absolute.txt",
        "C:/Windows/test.txt",
        "folder/../test.txt",
        "folder/./test.txt",
        "folder//test.txt",
    ] {
        assert!(validate_entry_path(name, false).is_err(), "{name}");
    }
}

#[test]
fn rejects_windows_device_names() {
    for name in [
        "CON",
        "nul.txt",
        "AUX.pdf",
        "COM1.txt",
        "LPT9.log",
        "CONIN$",
        "CONOUT$",
        "COM¹.txt",
        "folder/PRN.txt",
        "CON .txt",
    ] {
        assert!(validate_entry_path(name, false).is_err());
    }
}

#[test]
fn rejects_invalid_filename_characters() {
    for name in [
        "file?.txt",
        "file*.txt",
        "file.txt:stream",
        "folder\\file.txt",
        "file\0.txt",
        "file|name.txt",
        "file.txt ",
        "file.txt.",
    ] {
        assert!(validate_entry_path(name, false).is_err());
    }
}

#[test]
fn rejects_invalid_path_lengths() {
    assert!(validate_entry_path("", false).is_err());
    assert!(validate_entry_path(&"a".repeat(256), false).is_err());
    assert!(validate_entry_path(&"a".repeat(4097), false).is_err());
}

fn small_budget() -> ArchiveBudget {
    ArchiveBudget::new(ArchiveLimits {
        max_entries: 3,
        max_file_bytes: 100,
        max_total_bytes: 200,
    })
}

#[test]
fn tracks_archive_usage() {
    let mut budget = small_budget();

    budget.reserve_entry(50).unwrap();
    budget.reserve_entry(75).unwrap();

    assert_eq!(budget.entries(), 2);
    assert_eq!(budget.bytes(), 125);
}

#[test]
fn rejects_oversized_entry() {
    let mut budget = small_budget();

    assert!(budget.reserve_entry(101).is_err());
    assert_eq!(budget.entries(), 0);
    assert_eq!(budget.bytes(), 0);
}

#[test]
fn rejects_excessive_total_size() {
    let mut budget = small_budget();

    budget.reserve_entry(100).unwrap();
    budget.reserve_entry(100).unwrap();

    assert!(budget.reserve_entry(1).is_err());
    assert_eq!(budget.bytes(), 200);
    assert_eq!(budget.entries(), 2);
}

#[test]
fn rejects_excessive_entry_count() {
    let mut budget = small_budget();

    for _ in 0..3 {
        budget.reserve_entry(0).unwrap();
    }

    assert!(budget.reserve_entry(0).is_err());
    assert_eq!(budget.entries(), 3);
}

#[test]
fn rejects_integer_overflow() {
    let mut budget = ArchiveBudget::new(ArchiveLimits {
        max_entries: u64::MAX,
        max_file_bytes: u64::MAX,
        max_total_bytes: u64::MAX,
    });

    budget.reserve_entry(u64::MAX).unwrap();

    assert!(budget.reserve_entry(1).is_err());
    assert_eq!(budget.bytes(), u64::MAX);
}
