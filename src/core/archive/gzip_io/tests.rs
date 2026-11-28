use super::*;
use std::fs;
use std::path::PathBuf;

fn fixture(data: &[u8]) -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
    let directory = tempfile::tempdir().unwrap();

    let source = directory.path().join("source.txt");
    let archive = directory.path().join("source.txt.gz");
    let output = directory.path().join("output.txt");

    fs::write(&source, data).unwrap();

    (directory, source, archive, output)
}

fn compress(source: &Path, archive: &Path) {
    create_gzip(
        source,
        archive,
        CompressionLevel::Balanced,
        ArchiveLimits::default(),
    )
    .unwrap();
}

fn extract(archive: &Path, output: &Path) -> io::Result<ExtractionResult> {
    extract_gzip(archive, output, ArchiveLimits::default())
}

fn member(data: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());

    encoder.write_all(data).unwrap();

    encoder.finish().unwrap()
}

#[test]
fn round_trip_all_compression_levels() {
    for level in [
        CompressionLevel::Store,
        CompressionLevel::Fast,
        CompressionLevel::Balanced,
        CompressionLevel::Maximum,
    ] {
        let (_directory, source, archive, output) = fixture(b"FileWorks archive test");

        let created = create_gzip(&source, &archive, level, ArchiveLimits::default()).unwrap();

        let extracted = extract(&archive, &output).unwrap();

        assert_eq!(created.entries, 1);
        assert_eq!(extracted.entries, 1);

        assert_eq!(extracted.extracted_bytes, created.original_bytes);

        assert_eq!(fs::read(&source).unwrap(), fs::read(&output).unwrap());

        assert!(archive.exists());
    }
}

#[test]
fn preserves_empty_files() {
    let (_directory, source, archive, output) = fixture(b"");

    compress(&source, &archive);

    let result = extract(&archive, &output).unwrap();

    assert_eq!(result.extracted_bytes, 0);
    assert!(fs::read(output).unwrap().is_empty());
}

#[test]
fn supports_multiple_gzip_members() {
    let (_directory, _, archive, output) = fixture(b"");

    let mut data = member(b"File");
    data.extend(member(b"Works"));

    fs::write(&archive, data).unwrap();

    extract(&archive, &output).unwrap();

    assert_eq!(fs::read(output).unwrap(), b"FileWorks");
}

#[test]
fn refuses_existing_archive() {
    let (_directory, source, archive, _) = fixture(b"source");

    fs::write(&archive, b"original").unwrap();

    assert!(
        create_gzip(
            &source,
            &archive,
            CompressionLevel::Balanced,
            ArchiveLimits::default(),
        )
        .is_err()
    );

    assert_eq!(fs::read(archive).unwrap(), b"original");
}

#[test]
fn refuses_existing_output() {
    let (_directory, source, archive, output) = fixture(b"source");

    compress(&source, &archive);

    fs::write(&output, b"original").unwrap();

    assert!(extract(&archive, &output).is_err());

    assert_eq!(fs::read(output).unwrap(), b"original");
}

#[test]
fn enforces_compression_size_limit() {
    let (_directory, source, archive, _) = fixture(b"123456789");

    let limits = ArchiveLimits {
        max_entries: 1,
        max_file_bytes: 5,
        max_total_bytes: 5,
    };

    assert!(create_gzip(&source, &archive, CompressionLevel::Balanced, limits,).is_err());

    assert!(!archive.exists());
}

#[test]
fn enforces_real_decompressed_size_limit() {
    let (_directory, source, archive, output) = fixture(&vec![0_u8; 8192]);

    compress(&source, &archive);

    let limits = ArchiveLimits {
        max_entries: 1,
        max_file_bytes: 1024,
        max_total_bytes: 2048,
    };

    assert!(extract_gzip(&archive, &output, limits).is_err());

    assert!(!output.exists());
}

#[test]
fn rejects_truncated_gzip() {
    let (_directory, source, archive, output) = fixture(b"FileWorks");

    compress(&source, &archive);

    let mut bytes = fs::read(&archive).unwrap();

    bytes.truncate(bytes.len() - 4);

    fs::write(&archive, bytes).unwrap();

    assert!(extract(&archive, &output).is_err());
    assert!(!output.exists());
}

#[test]
fn rejects_corrupted_checksum() {
    let (_directory, source, archive, output) = fixture(b"FileWorks");

    compress(&source, &archive);

    let mut bytes = fs::read(&archive).unwrap();

    let crc_position = bytes.len() - 8;

    bytes[crc_position] ^= 0xff;

    fs::write(&archive, bytes).unwrap();

    assert!(extract(&archive, &output).is_err());
    assert!(!output.exists());
}

#[test]
fn rejects_invalid_gzip() {
    let (_directory, _, archive, output) = fixture(b"");

    fs::write(&archive, b"Not a gzip archive").unwrap();

    assert!(extract(&archive, &output).is_err());
    assert!(!output.exists());
}

#[test]
fn rejects_unexpected_trailing_data() {
    let (_directory, _, archive, output) = fixture(b"");

    let mut bytes = member(b"FileWorks");

    bytes.extend(b"Unexpected trailing data");

    fs::write(&archive, bytes).unwrap();

    assert!(extract(&archive, &output).is_err());
    assert!(!output.exists());
}

#[test]
fn inspects_gzip_without_extraction() {
    use crate::core::archive::inspection::IntegrityStatus;

    let (dir, source, archive, output) = fixture(b"FileWorks");

    compress(&source, &archive);

    let report = inspect_gzip(&archive, ArchiveLimits::default()).unwrap();

    assert_eq!(report.file_count(), 1);
    assert_eq!(report.total_bytes, 9);
    assert_eq!(report.entries[0].name, "source.txt");

    assert_eq!(report.integrity, IntegrityStatus::ChecksumVerified);

    assert!(!output.exists());

    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn inspection_counts_all_gzip_members() {
    let (_dir, _, archive, _) = fixture(b"");

    let mut data = member(b"File");
    data.extend(member(b"Works"));

    fs::write(&archive, data).unwrap();

    let report = verify_gzip(&archive, ArchiveLimits::default()).unwrap();

    assert_eq!(report.total_bytes, 9);
    assert_eq!(report.entries.len(), 1);
}

#[test]
fn inspection_enforces_decompressed_size_limit() {
    let (_dir, source, archive, _) = fixture(&vec![0_u8; 8192]);

    compress(&source, &archive);

    let limits = ArchiveLimits {
        max_entries: 1,
        max_file_bytes: 1024,
        max_total_bytes: 1024,
    };

    assert!(inspect_gzip(&archive, limits,).is_err());
}

#[test]
fn inspection_rejects_corrupted_gzip_checksum() {
    let (_dir, source, archive, _) = fixture(b"FileWorks");

    compress(&source, &archive);

    let mut data = fs::read(&archive).unwrap();
    let position = data.len() - 8;

    data[position] ^= 1;

    fs::write(&archive, data).unwrap();

    assert!(inspect_gzip(&archive, ArchiveLimits::default(),).is_err());
}

#[test]
fn rejects_excessive_gzip_expansion() {
    let (_dir, _, archive, output) = fixture(b"");

    let file = fs::File::create(&archive).unwrap();

    let mut encoder = GzEncoder::new(file, Compression::default());

    let chunk = vec![0_u8; 1024 * 1024];

    for _ in 0..65 {
        encoder.write_all(&chunk).unwrap();
    }

    encoder.finish().unwrap();

    assert!(fs::metadata(&archive).unwrap().len() < 128 * 1024);

    assert!(inspect_gzip(&archive, ArchiveLimits::default(),).is_err());

    assert!(!output.exists());
}
