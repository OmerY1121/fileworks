use super::ArchiveFormat;
use super::content::{DigestIndex, HashSink};
use super::disk_space::{ensure_space, space_writer};
use super::inspection::{ArchiveEntryInfo, ArchiveReport, IntegrityStatus, PathIndex};
use super::progress::{checkpoint, copy_stream, record_entry};
use super::safety::check_expansion;
use super::zip_metadata::preflight_zip;
use super::{ArchiveBudget, ArchiveLimits, invalid};
use crate::core::directory_move::directory_identity;
use crate::core::hashing::{open_checked, verify_checked};
use crate::core::moving::rename_no_replace;
use crate::core::operations::validate_destination;

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, BufReader, Read, Seek, Write};
use std::path::{Path, PathBuf};

use zip::{CompressionMethod, ZipArchive};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractionResult {
    pub destination: PathBuf,
    pub entries: u64,
    pub extracted_bytes: u64,
}

pub(super) fn copy_exact(
    reader: &mut impl Read,
    writer: &mut impl Write,
    expected: u64,
) -> io::Result<()> {
    let copied = copy_stream(&mut (&mut *reader).take(expected), writer)?;

    if copied != expected {
        return Err(invalid("Unexpected extracted file size"));
    }

    let mut extra = [0_u8; 1];

    if reader.read(&mut extra)? != 0 {
        return Err(invalid("Declared archive size exceeded"));
    }

    Ok(())
}

pub(super) fn ensure_directories(
    root: &Path,
    relative: &Path,
    directories: &mut HashMap<String, PathBuf>,
    max_directories: u64,
) -> io::Result<()> {
    let mut current = PathBuf::new();

    for component in relative.components() {
        current.push(component.as_os_str());

        let key = current.to_string_lossy().to_lowercase();

        if let Some(previous) = directories.get(&key) {
            if previous != &current {
                return Err(invalid("Directory name collision"));
            }

            directory_identity(&root.join(&current))?;
            continue;
        }

        if directories.len() as u64 >= max_directories {
            return Err(invalid("Extracted directory limit exceeded"));
        }

        fs::create_dir(root.join(&current))?;

        directories.insert(key, current.clone());
    }

    Ok(())
}

fn scan_zip(
    archive: &mut ZipArchive<impl Read + Seek>,
    archive_bytes: u64,
    limits: ArchiveLimits,
    root: Option<&Path>,
    verify: bool,
    mut digests: Option<&mut DigestIndex>,
) -> io::Result<ArchiveReport> {
    if archive.len() as u64 > limits.max_entries {
        return Err(invalid("Archive entry limit exceeded"));
    }

    if archive.has_duplicate_names() {
        return Err(invalid("Duplicate archive names"));
    }

    if archive
        .has_overlapping_entries()
        .map_err(io::Error::other)?
    {
        return Err(invalid("Overlapping archive data"));
    }

    let mut budget = ArchiveBudget::new(limits);
    let mut path_index = PathIndex::default();
    let mut directories = HashMap::new();
    let mut entries = Vec::new();

    for index in 0..archive.len() {
        checkpoint()?;
        let mut entry = archive.by_index(index).map_err(io::Error::other)?;

        if entry.encrypted() {
            return Err(invalid("Encrypted archives are unsupported"));
        }

        if entry.is_symlink() {
            return Err(invalid("Archive symbolic links are unsupported"));
        }

        let directory = entry.is_dir();

        if let Some(mode) = entry.unix_mode() {
            let kind = mode & 0o170000;

            let expected = if directory { 0o040000 } else { 0o100000 };

            if kind != 0 && kind != expected {
                return Err(invalid("Unsupported archive entry type"));
            }
        }

        if !matches!(
            entry.compression(),
            CompressionMethod::Stored | CompressionMethod::Deflated
        ) {
            return Err(invalid("Unsupported compression method"));
        }

        let name = entry.name().map_err(io::Error::other)?.into_owned();

        let relative = path_index.register(&name, directory, limits.max_entries)?;

        let bytes = entry.size();

        if directory && bytes != 0 {
            return Err(invalid("Directory contains unexpected data"));
        }

        budget.reserve_entry(bytes)?;

        check_expansion(entry.compressed_size(), bytes)?;

        check_expansion(archive_bytes, budget.bytes())?;

        entries.push(ArchiveEntryInfo {
            name,
            directory,
            original_bytes: bytes,
            compressed_bytes: Some(entry.compressed_size()),
            crc32: Some(entry.crc32()),
        });

        if let Some(root) = root {
            if directory {
                ensure_directories(root, &relative, &mut directories, limits.max_entries)?;

                copy_exact(&mut entry, &mut io::sink(), 0)?;

                record_entry();
                continue;
            }

            let parent = relative
                .parent()
                .ok_or_else(|| invalid("Invalid relative parent"))?;

            ensure_directories(root, parent, &mut directories, limits.max_entries)?;

            ensure_space(root, bytes)?;

            let mut output = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(root.join(&relative))?;

            copy_exact(&mut entry, &mut space_writer(&mut output, root), bytes)?;

            output.sync_all()?;
        } else if let Some(digests) = digests.as_deref_mut() {
            let mut sink = HashSink::default();

            copy_exact(&mut entry, &mut sink, bytes)?;

            if !directory {
                let name = entries.last().unwrap().name.clone();
                digests.insert(name, sink.finish());
            }
        } else if verify {
            copy_exact(&mut entry, &mut io::sink(), bytes)?;
        }
        if root.is_some() || verify {
            record_entry();
        }
    }

    Ok(ArchiveReport {
        format: ArchiveFormat::Zip,
        archive_bytes,
        total_bytes: budget.bytes(),
        entries,
        integrity: if verify || root.is_some() {
            IntegrityStatus::ChecksumVerified
        } else {
            IntegrityStatus::NotChecked
        },
    })
}

pub(super) fn validate_created_zip(file: &mut fs::File, limits: ArchiveLimits) -> io::Result<()> {
    let bytes = file.metadata()?.len();

    preflight_zip(file, limits)?;

    let mut archive = ZipArchive::new(file).map_err(io::Error::other)?;

    scan_zip(&mut archive, bytes, limits, None, false, None)?;

    Ok(())
}

fn read_zip_report(
    source: &Path,
    limits: ArchiveLimits,
    verify: bool,
    digests: Option<&mut DigestIndex>,
) -> io::Result<ArchiveReport> {
    let source = std::path::absolute(source)?;

    let (mut file, metadata) = open_checked(&source)?;

    preflight_zip(&mut file, limits)?;

    let mut archive =
        ZipArchive::new(BufReader::with_capacity(64 * 1024, file)).map_err(io::Error::other)?;

    let report = scan_zip(&mut archive, metadata.len(), limits, None, verify, digests)?;

    let file = archive.into_inner().into_inner();

    verify_checked(&source, &file, &metadata)?;

    Ok(report)
}

pub fn inspect_zip(source: &Path, limits: ArchiveLimits) -> io::Result<ArchiveReport> {
    read_zip_report(source, limits, false, None)
}

pub fn verify_zip(source: &Path, limits: ArchiveLimits) -> io::Result<ArchiveReport> {
    read_zip_report(source, limits, true, None)
}

pub fn extract_zip(
    source: &Path,
    destination: &Path,
    limits: ArchiveLimits,
) -> io::Result<ExtractionResult> {
    let source = std::path::absolute(source)?;
    let destination = std::path::absolute(destination)?;

    validate_destination(&destination)?;

    let parent = fs::canonicalize(
        destination
            .parent()
            .ok_or_else(|| invalid("Missing destination parent"))?,
    )?;

    let destination = parent.join(
        destination
            .file_name()
            .ok_or_else(|| invalid("Missing destination name"))?,
    );

    let parent_identity = directory_identity(&parent)?;

    let (mut file, metadata) = open_checked(&source)?;

    preflight_zip(&mut file, limits)?;

    let mut archive =
        ZipArchive::new(BufReader::with_capacity(64 * 1024, file)).map_err(io::Error::other)?;

    let required = {
        let report = scan_zip(&mut archive, metadata.len(), limits, None, false, None)?;

        super::progress::set_totals(report.total_bytes, report.entries.len() as u64);

        report
    }
    .total_bytes;

    ensure_space(&parent, required)?;

    let staging = tempfile::tempdir_in(&parent)?;

    let root = staging.path().join("payload");

    fs::create_dir(&root)?;

    let report = scan_zip(
        &mut archive,
        metadata.len(),
        limits,
        Some(&root),
        true,
        None,
    )?;

    let file = archive.into_inner().into_inner();

    verify_checked(&source, &file, &metadata)?;

    if directory_identity(&parent)? != parent_identity {
        return Err(invalid("Destination directory changed"));
    }

    validate_destination(&destination)?;
    checkpoint()?;

    rename_no_replace(&root, &destination)?;

    Ok(ExtractionResult {
        destination,
        entries: report.entries.len() as u64,
        extracted_bytes: report.total_bytes,
    })
}

pub(super) fn hash_zip(
    source: &Path,
    limits: ArchiveLimits,
    digests: &mut DigestIndex,
) -> io::Result<ArchiveReport> {
    read_zip_report(source, limits, true, Some(digests))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::archive::zip_io::{CompressionLevel, create_zip};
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

    fn extract(source: &Path, destination: &Path) -> io::Result<ExtractionResult> {
        extract_zip(source, destination, ArchiveLimits::default())
    }

    #[test]
    fn extracts_regular_files() {
        let fixture = tempfile::tempdir().unwrap();
        let archive = fixture.path().join("test.zip");
        let destination = fixture.path().join("output");

        make_zip(
            &archive,
            &[("first.txt", b"abc"), ("nested/second.txt", b"xyz")],
        );

        let result = extract(&archive, &destination).unwrap();

        assert_eq!(result.entries, 2);
        assert_eq!(result.extracted_bytes, 6);

        assert_eq!(fs::read(destination.join("first.txt")).unwrap(), b"abc");

        assert_eq!(
            fs::read(destination.join("nested/second.txt")).unwrap(),
            b"xyz"
        );

        assert!(archive.exists());
    }

    #[test]
    fn round_trip_preserves_files_and_directories() {
        let fixture = tempfile::tempdir().unwrap();

        let source = fixture.path().join("documents");
        let archive = fixture.path().join("test.zip");
        let output = fixture.path().join("output");

        fs::create_dir_all(source.join("empty")).unwrap();

        fs::write(source.join("Türkçe.txt"), b"FileWorks").unwrap();

        create_zip(
            std::slice::from_ref(&source),
            &archive,
            CompressionLevel::Balanced,
            ArchiveLimits::default(),
        )
        .unwrap();

        extract(&archive, &output).unwrap();

        assert!(output.join("documents/empty").is_dir());

        assert_eq!(
            fs::read(output.join("documents/Türkçe.txt")).unwrap(),
            b"FileWorks"
        );

        assert!(source.exists());
    }

    #[test]
    fn rejects_existing_destination() {
        let fixture = tempfile::tempdir().unwrap();
        let archive = fixture.path().join("test.zip");
        let output = fixture.path().join("output");

        make_zip(&archive, &[("file.txt", b"new")]);

        fs::create_dir(&output).unwrap();

        fs::write(output.join("file.txt"), b"original").unwrap();

        assert!(extract(&archive, &output).is_err());

        assert_eq!(fs::read(output.join("file.txt")).unwrap(), b"original");
    }

    #[test]
    fn rejects_case_collisions() {
        let fixture = tempfile::tempdir().unwrap();
        let archive = fixture.path().join("test.zip");
        let output = fixture.path().join("output");

        make_zip(&archive, &[("File.txt", b"first"), ("file.txt", b"second")]);

        assert!(extract(&archive, &output).is_err());
        assert!(!output.exists());
    }

    #[test]
    fn rejects_directory_case_collisions() {
        let fixture = tempfile::tempdir().unwrap();
        let archive = fixture.path().join("test.zip");
        let output = fixture.path().join("output");

        make_zip(&archive, &[("Folder/a.txt", b"a"), ("folder/b.txt", b"b")]);

        assert!(extract(&archive, &output).is_err());
        assert!(!output.exists());
    }

    #[test]
    fn rejects_file_directory_conflicts() {
        let fixture = tempfile::tempdir().unwrap();
        let archive = fixture.path().join("test.zip");
        let output = fixture.path().join("output");

        make_zip(
            &archive,
            &[("folder", b"file"), ("folder/nested.txt", b"nested")],
        );

        assert!(extract(&archive, &output).is_err());
        assert!(!output.exists());
    }

    #[test]
    fn rejects_traversal_entries() {
        let fixture = tempfile::tempdir().unwrap();
        let archive = fixture.path().join("test.zip");
        let output = fixture.path().join("output");

        make_zip(&archive, &[("aa/escape.txt", b"escape")]);

        let mut data = fs::read(&archive).unwrap();

        let original = b"aa/escape.txt";
        let replacement = b"../escape.txt";

        let positions: Vec<_> = data
            .windows(original.len())
            .enumerate()
            .filter_map(|(index, window)| (window == original).then_some(index))
            .collect();

        assert_eq!(positions.len(), 2);

        for index in positions {
            data[index..index + original.len()].copy_from_slice(replacement);
        }

        fs::write(&archive, data).unwrap();

        assert!(extract(&archive, &output).is_err());
        assert!(!output.exists());
        assert!(!fixture.path().join("escape.txt").exists());
    }

    #[test]
    fn rejects_oversized_archive() {
        let fixture = tempfile::tempdir().unwrap();
        let archive = fixture.path().join("test.zip");
        let output = fixture.path().join("output");

        make_zip(
            &archive,
            &[("first.txt", b"12345"), ("second.txt", b"67890")],
        );

        let limits = ArchiveLimits {
            max_entries: 10,
            max_file_bytes: 8,
            max_total_bytes: 9,
        };

        assert!(extract_zip(&archive, &output, limits).is_err());

        assert!(!output.exists());
    }

    #[test]
    fn rejects_invalid_archive() {
        let fixture = tempfile::tempdir().unwrap();
        let archive = fixture.path().join("invalid.zip");
        let output = fixture.path().join("output");

        fs::write(&archive, b"Invalid archive").unwrap();

        assert!(extract(&archive, &output).is_err());
        assert!(!output.exists());
    }

    #[test]
    fn rejects_corrupted_file_content() {
        let fixture = tempfile::tempdir().unwrap();
        let archive = fixture.path().join("test.zip");
        let output = fixture.path().join("output");

        let payload = b"FILEWORKS_CRC_TEST_PAYLOAD";

        make_zip(&archive, &[("file.txt", payload)]);

        let mut data = fs::read(&archive).unwrap();

        let index = data
            .windows(payload.len())
            .position(|window| window == payload)
            .unwrap();

        data[index] ^= 0xff;

        fs::write(&archive, data).unwrap();

        assert!(extract(&archive, &output).is_err());
        assert!(!output.exists());
    }

    #[test]
    fn rejects_more_bytes_than_declared() {
        let mut input = &b"abcdef"[..];
        let mut output = Vec::new();

        assert!(copy_exact(&mut input, &mut output, 3).is_err());

        assert_eq!(output, b"abc");
    }

    #[test]
    fn rejects_fewer_bytes_than_declared() {
        let mut input = &b"abc"[..];
        let mut output = Vec::new();

        assert!(copy_exact(&mut input, &mut output, 6).is_err());
    }
}
