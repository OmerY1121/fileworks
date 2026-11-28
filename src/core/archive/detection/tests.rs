use super::*;

use crate::core::archive::ArchiveLimits;
use crate::core::archive::gzip_io::create_gzip;
use crate::core::archive::tar_io::create_tar;
use crate::core::archive::zip_io::{CompressionLevel, create_zip};

use std::fs;
use std::path::PathBuf;

fn fixture(data: &[u8]) -> (tempfile::TempDir, PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("source.txt");

    fs::write(&source, data).unwrap();

    (directory, source)
}

#[test]
fn detects_renamed_zip_archive() {
    let (dir, source) = fixture(b"FileWorks");
    let archive = dir.path().join("archive.tar");

    create_zip(
        &[source],
        &archive,
        CompressionLevel::Balanced,
        ArchiveLimits::default(),
    )
    .unwrap();

    let result = detect_archive(&archive).unwrap();

    assert_eq!(result.extension, Some(ArchiveFormat::Tar));

    assert_eq!(result.content, Some(ArchiveFormat::Zip));

    assert!(result.mismatch());
}

#[test]
fn detects_empty_zip_archive() {
    let (dir, _) = fixture(b"");
    let archive = dir.path().join("empty.zip");

    let writer = zip::ZipWriter::new(fs::File::create(&archive).unwrap());

    writer.finish().unwrap();

    assert_eq!(probe_archive(&archive).unwrap(), Some(ArchiveFormat::Zip));
}

#[test]
fn detects_tar_and_tar_gz_by_content() {
    for format in [ArchiveFormat::Tar, ArchiveFormat::TarGz] {
        let (dir, source) = fixture(b"FileWorks");
        let archive = dir.path().join("unknown.bin");

        create_tar(
            &[source],
            &archive,
            format,
            CompressionLevel::Balanced,
            ArchiveLimits::default(),
        )
        .unwrap();

        let result = detect_archive(&archive).unwrap();

        assert_eq!(result.extension, None);
        assert_eq!(result.content, Some(format));
        assert!(!result.mismatch());
    }
}

#[test]
fn detects_regular_gzip() {
    let (dir, source) = fixture(b"FileWorks");
    let archive = dir.path().join("archive.gz");

    create_gzip(
        &source,
        &archive,
        CompressionLevel::Balanced,
        ArchiveLimits::default(),
    )
    .unwrap();

    let result = detect_archive(&archive).unwrap();

    assert_eq!(result.content, Some(ArchiveFormat::Gzip));

    assert!(!result.mismatch());
}

#[test]
fn detects_empty_gzip() {
    let (dir, source) = fixture(b"");
    let archive = dir.path().join("empty.gz");

    create_gzip(
        &source,
        &archive,
        CompressionLevel::Balanced,
        ArchiveLimits::default(),
    )
    .unwrap();

    assert_eq!(probe_archive(&archive).unwrap(), Some(ArchiveFormat::Gzip));
}

#[test]
fn detects_empty_tar() {
    let (dir, _) = fixture(b"");
    let archive = dir.path().join("empty.tar");

    fs::write(&archive, [0_u8; 1024]).unwrap();

    assert_eq!(probe_archive(&archive).unwrap(), Some(ArchiveFormat::Tar));
}

#[test]
fn rejects_plain_text_with_archive_extension() {
    let (dir, _) = fixture(b"");
    let archive = dir.path().join("fake.zip");

    fs::write(&archive, b"This is not a ZIP archive").unwrap();

    let result = detect_archive(&archive).unwrap();

    assert_eq!(result.extension, Some(ArchiveFormat::Zip));

    assert_eq!(result.content, None);
    assert!(result.unrecognized_content());
}

#[test]
fn rejects_invalid_gzip_header() {
    let (dir, _) = fixture(b"");
    let archive = dir.path().join("invalid.gz");

    fs::write(&archive, [0x1f, 0x8b, 0xff, 0xff]).unwrap();

    assert!(probe_archive(&archive).is_err());
}

#[test]
fn rejects_invalid_tar_header_checksum() {
    let (dir, source) = fixture(b"FileWorks");
    let archive = dir.path().join("archive.tar");

    create_tar(
        &[source],
        &archive,
        ArchiveFormat::Tar,
        CompressionLevel::Store,
        ArchiveLimits::default(),
    )
    .unwrap();

    let mut bytes = fs::read(&archive).unwrap();

    bytes[0] ^= 1;

    fs::write(&archive, bytes).unwrap();

    assert_eq!(probe_archive(&archive).unwrap(), None);
}

#[test]
fn limits_excessive_gzip_header_reads() {
    let (dir, _) = fixture(b"");
    let archive = dir.path().join("large-header.gz");

    let mut bytes = vec![0x1f, 0x8b, 0x08, 0x08, 0, 0, 0, 0, 0, 255];

    bytes.extend(vec![b'a'; MAX_COMPRESSED_PROBE as usize]);

    fs::write(&archive, bytes).unwrap();

    assert!(probe_archive(&archive).is_err());
}
