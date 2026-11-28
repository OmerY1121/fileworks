use super::detection::{FormatDetection, detect_archive};
use super::disk_space::RESERVED_BYTES;
use super::gzip_io::inspect_gzip;
use super::inspection::ArchiveReport;
use super::tar_extract::inspect_tar;
use super::zip_extract::inspect_zip;
use super::{ArchiveFormat, ArchiveLimits, invalid};

use crate::core::directory_move::directory_identity;
use crate::core::operations::validate_destination;

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DestinationStatus {
    Available,
    ExistingFile,
    ExistingDirectory,
    ExistingLink,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpaceEstimate {
    pub required_bytes: u64,
    pub available_bytes: u64,
    pub reserved_bytes: u64,
}

impl SpaceEstimate {
    pub fn usable_bytes(&self) -> u64 {
        self.available_bytes.saturating_sub(self.reserved_bytes)
    }

    pub fn missing_bytes(&self) -> u64 {
        self.required_bytes
            .saturating_add(self.reserved_bytes)
            .saturating_sub(self.available_bytes)
    }

    pub fn sufficient(&self) -> bool {
        self.available_bytes >= self.reserved_bytes && self.required_bytes <= self.usable_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractionSimulation {
    pub destination: PathBuf,
    pub destination_status: DestinationStatus,
    pub detection: FormatDetection,
    pub archive: ArchiveReport,
    pub planned_files: usize,
    pub planned_directories: usize,
    pub space: SpaceEstimate,
}

impl ExtractionSimulation {
    pub fn can_attempt_extraction(&self) -> bool {
        self.destination_status == DestinationStatus::Available && self.space.sufficient()
    }
}

fn destination_status(path: &Path) -> io::Result<DestinationStatus> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,

        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(DestinationStatus::Available);
        }

        Err(error) => return Err(error),
    };

    if metadata.file_type().is_symlink() {
        return Ok(DestinationStatus::ExistingLink);
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        if metadata.file_attributes() & 0x400 != 0 {
            return Ok(DestinationStatus::ExistingLink);
        }
    }

    if metadata.is_dir() {
        Ok(DestinationStatus::ExistingDirectory)
    } else if metadata.is_file() {
        Ok(DestinationStatus::ExistingFile)
    } else {
        Ok(DestinationStatus::Other)
    }
}

fn count_directories(archive: &ArchiveReport) -> usize {
    if archive.format == ArchiveFormat::Gzip {
        return 0;
    }

    let mut directories = BTreeSet::new();

    for entry in &archive.entries {
        let name = entry.name.trim_end_matches('/');

        for (index, _) in name.match_indices('/') {
            directories.insert(&name[..index]);
        }

        if entry.directory {
            directories.insert(name);
        }
    }

    // Include the new extraction root.
    directories.len() + 1
}

pub fn simulate_extraction(
    source: &Path,
    destination: &Path,
    limits: ArchiveLimits,
) -> io::Result<ExtractionSimulation> {
    let source = std::path::absolute(source)?;
    let destination = std::path::absolute(destination)?;

    let parent = fs::canonicalize(
        destination
            .parent()
            .ok_or_else(|| invalid("Missing destination parent"))?,
    )?;

    directory_identity(&parent)?;

    let destination = parent.join(
        destination
            .file_name()
            .ok_or_else(|| invalid("Missing destination name"))?,
    );

    let status = destination_status(&destination)?;

    if status == DestinationStatus::Available {
        validate_destination(&destination)?;
    }

    let detection = detect_archive(&source)?;

    let format = detection
        .content
        .ok_or_else(|| invalid("Unrecognized archive format"))?;

    let archive = match format {
        ArchiveFormat::Zip => inspect_zip(&source, limits)?,

        ArchiveFormat::Tar | ArchiveFormat::TarGz => inspect_tar(&source, format, limits)?,

        ArchiveFormat::Gzip => inspect_gzip(&source, limits)?,
    };

    let planned_files = archive.file_count();
    let planned_directories = count_directories(&archive);

    let space = SpaceEstimate {
        required_bytes: archive.total_bytes,
        available_bytes: fs2::available_space(&parent)?,
        reserved_bytes: RESERVED_BYTES,
    };

    Ok(ExtractionSimulation {
        destination,
        destination_status: status,
        detection,
        archive,
        planned_files,
        planned_directories,
        space,
    })
}

#[cfg(test)]
mod tests;
