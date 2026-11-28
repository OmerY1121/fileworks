use super::disk_space::space_writer;
use super::gzip_io::compression_level;
use super::output::write_new_file_with_parent;
use super::progress::{ProgressReader, checkpoint, record_entry};
use super::safety::check_expansion;
use super::zip_io::{ArchiveResult, CompressionLevel, SourcePlan, plan_sources};
use super::{ArchiveFormat, ArchiveLimits, invalid};

use crate::core::directory_move::directory_identity;
use crate::core::hashing::{open_checked, verify_checked};
use crate::core::identity::identity_from_handle;
use crate::core::operations::validate_destination;

use flate2::write::GzEncoder;
use tar::{Builder, EntryType, Header};

use std::fs;
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

fn write_tar<W: Write>(output: W, plan: &SourcePlan) -> io::Result<W> {
    let buffered = BufWriter::with_capacity(64 * 1024, output);

    let mut builder = Builder::new(buffered);

    for entry in &plan.entries {
        checkpoint()?;
        let mut header = Header::new_ustar();

        header.set_uid(0);
        header.set_gid(0);
        header.set_mtime(0);
        header.set_path(&entry.name)?;

        if entry.directory {
            if directory_identity(&entry.path)? != entry.identity {
                return Err(invalid("Source directory changed"));
            }

            header.set_entry_type(EntryType::Directory);
            header.set_mode(0o755);
            header.set_size(0);
            header.set_cksum();

            builder.append(&header, io::empty())?;

            record_entry();
            continue;
        }

        let (mut input, metadata) = open_checked(&entry.path)?;

        if metadata.len() != entry.bytes || identity_from_handle(&input)? != entry.identity {
            return Err(invalid("Source file changed"));
        }

        header.set_entry_type(EntryType::Regular);
        header.set_mode(0o644);
        header.set_size(entry.bytes);
        header.set_cksum();

        let mut limited = (&mut input).take(entry.bytes);

        builder.append(&header, ProgressReader::new(&mut limited))?;

        if limited.limit() != 0 {
            return Err(invalid("Source file became shorter"));
        }

        let mut extra = [0_u8; 1];

        if input.read(&mut extra)? != 0 {
            return Err(invalid("Source file became larger"));
        }

        verify_checked(&entry.path, &input, &metadata)?;

        record_entry();
    }

    for entry in &plan.entries {
        checkpoint()?;
        if entry.directory && directory_identity(&entry.path)? != entry.identity {
            return Err(invalid("Source directory changed"));
        }
    }

    builder.finish()?;
    builder
        .into_inner()?
        .into_inner()
        .map_err(|error| error.into_error())
}

pub fn create_tar(
    sources: &[PathBuf],
    destination: &Path,
    format: ArchiveFormat,
    compression: CompressionLevel,
    limits: ArchiveLimits,
) -> io::Result<ArchiveResult> {
    if !matches!(format, ArchiveFormat::Tar | ArchiveFormat::TarGz) {
        return Err(invalid("Unsupported TAR output format"));
    }

    let destination = std::path::absolute(destination)?;

    validate_destination(&destination)?;

    let parent = fs::canonicalize(
        destination
            .parent()
            .ok_or_else(|| invalid("Missing destination parent"))?,
    )?;

    let parent_identity = directory_identity(&parent)?;

    let plan = plan_sources(sources, Some(&parent), limits)?;

    super::progress::set_totals(plan.budget.bytes(), plan.entries.len() as u64);

    let (destination, (), archive_bytes) =
        write_new_file_with_parent(&destination, |output, output_parent| {
            match format {
                ArchiveFormat::Tar => {
                    write_tar(space_writer(&mut *output, output_parent), &plan)?;
                }

                ArchiveFormat::TarGz => {
                    let encoder = GzEncoder::new(
                        space_writer(&mut *output, output_parent),
                        compression_level(compression),
                    );

                    write_tar(encoder, &plan)?.finish()?;

                    check_expansion(output.metadata()?.len(), plan.budget.bytes())?;
                }

                _ => return Err(invalid("Invalid TAR format")),
            }

            if directory_identity(&parent)? != parent_identity {
                return Err(invalid("Destination directory changed"));
            }

            Ok(())
        })?;

    Ok(ArchiveResult {
        destination,
        entries: plan.budget.entries(),
        original_bytes: plan.budget.bytes(),
        archive_bytes,
    })
}

#[cfg(test)]
mod tests;
