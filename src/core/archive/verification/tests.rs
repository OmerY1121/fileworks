use super::*;

use crate::core::archive::ArchiveFormat;
use crate::core::archive::gzip_io::create_gzip;
use crate::core::archive::manifest::create_manifest;
use crate::core::archive::tar_io::create_tar;
use crate::core::archive::zip_io::{CompressionLevel, create_zip};

use std::fs;

const ABC_HASH: &str = "ba7816bf8f01cfea414140de5dae2223\
     b00361a396177a9cb410ff61f20015ad";

fn entry(path: &str) -> ManifestEntry {
    ManifestEntry {
        path: path.to_owned(),
        directory: false,
        bytes: 3,
        sha256: Some(ABC_HASH.to_owned()),
    }
}

fn manifest(entries: Vec<ManifestEntry>) -> ArchiveManifest {
    ArchiveManifest {
        version: MANIFEST_VERSION,
        algorithm: MANIFEST_ALGORITHM.to_owned(),
        format: "zip".to_owned(),
        total_bytes: entries.iter().map(|entry| entry.bytes).sum(),
        entries,
    }
}

#[test]
fn verifies_all_supported_archive_formats() {
    for format in [
        ArchiveFormat::Zip,
        ArchiveFormat::Tar,
        ArchiveFormat::TarGz,
        ArchiveFormat::Gzip,
    ] {
        let fixture = tempfile::tempdir().unwrap();

        let source = fixture.path().join("source.txt");

        let archive = fixture
            .path()
            .join(format!("source.txt.{}", format.extension()));

        let sidecar = fixture.path().join("manifest.json");

        fs::write(&source, b"abc").unwrap();

        let limits = ArchiveLimits::default();
        let compression = CompressionLevel::Balanced;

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

        create_manifest(&archive, &sidecar, limits).unwrap();

        let original_archive = fs::read(&archive).unwrap();
        let original_manifest = fs::read(&sidecar).unwrap();

        let result = verify_manifest(&archive, &sidecar, limits).unwrap();

        assert!(result.is_verified());

        assert_eq!(result.count(VerificationKind::Verified), 1);

        assert_eq!(fs::read(&archive).unwrap(), original_archive);

        assert_eq!(fs::read(&sidecar).unwrap(), original_manifest);

        assert_eq!(fs::read_dir(fixture.path()).unwrap().count(), 3);
    }
}

#[test]
fn detects_modified_content_with_equal_size() {
    let expected = manifest(vec![entry("data.txt")]);

    let mut actual = expected.clone();

    actual.entries[0].sha256 = Some("0".repeat(64));

    let result = compare_manifests(&expected, &actual);

    assert!(!result.is_verified());

    assert_eq!(result.count(VerificationKind::Modified), 1);
}

#[test]
fn detects_missing_and_unexpected_files() {
    let expected = manifest(vec![entry("old.txt"), entry("same.txt")]);

    let actual = manifest(vec![entry("new.txt"), entry("same.txt")]);

    let result = compare_manifests(&expected, &actual);

    assert_eq!(result.count(VerificationKind::Missing), 1);

    assert_eq!(result.count(VerificationKind::Unexpected), 1);

    assert_eq!(result.count(VerificationKind::Verified), 1);

    assert!(!result.is_verified());
}

#[test]
fn detects_file_directory_type_changes() {
    let expected = manifest(vec![entry("data")]);

    let actual = manifest(vec![ManifestEntry {
        path: "data".to_owned(),
        directory: true,
        bytes: 0,
        sha256: None,
    }]);

    let result = compare_manifests(&expected, &actual);

    assert_eq!(result.count(VerificationKind::TypeChanged), 1);

    assert!(!result.is_verified());
}

#[test]
fn detects_file_size_changes() {
    let expected = manifest(vec![entry("data.txt")]);

    let mut actual = expected.clone();

    actual.entries[0].bytes = 4;
    actual.total_bytes = 4;

    let result = compare_manifests(&expected, &actual);

    assert_eq!(result.count(VerificationKind::SizeChanged), 1);

    assert!(!result.is_verified());
}

#[test]
fn detects_archive_format_changes() {
    let expected = manifest(vec![entry("data.txt")]);

    let mut actual = expected.clone();

    actual.format = "tar".to_owned();

    let result = compare_manifests(&expected, &actual);

    assert!(result.format_changed());
    assert!(!result.is_verified());
}

#[test]
fn rejects_invalid_hash_values() {
    for hash in [
        None,
        Some("abc".to_owned()),
        Some("g".repeat(64)),
        Some(ABC_HASH.to_ascii_uppercase()),
    ] {
        let mut value = manifest(vec![entry("data.txt")]);

        value.entries[0].sha256 = hash;

        assert!(validate_manifest(&value, ArchiveLimits::default(),).is_err());
    }
}

#[test]
fn rejects_duplicate_and_conflicting_paths() {
    for paths in [
        ["file.txt", "file.txt"],
        ["File.txt", "file.txt"],
        ["folder", "folder/file.txt"],
    ] {
        let value = manifest(vec![entry(paths[0]), entry(paths[1])]);

        assert!(validate_manifest(&value, ArchiveLimits::default(),).is_err());
    }
}

#[test]
fn rejects_unsafe_manifest_paths() {
    for path in [
        "../outside.txt",
        "/absolute.txt",
        "C:/Windows/file.txt",
        "folder/../file.txt",
        "NUL.txt",
    ] {
        let value = manifest(vec![entry(path)]);

        assert!(validate_manifest(&value, ArchiveLimits::default(),).is_err());
    }
}

#[test]
fn rejects_incorrect_total_size() {
    let mut value = manifest(vec![entry("data.txt")]);

    value.total_bytes = 999;

    assert!(validate_manifest(&value, ArchiveLimits::default(),).is_err());
}

#[test]
fn rejects_unsupported_manifest_metadata() {
    let baseline = manifest(vec![entry("data.txt")]);

    for value in [
        ArchiveManifest {
            version: 999,
            ..baseline.clone()
        },
        ArchiveManifest {
            algorithm: "MD5".to_owned(),
            ..baseline.clone()
        },
        ArchiveManifest {
            format: "unknown".to_owned(),
            ..baseline.clone()
        },
    ] {
        assert!(validate_manifest(&value, ArchiveLimits::default(),).is_err());
    }
}

#[test]
fn rejects_oversized_manifest_before_parsing() {
    let fixture = tempfile::tempdir().unwrap();

    let path = fixture.path().join("large.json");

    fs::File::create(&path)
        .unwrap()
        .set_len(MAX_MANIFEST_BYTES + 1)
        .unwrap();

    assert!(read_manifest(&path, ArchiveLimits::default(),).is_err());
}

#[test]
fn rejects_malformed_manifest_json() {
    let fixture = tempfile::tempdir().unwrap();

    let path = fixture.path().join("invalid.json");

    fs::write(&path, b"{invalid json").unwrap();

    assert!(read_manifest(&path, ArchiveLimits::default(),).is_err());
}

#[test]
fn detects_real_archive_content_changes() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("source.txt");
    let first = fixture.path().join("first.zip");
    let second = fixture.path().join("second.zip");
    let sidecar = fixture.path().join("manifest.json");

    let limits = ArchiveLimits::default();

    fs::write(&source, b"abc").unwrap();

    create_zip(
        std::slice::from_ref(&source),
        &first,
        CompressionLevel::Balanced,
        limits,
    )
    .unwrap();

    create_manifest(&first, &sidecar, limits).unwrap();

    fs::write(&source, b"xyz").unwrap();

    create_zip(
        std::slice::from_ref(&source),
        &second,
        CompressionLevel::Balanced,
        limits,
    )
    .unwrap();

    let result = verify_manifest(&second, &sidecar, limits).unwrap();

    assert!(!result.is_verified());

    assert_eq!(result.count(VerificationKind::Modified), 1);

    assert_eq!(result.expected_bytes, result.actual_bytes);
}

#[test]
fn enforces_custom_manifest_entry_limit() {
    let value = manifest(vec![entry("first.txt"), entry("second.txt")]);

    let limits = ArchiveLimits {
        max_entries: 1,
        ..ArchiveLimits::default()
    };

    assert!(validate_manifest(&value, limits).is_err());
}
