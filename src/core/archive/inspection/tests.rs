use super::*;

use crate::core::archive::ArchiveLimits;
use crate::core::archive::zip_extract::{inspect_zip, verify_zip};

use std::fs;
use std::io::Write;
use std::path::Path;

use zip::CompressionMethod;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let mut writer = ZipWriter::new(fs::File::create(path).unwrap());

    for (name, content) in entries {
        writer
            .start_file(
                *name,
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
            )
            .unwrap();

        writer.write_all(content).unwrap();
    }

    writer.finish().unwrap();
}

#[test]
fn reports_zip_metadata() {
    let fixture = tempfile::tempdir().unwrap();
    let archive = fixture.path().join("test.zip");

    make_zip(
        &archive,
        &[("document.txt", b"Fileonaut"), ("nested/data.txt", b"123")],
    );

    let report = inspect_zip(&archive, ArchiveLimits::default()).unwrap();

    assert_eq!(report.format, ArchiveFormat::Zip);
    assert_eq!(report.file_count(), 2);
    assert_eq!(report.total_bytes, 12);

    assert_eq!(report.integrity, IntegrityStatus::NotChecked);

    assert_eq!(report.entries[0].compressed_bytes, Some(9));

    assert!(report.entries[0].crc32.is_some());
}

#[test]
fn verifies_zip_without_creating_files() {
    let fixture = tempfile::tempdir().unwrap();
    let archive = fixture.path().join("test.zip");

    make_zip(&archive, &[("nested/file.txt", b"Fileonaut")]);

    let before = fs::read(&archive).unwrap();

    let report = verify_zip(&archive, ArchiveLimits::default()).unwrap();

    assert_eq!(report.integrity, IntegrityStatus::ChecksumVerified);

    assert_eq!(fs::read(&archive).unwrap(), before);

    assert_eq!(fs::read_dir(fixture.path()).unwrap().count(), 1);
}

#[test]
fn detects_corrupted_content_during_verification() {
    let fixture = tempfile::tempdir().unwrap();
    let archive = fixture.path().join("test.zip");

    let payload = b"FILEWORKS_INSPECTOR_CRC_TEST";

    make_zip(&archive, &[("data.txt", payload)]);

    let mut bytes = fs::read(&archive).unwrap();

    let index = bytes
        .windows(payload.len())
        .position(|window| window == payload)
        .unwrap();

    bytes[index] ^= 0xff;

    fs::write(&archive, bytes).unwrap();

    assert!(verify_zip(&archive, ArchiveLimits::default(),).is_err());
}

#[test]
fn rejects_unsafe_paths_during_inspection() {
    let fixture = tempfile::tempdir().unwrap();
    let archive = fixture.path().join("test.zip");

    make_zip(&archive, &[("File.txt", b"first"), ("file.txt", b"second")]);

    assert!(inspect_zip(&archive, ArchiveLimits::default(),).is_err());
}

#[test]
fn rejects_declared_size_limit_during_inspection() {
    let fixture = tempfile::tempdir().unwrap();
    let archive = fixture.path().join("test.zip");

    make_zip(&archive, &[("file.txt", b"123456789")]);

    let limits = ArchiveLimits {
        max_entries: 1,
        max_file_bytes: 5,
        max_total_bytes: 5,
    };

    assert!(inspect_zip(&archive, limits).is_err());
}

#[test]
fn rejects_parent_case_collision() {
    let mut index = PathIndex::default();

    index.register("Folder/a.txt", false, 10).unwrap();

    assert!(index.register("folder/b.txt", false, 10).is_err());
}

#[test]
fn allows_explicit_directory_after_implicit_directory() {
    let mut index = PathIndex::default();

    index.register("folder/file.txt", false, 10).unwrap();

    assert!(index.register("folder/", true, 10).is_ok());

    assert!(index.register("folder/", true, 10).is_err());
}

#[test]
fn rejects_file_directory_conflicts() {
    for reverse in [false, true] {
        let mut index = PathIndex::default();

        if reverse {
            index.register("folder/a.txt", false, 10).unwrap();

            assert!(index.register("folder", false, 10).is_err());
        } else {
            index.register("folder", false, 10).unwrap();

            assert!(index.register("folder/a.txt", false, 10).is_err());
        }
    }
}

#[test]
fn enforces_implicit_directory_limit() {
    let mut index = PathIndex::default();

    assert!(index.register("a/b/c/file.txt", false, 2).is_err());
}

#[test]
fn calculates_archive_space_savings() {
    let report = ArchiveReport {
        format: ArchiveFormat::Zip,
        archive_bytes: 250,
        total_bytes: 1000,
        entries: Vec::new(),
        integrity: IntegrityStatus::NotChecked,
    };

    assert_eq!(report.space_saved_percent(), Some(75.0));

    let empty = ArchiveReport {
        total_bytes: 0,
        ..report
    };

    assert_eq!(empty.space_saved_percent(), None);
}

#[test]
fn rejects_excessive_zip_expansion() {
    let fixture = tempfile::tempdir().unwrap();

    let archive = fixture.path().join("ratio-test.zip");

    let mut writer = ZipWriter::new(fs::File::create(&archive).unwrap());

    writer
        .start_file(
            "data.bin",
            SimpleFileOptions::default()
                .compression_method(CompressionMethod::Deflated)
                .compression_level(Some(6)),
        )
        .unwrap();

    let chunk = vec![0_u8; 1024 * 1024];

    for _ in 0..65 {
        writer.write_all(&chunk).unwrap();
    }

    writer.finish().unwrap();

    assert!(fs::metadata(&archive).unwrap().len() < 128 * 1024);

    assert!(inspect_zip(&archive, ArchiveLimits::default(),).is_err());

    assert_eq!(fs::read_dir(fixture.path()).unwrap().count(), 1);
}
