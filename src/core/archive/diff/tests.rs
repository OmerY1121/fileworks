use super::*;

use crate::core::archive::tar_io::create_tar;
use crate::core::archive::zip_io::{CompressionLevel, create_zip};

use std::fs;

fn file(name: &str, bytes: u64, crc32: Option<u32>) -> ArchiveEntryInfo {
    ArchiveEntryInfo {
        name: name.to_owned(),
        directory: false,
        original_bytes: bytes,
        compressed_bytes: None,
        crc32,
    }
}

fn directory(name: &str) -> ArchiveEntryInfo {
    ArchiveEntryInfo {
        directory: true,
        ..file(name, 0, None)
    }
}

fn report(entries: Vec<ArchiveEntryInfo>) -> ArchiveReport {
    ArchiveReport {
        format: ArchiveFormat::Zip,
        archive_bytes: 0,
        total_bytes: entries.iter().map(|entry| entry.original_bytes).sum(),
        entries,
        integrity: IntegrityStatus::NotChecked,
    }
}

#[test]
fn detects_added_and_removed_files() {
    let left = report(vec![file("old.txt", 10, Some(1))]);

    let right = report(vec![file("new.txt", 20, Some(2))]);

    let diff = compare_reports(&left, &right).unwrap();

    assert_eq!(diff.count(DiffKind::Added), 1);
    assert_eq!(diff.count(DiffKind::Removed), 1);
    assert_eq!(diff.size_delta(), 10);
}

#[test]
fn detects_size_changes() {
    let left = report(vec![file("data.txt", 10, Some(1))]);

    let right = report(vec![file("data.txt", 20, Some(2))]);

    let diff = compare_reports(&left, &right).unwrap();

    assert_eq!(diff.count(DiffKind::SizeChanged), 1);
    assert_eq!(diff.changed_count(), 1);
}

#[test]
fn detects_checksum_changes_with_equal_size() {
    let left = report(vec![file("data.txt", 10, Some(1))]);

    let right = report(vec![file("data.txt", 10, Some(2))]);

    let diff = compare_reports(&left, &right).unwrap();

    assert_eq!(diff.count(DiffKind::ChecksumChanged), 1);
}

#[test]
fn matching_crc_is_only_a_metadata_match() {
    let left = report(vec![file("data.txt", 10, Some(1))]);

    let right = left.clone();

    let diff = compare_reports(&left, &right).unwrap();

    assert_eq!(diff.count(DiffKind::MetadataMatch), 1);
    assert_eq!(diff.changed_count(), 0);
}

#[test]
fn equal_size_without_crc_remains_unverified() {
    let left = report(vec![file("data.txt", 10, None)]);

    let right = report(vec![file("data.txt", 10, Some(1))]);

    let diff = compare_reports(&left, &right).unwrap();

    assert_eq!(diff.count(DiffKind::SameSizeUnverified), 1);
}

#[test]
fn detects_file_directory_type_changes() {
    let left = report(vec![file("document", 0, Some(0))]);

    let right = report(vec![directory("document/")]);

    let diff = compare_reports(&left, &right).unwrap();

    assert_eq!(diff.count(DiffKind::TypeChanged), 1);
}

#[test]
fn normalizes_directory_trailing_slash() {
    let left = report(vec![directory("documents/")]);

    let right = report(vec![directory("documents")]);

    let diff = compare_reports(&left, &right).unwrap();

    assert_eq!(diff.count(DiffKind::MetadataMatch), 1);
    assert_eq!(diff.entries.len(), 1);
}

#[test]
fn detects_case_sensitive_path_changes() {
    let left = report(vec![file("File.txt", 10, Some(1))]);

    let right = report(vec![file("file.txt", 10, Some(1))]);

    let diff = compare_reports(&left, &right).unwrap();

    assert_eq!(diff.count(DiffKind::Added), 1);
    assert_eq!(diff.count(DiffKind::Removed), 1);
}

#[test]
fn rejects_duplicate_comparison_paths() {
    let left = report(vec![directory("folder"), directory("folder/")]);

    let right = report(Vec::new());

    assert!(compare_reports(&left, &right).is_err());
}

#[test]
fn compares_real_archives_across_formats() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("source.txt");
    let zip = fixture.path().join("archive.zip");
    let tar = fixture.path().join("archive.tar");

    fs::write(&source, b"Fileonaut").unwrap();

    let limits = ArchiveLimits::default();

    create_zip(
        std::slice::from_ref(&source),
        &zip,
        CompressionLevel::Balanced,
        limits,
    )
    .unwrap();

    create_tar(
        std::slice::from_ref(&source),
        &tar,
        ArchiveFormat::Tar,
        CompressionLevel::Store,
        limits,
    )
    .unwrap();

    let original_zip = fs::read(&zip).unwrap();
    let original_tar = fs::read(&tar).unwrap();

    let diff = compare_archives(&zip, &tar, limits).unwrap();

    assert_eq!(diff.left_format, ArchiveFormat::Zip);
    assert_eq!(diff.right_format, ArchiveFormat::Tar);

    assert_eq!(diff.count(DiffKind::SameSizeUnverified), 1);

    assert_eq!(diff.size_delta(), 0);

    assert_eq!(fs::read(&zip).unwrap(), original_zip);

    assert_eq!(fs::read(&tar).unwrap(), original_tar);

    assert_eq!(fs::read_dir(fixture.path()).unwrap().count(), 3);
}

#[test]
fn compares_real_zip_content_changes() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("source.txt");
    let first = fixture.path().join("first.zip");
    let second = fixture.path().join("second.zip");

    let limits = ArchiveLimits::default();

    fs::write(&source, b"ABC").unwrap();

    create_zip(
        std::slice::from_ref(&source),
        &first,
        CompressionLevel::Balanced,
        limits,
    )
    .unwrap();

    fs::write(&source, b"XYZ").unwrap();

    create_zip(
        std::slice::from_ref(&source),
        &second,
        CompressionLevel::Balanced,
        limits,
    )
    .unwrap();

    let diff = compare_archives(&first, &second, limits).unwrap();

    assert_eq!(diff.count(DiffKind::ChecksumChanged), 1);

    assert_eq!(diff.size_delta(), 0);
}
