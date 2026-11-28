use super::*;

use crate::core::archive::ArchiveFormat;
use crate::core::archive::gzip_io::create_gzip;
use crate::core::archive::tar_io::create_tar;
use crate::core::archive::zip_io::{CompressionLevel, create_zip};

use std::fs;

const ABC_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223\
     b00361a396177a9cb410ff61f20015ad";

fn fixture(format: ArchiveFormat) -> (tempfile::TempDir, PathBuf) {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("source.txt");

    let archive = fixture
        .path()
        .join(format!("source.txt.{}", format.extension()));

    fs::write(&source, b"abc").unwrap();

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
fn generates_default_manifest_filename() {
    let source = Path::new("documents.tar.gz");

    assert_eq!(
        default_manifest_path(source).unwrap(),
        PathBuf::from("documents.tar.gz.fwmanifest.json")
    );
}

#[test]
fn encodes_hash_as_lowercase_hex() {
    let mut hash = [0_u8; 32];

    hash[0] = 0xab;
    hash[31] = 0xff;

    let encoded = encode_hash(&hash);

    assert_eq!(encoded.len(), 64);
    assert!(encoded.starts_with("ab"));
    assert!(encoded.ends_with("ff"));

    assert!(
        encoded
            .chars()
            .all(|character| { character.is_ascii_digit() || ('a'..='f').contains(&character) })
    );
}

#[test]
fn builds_manifests_for_all_supported_formats() {
    for format in [
        ArchiveFormat::Zip,
        ArchiveFormat::Tar,
        ArchiveFormat::TarGz,
        ArchiveFormat::Gzip,
    ] {
        let (_fixture, archive) = fixture(format);

        let manifest = build_manifest(&archive, ArchiveLimits::default()).unwrap();

        assert_eq!(manifest.version, 1);
        assert_eq!(manifest.algorithm, "SHA-256");
        assert_eq!(manifest.format, format.extension());
        assert_eq!(manifest.total_bytes, 3);
        assert_eq!(manifest.entries.len(), 1);

        let entry = &manifest.entries[0];

        assert_eq!(entry.path, "source.txt");
        assert_eq!(entry.bytes, 3);
        assert!(!entry.directory);

        assert_eq!(entry.sha256.as_deref(), Some(ABC_SHA256));
    }
}

#[test]
fn preserves_directories_and_sorts_paths() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("documents");
    let archive = fixture.path().join("documents.zip");

    fs::create_dir_all(source.join("empty")).unwrap();

    fs::write(source.join("z.txt"), b"z").unwrap();
    fs::write(source.join("a.txt"), b"a").unwrap();

    create_zip(
        &[source],
        &archive,
        CompressionLevel::Balanced,
        ArchiveLimits::default(),
    )
    .unwrap();

    let manifest = build_manifest(&archive, ArchiveLimits::default()).unwrap();

    let paths: Vec<_> = manifest
        .entries
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();

    assert_eq!(
        paths,
        vec![
            "documents",
            "documents/a.txt",
            "documents/empty",
            "documents/z.txt",
        ]
    );

    for entry in &manifest.entries {
        assert_eq!(entry.sha256.is_none(), entry.directory);
    }
}

#[test]
fn writes_readable_json_without_modifying_archive() {
    let (fixture, archive) = fixture(ArchiveFormat::Zip);

    let original = fs::read(&archive).unwrap();

    let destination = default_manifest_path(&archive).unwrap();

    let result = create_manifest(&archive, &destination, ArchiveLimits::default()).unwrap();

    let bytes = fs::read(&destination).unwrap();

    let manifest: ArchiveManifest = serde_json::from_slice(&bytes).unwrap();

    assert_eq!(manifest.entries.len(), 1);
    assert_eq!(result.entries, 1);
    assert_eq!(result.manifest_bytes, bytes.len() as u64);

    assert_eq!(fs::read(&archive).unwrap(), original);

    assert_eq!(fs::read_dir(fixture.path()).unwrap().count(), 3);
}

#[test]
fn produces_deterministic_manifest_content() {
    let (fixture, archive) = fixture(ArchiveFormat::Zip);

    let first = fixture.path().join("first.json");
    let second = fixture.path().join("second.json");

    for destination in [&first, &second] {
        create_manifest(&archive, destination, ArchiveLimits::default()).unwrap();
    }

    assert_eq!(fs::read(first).unwrap(), fs::read(second).unwrap());
}

#[test]
fn refuses_to_overwrite_existing_manifest() {
    let (fixture, archive) = fixture(ArchiveFormat::Zip);

    let destination = fixture.path().join("manifest.json");

    fs::write(&destination, b"ORIGINAL").unwrap();

    assert!(create_manifest(&archive, &destination, ArchiveLimits::default(),).is_err());

    assert_eq!(fs::read(destination).unwrap(), b"ORIGINAL");
}

#[test]
fn corrupted_archive_does_not_create_manifest() {
    let (_fixture, archive) = fixture(ArchiveFormat::Gzip);

    let destination = default_manifest_path(&archive).unwrap();

    let mut data = fs::read(&archive).unwrap();

    let position = data.len() - 8;

    data[position] ^= 0xff;

    fs::write(&archive, &data).unwrap();

    assert!(create_manifest(&archive, &destination, ArchiveLimits::default(),).is_err());

    assert!(!destination.exists());

    assert_eq!(fs::read(archive).unwrap(), data);
}

#[test]
fn enforces_serialized_manifest_size_limit() {
    let (_fixture, archive) = fixture(ArchiveFormat::Zip);

    let manifest = build_manifest(&archive, ArchiveLimits::default()).unwrap();

    let mut full = Vec::new();

    serialize_manifest(&manifest, &mut full, MAX_MANIFEST_BYTES).unwrap();

    let mut output = Vec::new();

    assert!(serialize_manifest(&manifest, &mut output, 32,).is_err());

    assert!(output.len() <= 32);

    let mut exact = Vec::new();

    serialize_manifest(&manifest, &mut exact, full.len() as u64).unwrap();

    assert_eq!(exact, full);
}
