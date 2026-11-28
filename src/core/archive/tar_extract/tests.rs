use super::*;

use crate::core::archive::tar_io::create_tar;
use crate::core::archive::zip_io::CompressionLevel;

use std::path::PathBuf;
use tar::{Builder, EntryType};

fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
    let directory = tempfile::tempdir().unwrap();

    let source = directory.path().join("source.txt");
    let archive = directory.path().join("archive.tar");
    let output = directory.path().join("output");

    fs::write(&source, b"FileWorks").unwrap();

    (directory, source, archive, output)
}

fn create(source: &Path, archive: &Path, format: ArchiveFormat) {
    create_tar(
        &[source.to_path_buf()],
        archive,
        format,
        CompressionLevel::Balanced,
        ArchiveLimits::default(),
    )
    .unwrap();
}

fn extract(archive: &Path, output: &Path, format: ArchiveFormat) -> io::Result<ExtractionResult> {
    extract_tar(archive, output, format, ArchiveLimits::default())
}

fn make_tar(path: &Path, entries: &[(&str, EntryType, &[u8])]) {
    let mut builder = Builder::new(fs::File::create(path).unwrap());

    for (name, kind, content) in entries {
        let mut header = Header::new_ustar();

        header.set_path(name).unwrap();
        header.set_entry_type(*kind);
        header.set_mode(0o644);
        header.set_uid(0);
        header.set_gid(0);
        header.set_mtime(0);
        header.set_size(content.len() as u64);
        header.set_cksum();

        builder.append(&header, *content).unwrap();
    }

    builder.finish().unwrap();
}

#[test]
fn round_trip_tar_and_tar_gz() {
    for format in [ArchiveFormat::Tar, ArchiveFormat::TarGz] {
        let (_dir, source, archive, output) = fixture();

        create(&source, &archive, format);

        let result = extract(&archive, &output, format).unwrap();

        assert_eq!(result.entries, 1);
        assert_eq!(result.extracted_bytes, 9);

        assert_eq!(fs::read(output.join("source.txt")).unwrap(), b"FileWorks");

        assert!(source.exists());
        assert!(archive.exists());
    }
}

#[test]
fn preserves_nested_and_empty_directories() {
    let (dir, _, archive, output) = fixture();

    let source = dir.path().join("documents");

    fs::create_dir_all(source.join("empty")).unwrap();
    fs::create_dir_all(source.join("nested")).unwrap();

    fs::write(source.join("nested/Türkçe.txt"), b"FileWorks").unwrap();

    create(&source, &archive, ArchiveFormat::TarGz);

    let result = extract(&archive, &output, ArchiveFormat::TarGz).unwrap();

    assert_eq!(result.entries, 4);

    assert!(output.join("documents/empty").is_dir());

    assert_eq!(
        fs::read(output.join("documents/nested/Türkçe.txt")).unwrap(),
        b"FileWorks"
    );
}

#[test]
fn rejects_existing_destination() {
    let (_dir, source, archive, output) = fixture();

    create(&source, &archive, ArchiveFormat::Tar);

    fs::create_dir(&output).unwrap();

    fs::write(output.join("source.txt"), b"original").unwrap();

    assert!(extract(&archive, &output, ArchiveFormat::Tar,).is_err());

    assert_eq!(fs::read(output.join("source.txt")).unwrap(), b"original");
}

#[test]
fn rejects_symbolic_and_hard_links() {
    for kind in [EntryType::Symlink, EntryType::Link] {
        let (_dir, _, archive, output) = fixture();

        make_tar(&archive, &[("link", kind, b"")]);

        assert!(extract(&archive, &output, ArchiveFormat::Tar,).is_err());

        assert!(!output.exists());
    }
}

#[test]
fn rejects_special_entry_types() {
    for kind in [
        EntryType::Char,
        EntryType::Block,
        EntryType::Fifo,
        EntryType::GNUSparse,
        EntryType::GNULongName,
        EntryType::XHeader,
    ] {
        let (_dir, _, archive, output) = fixture();

        make_tar(&archive, &[("special", kind, b"")]);

        assert!(extract(&archive, &output, ArchiveFormat::Tar,).is_err());

        assert!(!output.exists());
    }
}

#[test]
fn rejects_path_traversal() {
    let (dir, _, archive, output) = fixture();

    make_tar(&archive, &[("aa/escape.txt", EntryType::Regular, b"bad")]);

    let mut data = fs::read(&archive).unwrap();

    let mut header = Header::new_ustar();

    header.as_mut_bytes().copy_from_slice(&data[..512]);

    header.as_mut_bytes()[..2].copy_from_slice(b"..");

    header.set_cksum();

    data[..512].copy_from_slice(header.as_bytes());

    fs::write(&archive, data).unwrap();

    assert!(extract(&archive, &output, ArchiveFormat::Tar,).is_err());

    assert!(!output.exists());
    assert!(!dir.path().join("escape.txt").exists());
}

#[test]
fn rejects_duplicate_names() {
    let (_dir, _, archive, output) = fixture();

    make_tar(
        &archive,
        &[
            ("same.txt", EntryType::Regular, b"first"),
            ("same.txt", EntryType::Regular, b"second"),
        ],
    );

    assert!(extract(&archive, &output, ArchiveFormat::Tar,).is_err());

    assert!(!output.exists());
}

#[test]
fn rejects_case_collisions() {
    let (_dir, _, archive, output) = fixture();

    make_tar(
        &archive,
        &[
            ("File.txt", EntryType::Regular, b"first"),
            ("file.txt", EntryType::Regular, b"second"),
        ],
    );

    assert!(extract(&archive, &output, ArchiveFormat::Tar,).is_err());

    assert!(!output.exists());
}

#[test]
fn enforces_extracted_size_limits() {
    let (_dir, _, archive, output) = fixture();

    make_tar(
        &archive,
        &[
            ("a.txt", EntryType::Regular, b"12345"),
            ("b.txt", EntryType::Regular, b"67890"),
        ],
    );

    let limits = ArchiveLimits {
        max_entries: 10,
        max_file_bytes: 8,
        max_total_bytes: 9,
    };

    assert!(extract_tar(&archive, &output, ArchiveFormat::Tar, limits,).is_err());

    assert!(!output.exists());
}

#[test]
fn rejects_corrupted_header() {
    let (_dir, source, archive, output) = fixture();

    create(&source, &archive, ArchiveFormat::Tar);

    let mut data = fs::read(&archive).unwrap();

    data[0] ^= 1;

    fs::write(&archive, data).unwrap();

    assert!(extract(&archive, &output, ArchiveFormat::Tar,).is_err());

    assert!(!output.exists());
}

#[test]
fn rejects_truncated_file_data() {
    let (_dir, source, archive, output) = fixture();

    create(&source, &archive, ArchiveFormat::Tar);

    let mut data = fs::read(&archive).unwrap();

    data.truncate(515);

    fs::write(&archive, data).unwrap();

    assert!(extract(&archive, &output, ArchiveFormat::Tar,).is_err());

    assert!(!output.exists());
}

#[test]
fn rejects_missing_end_marker() {
    let (_dir, source, archive, output) = fixture();

    create(&source, &archive, ArchiveFormat::Tar);

    let mut data = fs::read(&archive).unwrap();

    data.truncate(1024);

    fs::write(&archive, data).unwrap();

    assert!(extract(&archive, &output, ArchiveFormat::Tar,).is_err());

    assert!(!output.exists());
}

#[test]
fn rejects_unexpected_trailing_data() {
    let (_dir, source, archive, output) = fixture();

    create(&source, &archive, ArchiveFormat::Tar);

    let mut data = fs::read(&archive).unwrap();

    data.extend(b"unexpected");

    fs::write(&archive, data).unwrap();

    assert!(extract(&archive, &output, ArchiveFormat::Tar,).is_err());

    assert!(!output.exists());
}

#[test]
fn rejects_corrupted_gzip_checksum() {
    let (_dir, source, archive, output) = fixture();

    create(&source, &archive, ArchiveFormat::TarGz);

    let mut data = fs::read(&archive).unwrap();

    let position = data.len() - 8;

    data[position] ^= 0xff;

    fs::write(&archive, data).unwrap();

    assert!(extract(&archive, &output, ArchiveFormat::TarGz,).is_err());

    assert!(!output.exists());
}

#[test]
fn inspects_tar_formats_without_extraction() {
    for format in [ArchiveFormat::Tar, ArchiveFormat::TarGz] {
        let (dir, source, archive, output) = fixture();

        create(&source, &archive, format);

        let report = inspect_tar(&archive, format, ArchiveLimits::default()).unwrap();

        assert_eq!(report.format, format);
        assert_eq!(report.file_count(), 1);
        assert_eq!(report.total_bytes, 9);
        assert_eq!(report.entries[0].name, "source.txt");
        assert_eq!(report.entries[0].crc32, None);

        let expected = if format == ArchiveFormat::TarGz {
            IntegrityStatus::ChecksumVerified
        } else {
            IntegrityStatus::StructureOnly
        };

        assert_eq!(report.integrity, expected);
        assert!(!output.exists());

        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}

#[test]
fn plain_tar_does_not_claim_content_checksum() {
    let (_dir, source, archive, _) = fixture();

    create(&source, &archive, ArchiveFormat::Tar);

    let mut data = fs::read(&archive).unwrap();

    data[512] ^= 1;

    fs::write(&archive, data).unwrap();

    let report = verify_tar(&archive, ArchiveFormat::Tar, ArchiveLimits::default()).unwrap();

    assert_eq!(report.integrity, IntegrityStatus::StructureOnly);
}

#[test]
fn inspection_detects_corrupted_tar_gz_checksum() {
    let (_dir, source, archive, _) = fixture();

    create(&source, &archive, ArchiveFormat::TarGz);

    let mut data = fs::read(&archive).unwrap();
    let position = data.len() - 8;

    data[position] ^= 1;

    fs::write(&archive, data).unwrap();

    assert!(inspect_tar(&archive, ArchiveFormat::TarGz, ArchiveLimits::default(),).is_err());
}

#[test]
fn inspection_rejects_truncated_tar() {
    let (_dir, source, archive, _) = fixture();

    create(&source, &archive, ArchiveFormat::Tar);

    let mut data = fs::read(&archive).unwrap();

    data.truncate(515);

    fs::write(&archive, data).unwrap();

    assert!(inspect_tar(&archive, ArchiveFormat::Tar, ArchiveLimits::default(),).is_err());
}
