use super::detection::probe_archive;
use super::gzip_io::{create_gzip, extract_gzip, verify_gzip};
use super::inspection::ArchiveReport;
use super::tar_extract::{extract_tar, verify_tar};
use super::tar_io::create_tar;
use super::zip_extract::{ExtractionResult, extract_zip, verify_zip};
use super::zip_io::{CompressionLevel, create_zip};
use super::{ArchiveFormat, ArchiveLimits};

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[test]
fn streamed_archive_accepts_large_entries_and_respects_caller_budget() {
    let mut budget = super::ArchiveBudget::new(ArchiveLimits::default());
    budget.reserve_entry(1 << 40).unwrap();
    budget.reserve_entry(1 << 40).unwrap();
    assert_eq!(budget.bytes(), 2 << 40);
    let mut small = super::ArchiveBudget::new(ArchiveLimits {
        max_total_bytes: 10,
        ..ArchiveLimits::default()
    });
    small.reserve_entry(8).unwrap();
    assert!(small.reserve_entry(3).is_err());
    assert_eq!(small.bytes(), 8);
}

const FORMATS: [ArchiveFormat; 4] = [
    ArchiveFormat::Zip,
    ArchiveFormat::Tar,
    ArchiveFormat::TarGz,
    ArchiveFormat::Gzip,
];

fn directory_snapshot(path: &Path) -> Vec<OsString> {
    let mut names: Vec<_> = fs::read_dir(path)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();

    names.sort();

    names
}

fn build_archive(root: &Path, format: ArchiveFormat) -> PathBuf {
    let first = root.join("first.txt");
    let second = root.join("second.txt");

    fs::write(&first, b"FILEWORKS_FIRST_PAYLOAD").unwrap();

    fs::write(&second, b"FILEWORKS_SECOND_PAYLOAD").unwrap();

    let archive = root.join(format!("test.{}", format.extension()));

    let limits = ArchiveLimits::default();
    let level = CompressionLevel::Store;

    match format {
        ArchiveFormat::Zip => {
            create_zip(&[first, second], &archive, level, limits).unwrap();
        }

        ArchiveFormat::Tar | ArchiveFormat::TarGz => {
            create_tar(&[first, second], &archive, format, level, limits).unwrap();
        }

        ArchiveFormat::Gzip => {
            create_gzip(&first, &archive, level, limits).unwrap();
        }
    }

    archive
}

fn extract(
    source: &Path,
    destination: &Path,
    format: ArchiveFormat,
    limits: ArchiveLimits,
) -> io::Result<ExtractionResult> {
    match format {
        ArchiveFormat::Zip => extract_zip(source, destination, limits),

        ArchiveFormat::Tar | ArchiveFormat::TarGz => {
            extract_tar(source, destination, format, limits)
        }

        ArchiveFormat::Gzip => extract_gzip(source, destination, limits),
    }
}

fn verify(
    source: &Path,
    format: ArchiveFormat,
    limits: ArchiveLimits,
) -> io::Result<ArchiveReport> {
    match format {
        ArchiveFormat::Zip => verify_zip(source, limits),

        ArchiveFormat::Tar | ArchiveFormat::TarGz => verify_tar(source, format, limits),

        ArchiveFormat::Gzip => verify_gzip(source, limits),
    }
}

fn assert_failed_cleanly(
    root: &Path,
    archive: &Path,
    format: ArchiveFormat,
    limits: ArchiveLimits,
) {
    let destination = root.join("output");

    let before = directory_snapshot(root);
    let original = fs::read(archive).unwrap();

    assert!(extract(archive, &destination, format, limits,).is_err());

    assert!(!destination.exists());

    assert_eq!(
        directory_snapshot(root),
        before,
        "Failed extraction left temporary files"
    );

    assert_eq!(
        fs::read(archive).unwrap(),
        original,
        "Source archive was modified"
    );
}

#[test]
fn zip_late_failure_removes_partial_output() {
    let fixture = tempfile::tempdir().unwrap();

    let archive = build_archive(fixture.path(), ArchiveFormat::Zip);

    let mut bytes = fs::read(&archive).unwrap();

    let payload = b"FILEWORKS_SECOND_PAYLOAD";

    let position = bytes
        .windows(payload.len())
        .position(|window| window == payload)
        .unwrap();

    bytes[position] ^= 0xff;

    fs::write(&archive, bytes).unwrap();

    assert_failed_cleanly(
        fixture.path(),
        &archive,
        ArchiveFormat::Zip,
        ArchiveLimits::default(),
    );
}

#[test]
fn tar_late_failure_removes_partial_output() {
    let fixture = tempfile::tempdir().unwrap();

    let archive = build_archive(fixture.path(), ArchiveFormat::Tar);

    let mut bytes = fs::read(&archive).unwrap();

    bytes.truncate(bytes.len() - 512);

    fs::write(&archive, bytes).unwrap();

    assert_failed_cleanly(
        fixture.path(),
        &archive,
        ArchiveFormat::Tar,
        ArchiveLimits::default(),
    );
}

fn corrupt_gzip_checksum(format: ArchiveFormat) {
    let fixture = tempfile::tempdir().unwrap();

    let archive = build_archive(fixture.path(), format);

    let mut bytes = fs::read(&archive).unwrap();

    let position = bytes.len() - 8;

    bytes[position] ^= 0xff;

    fs::write(&archive, bytes).unwrap();

    assert_failed_cleanly(fixture.path(), &archive, format, ArchiveLimits::default());
}

#[test]
fn tar_gz_late_failure_removes_partial_output() {
    corrupt_gzip_checksum(ArchiveFormat::TarGz);
}

#[test]
fn gzip_late_failure_removes_partial_output() {
    corrupt_gzip_checksum(ArchiveFormat::Gzip);
}

#[test]
fn all_formats_preserve_existing_destination() {
    for format in FORMATS {
        let fixture = tempfile::tempdir().unwrap();
        let archive = build_archive(fixture.path(), format);

        let destination = fixture.path().join("output");

        let existing = if format == ArchiveFormat::Gzip {
            destination.clone()
        } else {
            fs::create_dir(&destination).unwrap();
            destination.join("existing.txt")
        };

        fs::write(&existing, b"ORIGINAL").unwrap();

        let before = directory_snapshot(fixture.path());

        assert!(extract(&archive, &destination, format, ArchiveLimits::default(),).is_err());

        assert_eq!(fs::read(&existing).unwrap(), b"ORIGINAL");

        assert_eq!(directory_snapshot(fixture.path()), before);
    }
}

#[test]
fn all_formats_enforce_zero_entry_limit() {
    let limits = ArchiveLimits {
        max_entries: 0,
        ..ArchiveLimits::default()
    };

    for format in FORMATS {
        let fixture = tempfile::tempdir().unwrap();
        let archive = build_archive(fixture.path(), format);

        assert_failed_cleanly(fixture.path(), &archive, format, limits);

        assert!(verify(&archive, format, limits).is_err());
    }
}

#[test]
fn format_detection_matches_verification() {
    for format in FORMATS {
        let fixture = tempfile::tempdir().unwrap();
        let archive = build_archive(fixture.path(), format);

        let detected = probe_archive(&archive).unwrap();

        let report = verify(&archive, format, ArchiveLimits::default()).unwrap();

        assert_eq!(detected, Some(format));
        assert_eq!(report.format, format);
    }
}

#[test]
fn verification_matches_extraction_result() {
    for format in FORMATS {
        let fixture = tempfile::tempdir().unwrap();
        let archive = build_archive(fixture.path(), format);
        let output = fixture.path().join("output");

        let original = fs::read(&archive).unwrap();

        let report = verify(&archive, format, ArchiveLimits::default()).unwrap();

        let result = extract(&archive, &output, format, ArchiveLimits::default()).unwrap();

        assert_eq!(result.entries, report.entries.len() as u64);

        assert_eq!(result.extracted_bytes, report.total_bytes);

        assert_eq!(fs::read(&archive).unwrap(), original);

        let expected = if format == ArchiveFormat::Gzip {
            output
        } else {
            output.join("first.txt")
        };

        assert_eq!(fs::read(expected).unwrap(), b"FILEWORKS_FIRST_PAYLOAD");
    }
}

#[cfg(unix)]
#[test]
fn rejects_symbolic_link_sources() {
    use std::os::unix::fs::symlink;

    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("source.txt");
    let link = fixture.path().join("link.txt");

    fs::write(&source, b"ORIGINAL").unwrap();
    symlink(&source, &link).unwrap();

    for format in [ArchiveFormat::Zip, ArchiveFormat::Tar, ArchiveFormat::TarGz] {
        let destination = fixture.path().join(format!("test.{}", format.extension()));

        let result = match format {
            ArchiveFormat::Zip => create_zip(
                std::slice::from_ref(&link),
                &destination,
                CompressionLevel::Balanced,
                ArchiveLimits::default(),
            ),

            _ => create_tar(
                std::slice::from_ref(&link),
                &destination,
                format,
                CompressionLevel::Balanced,
                ArchiveLimits::default(),
            ),
        };

        assert!(result.is_err());
        assert!(!destination.exists());
    }

    assert_eq!(fs::read(source).unwrap(), b"ORIGINAL");
}

#[cfg(unix)]
#[test]
fn preserves_dangling_destination_symlinks() {
    use std::os::unix::fs::symlink;

    for format in FORMATS {
        let fixture = tempfile::tempdir().unwrap();
        let archive = build_archive(fixture.path(), format);

        let destination = fixture.path().join("output");
        let target = fixture.path().join("missing-target");

        symlink(&target, &destination).unwrap();

        assert!(extract(&archive, &destination, format, ArchiveLimits::default(),).is_err());

        assert_eq!(fs::read_link(&destination).unwrap(), target);

        assert!(!target.exists());
    }
}

#[cfg(unix)]
#[test]
fn tar_creation_rejects_linked_destination_parent() {
    use std::os::unix::fs::symlink;

    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("source.txt");
    let real = fixture.path().join("real");
    let linked = fixture.path().join("linked");

    fs::write(&source, b"source").unwrap();
    fs::create_dir(&real).unwrap();
    symlink(&real, &linked).unwrap();

    for format in [ArchiveFormat::Tar, ArchiveFormat::TarGz] {
        let destination = linked.join(format!("backup.{}", format.extension()));

        assert!(
            create_tar(
                std::slice::from_ref(&source),
                &destination,
                format,
                CompressionLevel::Store,
                ArchiveLimits::default(),
            )
            .is_err()
        );
    }

    assert_eq!(fs::read_dir(real).unwrap().count(), 0);
    assert_eq!(fs::read(source).unwrap(), b"source");
}

#[test]
fn refuses_to_publish_archives_exceeding_expansion_policy() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("zeros.bin");
    let size = 72 * 1024 * 1024;

    fs::File::create(&source).unwrap().set_len(size).unwrap();

    let before = directory_snapshot(fixture.path());

    let limits = ArchiveLimits::default();
    let level = CompressionLevel::Maximum;

    for format in [
        ArchiveFormat::Zip,
        ArchiveFormat::TarGz,
        ArchiveFormat::Gzip,
    ] {
        let destination = fixture
            .path()
            .join(format!("backup.{}", format.extension()));

        let result = match format {
            ArchiveFormat::Zip => {
                create_zip(std::slice::from_ref(&source), &destination, level, limits)
            }

            ArchiveFormat::TarGz => create_tar(
                std::slice::from_ref(&source),
                &destination,
                format,
                level,
                limits,
            ),

            ArchiveFormat::Gzip => create_gzip(&source, &destination, level, limits),

            ArchiveFormat::Tar => unreachable!(),
        };

        let error = result.unwrap_err();

        assert!(
            error.to_string().contains("expansion"),
            "Unexpected error for {format:?}: {error}"
        );

        assert!(!destination.exists());

        assert_eq!(directory_snapshot(fixture.path()), before);

        assert_eq!(fs::metadata(&source).unwrap().len(), size);
    }
}
