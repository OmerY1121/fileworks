use super::*;

use crate::core::archive::gzip_io::create_gzip;
use crate::core::archive::inspection::IntegrityStatus;
use crate::core::archive::tar_io::create_tar;
use crate::core::archive::zip_io::{CompressionLevel, create_zip};

use std::io::Write;

fn fixture(format: ArchiveFormat) -> (tempfile::TempDir, PathBuf) {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("source.txt");

    let archive = fixture
        .path()
        .join(format!("source.txt.{}", format.extension()));

    fs::write(&source, b"FileWorks").unwrap();

    let limits = ArchiveLimits::default();
    let level = CompressionLevel::Store;

    match format {
        ArchiveFormat::Zip => {
            create_zip(&[source], &archive, level, limits).unwrap();
        }

        ArchiveFormat::Tar | ArchiveFormat::TarGz => {
            create_tar(&[source], &archive, format, level, limits).unwrap();
        }

        ArchiveFormat::Gzip => {
            create_gzip(&source, &archive, level, limits).unwrap();
        }
    }

    (fixture, archive)
}

#[test]
fn simulates_all_supported_formats_without_writing() {
    for format in [
        ArchiveFormat::Zip,
        ArchiveFormat::Tar,
        ArchiveFormat::TarGz,
        ArchiveFormat::Gzip,
    ] {
        let (fixture, archive) = fixture(format);

        let destination = fixture.path().join("output");

        let original = fs::read(&archive).unwrap();

        let report = simulate_extraction(&archive, &destination, ArchiveLimits::default()).unwrap();

        assert_eq!(report.archive.format, format);
        assert_eq!(report.planned_files, 1);

        assert_eq!(
            report.planned_directories,
            usize::from(format != ArchiveFormat::Gzip)
        );

        assert_eq!(report.space.required_bytes, 9);

        assert_eq!(report.destination_status, DestinationStatus::Available);

        assert_eq!(report.can_attempt_extraction(), report.space.sufficient());

        assert!(!destination.exists());

        assert_eq!(fs::read(&archive).unwrap(), original);

        assert_eq!(fs::read_dir(fixture.path()).unwrap().count(), 2);
    }
}

#[test]
fn counts_implicit_directories_and_extraction_root() {
    let fixture = tempfile::tempdir().unwrap();

    let archive = fixture.path().join("nested.zip");
    let destination = fixture.path().join("output");

    let mut writer = zip::ZipWriter::new(fs::File::create(&archive).unwrap());

    for name in [
        "documents/reports/a.txt",
        "documents/reports/b.txt",
        "photos/c.txt",
    ] {
        writer
            .start_file(
                name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();

        writer.write_all(b"data").unwrap();
    }

    writer.finish().unwrap();

    let report = simulate_extraction(&archive, &destination, ArchiveLimits::default()).unwrap();

    assert_eq!(report.planned_files, 3);
    assert_eq!(report.planned_directories, 4);
    assert_eq!(report.space.required_bytes, 12);

    assert!(!destination.exists());
}

#[test]
fn blocks_existing_files_and_directories() {
    let (fixture, archive) = fixture(ArchiveFormat::Zip);

    let file = fixture.path().join("existing.txt");
    let directory = fixture.path().join("existing");

    fs::write(&file, b"ORIGINAL").unwrap();
    fs::create_dir(&directory).unwrap();

    for (destination, expected) in [
        (&file, DestinationStatus::ExistingFile),
        (&directory, DestinationStatus::ExistingDirectory),
    ] {
        let report = simulate_extraction(&archive, destination, ArchiveLimits::default()).unwrap();

        assert_eq!(report.destination_status, expected);

        assert!(!report.can_attempt_extraction());
    }

    assert_eq!(fs::read(file).unwrap(), b"ORIGINAL");

    assert_eq!(fs::read_dir(directory).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn blocks_dangling_destination_links() {
    use std::os::unix::fs::symlink;

    let (fixture, archive) = fixture(ArchiveFormat::Zip);

    let destination = fixture.path().join("output");
    let target = fixture.path().join("missing");

    symlink(&target, &destination).unwrap();

    let report = simulate_extraction(&archive, &destination, ArchiveLimits::default()).unwrap();

    assert_eq!(report.destination_status, DestinationStatus::ExistingLink);

    assert!(!report.can_attempt_extraction());
    assert_eq!(fs::read_link(destination).unwrap(), target);
    assert!(!target.exists());
}

#[test]
fn calculates_disk_space_boundaries() {
    let mut estimate = SpaceEstimate {
        required_bytes: 100,
        available_bytes: RESERVED_BYTES + 100,
        reserved_bytes: RESERVED_BYTES,
    };

    assert!(estimate.sufficient());
    assert_eq!(estimate.missing_bytes(), 0);

    estimate.required_bytes = 101;

    assert!(!estimate.sufficient());
    assert_eq!(estimate.missing_bytes(), 1);
}

#[test]
fn rejects_space_below_reserved_capacity() {
    let estimate = SpaceEstimate {
        required_bytes: 0,
        available_bytes: RESERVED_BYTES - 1,
        reserved_bytes: RESERVED_BYTES,
    };

    assert!(!estimate.sufficient());
    assert_eq!(estimate.usable_bytes(), 0);
    assert_eq!(estimate.missing_bytes(), 1);
}

#[test]
fn reports_format_mismatch_and_unchecked_integrity() {
    let (fixture, archive) = fixture(ArchiveFormat::Zip);

    let renamed = fixture.path().join("renamed.tar");

    fs::rename(archive, &renamed).unwrap();

    let report = simulate_extraction(
        &renamed,
        &fixture.path().join("output"),
        ArchiveLimits::default(),
    )
    .unwrap();

    assert!(report.detection.mismatch());

    assert_eq!(report.archive.format, ArchiveFormat::Zip);

    assert_eq!(report.archive.integrity, IntegrityStatus::NotChecked);
}

#[test]
fn rejects_invalid_archive_without_creating_output() {
    let fixture = tempfile::tempdir().unwrap();

    let archive = fixture.path().join("invalid.zip");
    let destination = fixture.path().join("output");

    fs::write(&archive, b"Invalid archive").unwrap();

    assert!(simulate_extraction(&archive, &destination, ArchiveLimits::default(),).is_err());

    assert!(!destination.exists());
}

#[test]
fn does_not_create_missing_destination_parents() {
    let (fixture, archive) = fixture(ArchiveFormat::Zip);

    let parent = fixture.path().join("missing");

    assert!(
        simulate_extraction(&archive, &parent.join("output"), ArchiveLimits::default(),).is_err()
    );

    assert!(!parent.exists());
}
