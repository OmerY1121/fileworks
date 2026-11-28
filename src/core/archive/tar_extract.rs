use super::content::{DigestIndex, HashSink};
use super::disk_space::{ensure_space, space_writer};
use super::inspection::{ArchiveEntryInfo, ArchiveReport, IntegrityStatus, PathIndex};
use super::progress::{checkpoint, copy_stream, record_entry};
use super::safety::check_expansion;
use super::zip_extract::{ExtractionResult, ensure_directories};
use super::{ArchiveBudget, ArchiveFormat, ArchiveLimits, invalid};

use crate::core::directory_move::directory_identity;
use crate::core::hashing::{open_checked, verify_checked};
use crate::core::moving::rename_no_replace;
use crate::core::operations::validate_destination;

use flate2::read::MultiGzDecoder;
use tar::Header;

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, BufReader, Read};
use std::path::Path;

const BLOCK_SIZE: usize = 512;
const MAX_TRAILING_PADDING: u64 = 1024 * 1024;

pub(super) fn verify_header(header: &Header) -> io::Result<()> {
    let calculated: u32 = header
        .as_bytes()
        .iter()
        .enumerate()
        .map(|(index, byte)| {
            if (148..156).contains(&index) {
                32
            } else {
                u32::from(*byte)
            }
        })
        .sum();

    if calculated != header.cksum()? {
        return Err(invalid("Invalid TAR header checksum"));
    }

    if header.as_ustar().is_none() && header.as_gnu().is_none() {
        return Err(invalid("Unsupported TAR header format"));
    }

    Ok(())
}

fn verify_end(reader: &mut impl Read) -> io::Result<()> {
    let mut block = [0_u8; BLOCK_SIZE];

    reader.read_exact(&mut block)?;

    if block.iter().any(|&byte| byte != 0) {
        return Err(invalid("Invalid TAR end marker"));
    }

    let mut total = 0_u64;
    let mut buffer = [0_u8; 8192];

    loop {
        checkpoint()?;
        let count = reader.read(&mut buffer)?;

        if count == 0 {
            break;
        }

        total += count as u64;

        if total > MAX_TRAILING_PADDING {
            return Err(invalid("Excessive TAR trailing padding"));
        }

        if buffer[..count].iter().any(|&byte| byte != 0) {
            return Err(invalid("Unexpected data after TAR end"));
        }
    }

    if !total.is_multiple_of(BLOCK_SIZE as u64) {
        return Err(invalid("Invalid TAR padding length"));
    }

    Ok(())
}

fn scan_tar(
    reader: &mut impl Read,
    format: ArchiveFormat,
    archive_bytes: u64,
    limits: ArchiveLimits,
    root: Option<&Path>,
    mut digests: Option<&mut DigestIndex>,
) -> io::Result<ArchiveReport> {
    let mut budget = ArchiveBudget::new(limits);
    let mut path_index = PathIndex::default();
    let mut directories = HashMap::new();
    let mut entries = Vec::new();

    loop {
        checkpoint()?;
        let mut block = [0_u8; BLOCK_SIZE];

        reader.read_exact(&mut block)?;

        if block.iter().all(|&byte| byte == 0) {
            verify_end(reader)?;
            break;
        }

        let header = Header::from_byte_slice(&block);

        verify_header(header)?;

        let directory = match block[156] {
            b'5' => true,
            b'0' | 0 => false,
            _ => {
                return Err(invalid("Unsupported TAR entry type"));
            }
        };

        if block[..100].contains(&b'\\')
            || (header.as_ustar().is_some() && block[345..500].contains(&b'\\'))
        {
            return Err(invalid("Unsafe TAR filename"));
        }

        let path_bytes = header.path_bytes();

        let name = std::str::from_utf8(path_bytes.as_ref())
            .map_err(|_| invalid("Invalid TAR filename encoding"))?;

        let relative = path_index.register(name, directory, limits.max_entries)?;

        let bytes = header.entry_size()?;

        if directory && bytes != 0 {
            return Err(invalid("Invalid TAR directory size"));
        }

        budget.reserve_entry(bytes)?;

        if format == ArchiveFormat::TarGz {
            check_expansion(archive_bytes, budget.bytes())?;
        }

        entries.push(ArchiveEntryInfo {
            name: name.to_owned(),
            directory,
            original_bytes: bytes,
            compressed_bytes: if format == ArchiveFormat::Tar {
                Some(bytes)
            } else {
                None
            },
            crc32: None,
        });

        if directory {
            if let Some(root) = root {
                ensure_directories(root, &relative, &mut directories, limits.max_entries)?;
            }

            record_entry();
            continue;
        }

        let copied = if let Some(root) = root {
            let parent = relative
                .parent()
                .ok_or_else(|| invalid("Invalid TAR parent path"))?;

            ensure_directories(root, parent, &mut directories, limits.max_entries)?;

            ensure_space(root, bytes)?;

            let mut output = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(root.join(&relative))?;

            let copied = copy_stream(
                &mut (&mut *reader).take(bytes),
                &mut space_writer(&mut output, root),
            )?;

            output.sync_all()?;

            copied
        } else if let Some(digests) = digests.as_deref_mut() {
            let mut sink = HashSink::default();

            let copied = copy_stream(&mut (&mut *reader).take(bytes), &mut sink)?;

            digests.insert(name.to_owned(), sink.finish());

            copied
        } else {
            copy_stream(&mut (&mut *reader).take(bytes), &mut io::sink())?
        };

        if copied != bytes {
            return Err(invalid("Truncated TAR entry"));
        }

        let padding = (BLOCK_SIZE as u64 - bytes % BLOCK_SIZE as u64) % BLOCK_SIZE as u64;

        let mut padding_buffer = [0_u8; BLOCK_SIZE];

        reader.read_exact(&mut padding_buffer[..padding as usize])?;

        if padding_buffer[..padding as usize]
            .iter()
            .any(|&byte| byte != 0)
        {
            return Err(invalid("Invalid TAR entry padding"));
        }
        record_entry();
    }

    Ok(ArchiveReport {
        format,
        archive_bytes,
        total_bytes: budget.bytes(),
        entries,
        integrity: match format {
            ArchiveFormat::TarGz => IntegrityStatus::ChecksumVerified,
            _ => IntegrityStatus::StructureOnly,
        },
    })
}

fn scan_source(
    input: &mut fs::File,
    format: ArchiveFormat,
    archive_bytes: u64,
    limits: ArchiveLimits,
    root: Option<&Path>,
    digests: Option<&mut DigestIndex>,
) -> io::Result<ArchiveReport> {
    match format {
        ArchiveFormat::Tar => {
            let mut buffered = BufReader::with_capacity(64 * 1024, input);

            scan_tar(&mut buffered, format, archive_bytes, limits, root, digests)
        }

        ArchiveFormat::TarGz => {
            let mut decoder = MultiGzDecoder::new(input);

            scan_tar(&mut decoder, format, archive_bytes, limits, root, digests)
        }

        _ => Err(invalid("Unsupported TAR format")),
    }
}

fn read_tar_report(
    source: &Path,
    format: ArchiveFormat,
    limits: ArchiveLimits,
    digests: Option<&mut DigestIndex>,
) -> io::Result<ArchiveReport> {
    let source = std::path::absolute(source)?;

    let (mut input, metadata) = open_checked(&source)?;

    let report = scan_source(&mut input, format, metadata.len(), limits, None, digests)?;

    verify_checked(&source, &input, &metadata)?;

    Ok(report)
}

pub fn inspect_tar(
    source: &Path,
    format: ArchiveFormat,
    limits: ArchiveLimits,
) -> io::Result<ArchiveReport> {
    read_tar_report(source, format, limits, None)
}

pub(super) fn hash_tar(
    source: &Path,
    format: ArchiveFormat,
    limits: ArchiveLimits,
    digests: &mut DigestIndex,
) -> io::Result<ArchiveReport> {
    read_tar_report(source, format, limits, Some(digests))
}

pub fn verify_tar(
    source: &Path,
    format: ArchiveFormat,
    limits: ArchiveLimits,
) -> io::Result<ArchiveReport> {
    inspect_tar(source, format, limits)
}

pub fn extract_tar(
    source: &Path,
    destination: &Path,
    format: ArchiveFormat,
    limits: ArchiveLimits,
) -> io::Result<ExtractionResult> {
    if !matches!(format, ArchiveFormat::Tar | ArchiveFormat::TarGz) {
        return Err(invalid("Unsupported TAR input format"));
    }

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

    let (mut input, metadata) = open_checked(&source)?;

    ensure_space(&parent, 0)?;

    let staging = tempfile::tempdir_in(&parent)?;
    let root = staging.path().join("payload");

    fs::create_dir(&root)?;

    let report = scan_source(
        &mut input,
        format,
        metadata.len(),
        limits,
        Some(&root),
        None,
    )?;

    verify_checked(&source, &input, &metadata)?;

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

#[cfg(test)]
mod tests;
