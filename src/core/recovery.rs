mod archive;

pub use archive::{
    ArchivePathReport, ArchivePathState, ArchiveRecoveryReport, acknowledge_archive,
    inspect_archive_unresolved,
};

use super::hashing::{HashAlgorithm, hash_reader, open_checked, verify_checked};
use super::journal::{Journal, OperationKind};
use std::fs;
use std::io::{self, Seek};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathState {
    Missing,
    Present { bytes: u64, hash: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryStatus {
    SourceOnly,
    DestinationOnly,
    BothMatching,
    BothDifferent,
    BothMissing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryReport {
    pub operation_id: String,
    pub kind: OperationKind,
    pub expected_bytes: u64,
    pub source: PathState,
    pub destination: PathState,
    pub status: RecoveryStatus,
}

fn inspect_path(path: &Path) -> io::Result<PathState> {
    match fs::symlink_metadata(path) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(PathState::Missing);
        }
        Err(error) => return Err(error),
    }

    let (mut file, metadata) = open_checked(path)?;

    let hash = hash_reader(&mut file, HashAlgorithm::Blake3)?;

    if file.stream_position()? != metadata.len() {
        return Err(io::Error::other(
            "File size changed during recovery inspection",
        ));
    }

    verify_checked(path, &file, &metadata)?;

    Ok(PathState::Present {
        bytes: metadata.len(),
        hash,
    })
}

fn classify(source: &PathState, destination: &PathState) -> RecoveryStatus {
    match (source, destination) {
        (PathState::Missing, PathState::Missing) => RecoveryStatus::BothMissing,

        (PathState::Present { .. }, PathState::Missing) => RecoveryStatus::SourceOnly,

        (PathState::Missing, PathState::Present { .. }) => RecoveryStatus::DestinationOnly,

        (
            PathState::Present {
                bytes: source_bytes,
                hash: source_hash,
            },
            PathState::Present {
                bytes: destination_bytes,
                hash: destination_hash,
            },
        ) => {
            if source_bytes == destination_bytes && source_hash == destination_hash {
                RecoveryStatus::BothMatching
            } else {
                RecoveryStatus::BothDifferent
            }
        }
    }
}

pub fn inspect_unresolved(journal: &Journal, id: &str) -> io::Result<RecoveryReport> {
    let entry = journal.get(id)?;

    if !entry.unresolved() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Operation already finalized",
        ));
    }

    if !matches!(
        entry.start.kind,
        OperationKind::Copy | OperationKind::Move | OperationKind::Rename
    ) {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Recovery inspection is not supported for this operation",
        ));
    }

    let destination_path = entry.start.destination.as_ref().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "Missing destination in journal")
    })?;

    let source = inspect_path(&entry.start.source)?;
    let destination = inspect_path(destination_path)?;

    let status = classify(&source, &destination);

    Ok(RecoveryReport {
        operation_id: entry.start.id,
        kind: entry.start.kind,
        expected_bytes: entry.start.bytes,
        source,
        destination,
        status,
    })
}
