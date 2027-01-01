use super::*;

use crate::core::archive::diff::{DiffKind, compare_archives_deep};
use crate::core::archive::gzip_io::create_gzip;
use crate::core::archive::tar_io::create_tar;
use crate::core::archive::zip_io::{CompressionLevel, create_zip};

use std::fs;
use std::path::PathBuf;

const FORMATS: [ArchiveFormat; 4] = [
    ArchiveFormat::Zip,
    ArchiveFormat::Tar,
    ArchiveFormat::TarGz,
    ArchiveFormat::Gzip,
];

fn build(root: &Path, format: ArchiveFormat, data: &[u8]) -> PathBuf {
    fs::create_dir(root).unwrap();

    let source = root.join("source.txt");

    fs::write(&source, data).unwrap();

    let archive = root.join(format!("source.txt.{}", format.extension()));

    let limits = ArchiveLimits::default();
    let compression = CompressionLevel::Store;

    match format {
        ArchiveFormat::Zip => {
            create_zip(&[source], &archive, compression, limits).unwrap();
        }

        ArchiveFormat::Tar | ArchiveFormat::TarGz => {
            create_tar(&[source], &archive, format, compression, limits).unwrap();
        }

        ArchiveFormat::Gzip => {
            create_gzip(&source, &archive, compression, limits).unwrap();
        }
    }

    archive
}

#[test]
fn matches_known_sha256_test_vector() {
    let mut sink = HashSink::default();

    sink.write_all(b"a").unwrap();
    sink.write_all(b"bc").unwrap();

    assert_eq!(
        sink.finish(),
        [
            0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae,
            0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61,
            0xf2, 0x00, 0x15, 0xad,
        ]
    );
}

#[test]
fn hashes_all_formats_without_extraction() {
    let fixture = tempfile::tempdir().unwrap();

    let mut expected = HashSink::default();
    expected.write_all(b"Fileonaut").unwrap();

    let expected = expected.finish();

    for (index, format) in FORMATS.into_iter().enumerate() {
        let root = fixture.path().join(index.to_string());

        let archive = build(&root, format, b"Fileonaut");

        let original = fs::read(&archive).unwrap();

        let report = hash_archive(&archive, ArchiveLimits::default()).unwrap();

        assert_eq!(report.hashes.len(), 1);

        assert_eq!(report.hashes.get("source.txt"), Some(&expected));

        assert_eq!(fs::read(&archive).unwrap(), original);

        assert_eq!(fs::read_dir(root).unwrap().count(), 2);
    }
}

#[test]
fn deep_comparison_matches_across_formats() {
    for format in FORMATS {
        let fixture = tempfile::tempdir().unwrap();

        let left = build(
            &fixture.path().join("left"),
            ArchiveFormat::Zip,
            b"Fileonaut",
        );

        let right = build(&fixture.path().join("right"), format, b"Fileonaut");

        let result = compare_archives_deep(&left, &right, ArchiveLimits::default()).unwrap();

        assert_eq!(result.count(DiffKind::ContentMatch), 1);

        assert_eq!(result.changed_count(), 0);
    }
}

#[test]
fn deep_comparison_detects_equal_size_content_changes() {
    for format in FORMATS {
        let fixture = tempfile::tempdir().unwrap();

        let left = build(&fixture.path().join("left"), format, b"ABC");

        let right = build(&fixture.path().join("right"), format, b"XYZ");

        let result = compare_archives_deep(&left, &right, ArchiveLimits::default()).unwrap();

        assert_eq!(result.count(DiffKind::ContentChanged), 1);

        assert_eq!(result.changed_count(), 1);
        assert_eq!(result.size_delta(), 0);
    }
}

#[test]
fn deep_comparison_preserves_size_change_classification() {
    let fixture = tempfile::tempdir().unwrap();

    let left = build(&fixture.path().join("left"), ArchiveFormat::Zip, b"ABC");

    let right = build(&fixture.path().join("right"), ArchiveFormat::Tar, b"ABCD");

    let result = compare_archives_deep(&left, &right, ArchiveLimits::default()).unwrap();

    assert_eq!(result.count(DiffKind::SizeChanged), 1);

    assert_eq!(result.changed_count(), 1);
}

#[test]
fn hashes_empty_files_but_not_directories() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("documents");
    let archive = fixture.path().join("documents.zip");

    fs::create_dir(&source).unwrap();
    fs::write(source.join("empty.txt"), b"").unwrap();

    create_zip(
        &[source],
        &archive,
        CompressionLevel::Balanced,
        ArchiveLimits::default(),
    )
    .unwrap();

    let report = hash_archive(&archive, ArchiveLimits::default()).unwrap();

    assert_eq!(report.archive.directory_count(), 1);
    assert_eq!(report.hashes.len(), 1);

    assert_eq!(
        report.hashes.get("documents/empty.txt"),
        Some(&HashSink::default().finish())
    );
}

#[test]
fn hashing_rejects_corrupted_zip_content() {
    let fixture = tempfile::tempdir().unwrap();

    let payload = b"FILEWORKS_HASH_CRC_TEST";

    let archive = build(&fixture.path().join("source"), ArchiveFormat::Zip, payload);

    let mut bytes = fs::read(&archive).unwrap();

    let position = bytes
        .windows(payload.len())
        .position(|window| window == payload)
        .unwrap();

    bytes[position] ^= 0xff;

    fs::write(&archive, bytes).unwrap();

    assert!(hash_archive(&archive, ArchiveLimits::default(),).is_err());
}
