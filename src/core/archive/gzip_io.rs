use super::content::{DigestIndex, HashSink};
use super::disk_space::{ensure_space, space_writer};
use super::output::{write_new_file, write_new_file_with_parent};
use super::progress::{copy_stream, record_entry};
use super::safety::{bounded_output_limit, check_expansion};
use super::zip_extract::{ExtractionResult, copy_exact};
use super::zip_io::{ArchiveResult, CompressionLevel};
use super::{ArchiveBudget, ArchiveLimits, invalid};

use crate::core::hashing::{open_checked, verify_checked};

use flate2::Compression;
use flate2::read::MultiGzDecoder;
use flate2::write::GzEncoder;

use std::io::{self, Read, Write};
use std::path::Path;

pub(super) fn compression_level(level: CompressionLevel) -> Compression {
    match level {
        CompressionLevel::Store => Compression::none(),
        CompressionLevel::Fast => Compression::fast(),
        CompressionLevel::Balanced => Compression::default(),
        CompressionLevel::Maximum => Compression::best(),
    }
}

pub(super) fn copy_bounded(
    reader: &mut impl Read,
    writer: &mut impl Write,
    limit: u64,
) -> io::Result<u64> {
    let copied = copy_stream(&mut (&mut *reader).take(limit), writer)?;

    let mut extra = [0_u8; 1];

    if reader.read(&mut extra)? != 0 {
        return Err(invalid("Decompressed size or expansion limit exceeded"));
    }

    Ok(copied)
}

pub fn create_gzip(
    source: &Path,
    destination: &Path,
    compression: CompressionLevel,
    limits: ArchiveLimits,
) -> io::Result<ArchiveResult> {
    let source = std::path::absolute(source)?;

    let (mut input, metadata) = open_checked(&source)?;

    super::progress::set_totals(metadata.len(), 1);

    let mut budget = ArchiveBudget::new(limits);

    budget.reserve_entry(metadata.len())?;

    let (destination, (), archive_bytes) =
        write_new_file_with_parent(destination, |output, output_parent| {
            let mut encoder = GzEncoder::new(
                space_writer(&mut *output, output_parent),
                compression_level(compression),
            );

            copy_exact(&mut input, &mut encoder, metadata.len())?;

            encoder.finish()?;

            check_expansion(output.metadata()?.len(), budget.bytes())?;

            verify_checked(&source, &input, &metadata)?;

            record_entry();

            Ok(())
        })?;

    Ok(ArchiveResult {
        destination,
        entries: 1,
        original_bytes: budget.bytes(),
        archive_bytes,
    })
}

pub fn extract_gzip(
    source: &Path,
    destination: &Path,
    limits: ArchiveLimits,
) -> io::Result<ExtractionResult> {
    if limits.max_entries == 0 {
        return Err(invalid("Archive entry limit exceeded"));
    }

    let source = std::path::absolute(source)?;
    let destination = std::path::absolute(destination)?;

    let parent = std::fs::canonicalize(
        destination
            .parent()
            .ok_or_else(|| invalid("Missing destination parent"))?,
    )?;

    ensure_space(&parent, 0)?;

    let (mut input, metadata) = open_checked(&source)?;

    let limit = bounded_output_limit(limits, metadata.len());

    let (destination, extracted_bytes, _) = write_new_file(&destination, |output| {
        let bytes = {
            let mut decoder = MultiGzDecoder::new(&mut input);

            copy_bounded(&mut decoder, &mut space_writer(output, &parent), limit)?
        };

        verify_checked(&source, &input, &metadata)?;

        record_entry();

        Ok(bytes)
    })?;

    Ok(ExtractionResult {
        destination,
        entries: 1,
        extracted_bytes,
    })
}

#[cfg(test)]
mod tests;

fn read_gzip_report(
    source: &Path,
    limits: ArchiveLimits,
    digests: Option<&mut DigestIndex>,
) -> io::Result<super::inspection::ArchiveReport> {
    use super::inspection::{ArchiveEntryInfo, ArchiveReport, IntegrityStatus};
    use super::{ArchiveFormat, validate_entry_path};

    if limits.max_entries == 0 {
        return Err(invalid("Archive entry limit exceeded"));
    }

    let source = std::path::absolute(source)?;

    let (mut input, metadata) = open_checked(&source)?;

    let limit = bounded_output_limit(limits, metadata.len());

    let mut sink = HashSink::default();

    let bytes = {
        let mut decoder = MultiGzDecoder::new(&mut input);

        if digests.is_some() {
            copy_bounded(&mut decoder, &mut sink, limit)?
        } else {
            copy_bounded(&mut decoder, &mut io::sink(), limit)?
        }
    };

    verify_checked(&source, &input, &metadata)?;

    record_entry();

    let name = source
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.rsplit_once('.'))
        .filter(|(_, extension)| extension.eq_ignore_ascii_case("gz"))
        .map(|(name, _)| name)
        .filter(|name| validate_entry_path(name, false).is_ok())
        .unwrap_or("data")
        .to_owned();

    if let Some(digests) = digests {
        digests.insert(name.clone(), sink.finish());
    }

    Ok(ArchiveReport {
        format: ArchiveFormat::Gzip,
        archive_bytes: metadata.len(),
        total_bytes: bytes,
        entries: vec![ArchiveEntryInfo {
            name,
            directory: false,
            original_bytes: bytes,
            compressed_bytes: None,
            crc32: None,
        }],
        integrity: IntegrityStatus::ChecksumVerified,
    })
}

pub fn inspect_gzip(
    source: &Path,
    limits: ArchiveLimits,
) -> io::Result<super::inspection::ArchiveReport> {
    read_gzip_report(source, limits, None)
}

pub(super) fn hash_gzip(
    source: &Path,
    limits: ArchiveLimits,
    digests: &mut DigestIndex,
) -> io::Result<super::inspection::ArchiveReport> {
    read_gzip_report(source, limits, Some(digests))
}

pub fn verify_gzip(
    source: &Path,
    limits: ArchiveLimits,
) -> io::Result<super::inspection::ArchiveReport> {
    inspect_gzip(source, limits)
}
