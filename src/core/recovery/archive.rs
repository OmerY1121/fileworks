use crate::core::journal::{Journal, OperationKind, OperationOutcome};

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArchivePathState {
    Missing,
    File { bytes: u64 },
    Directory,
    LinkOrReparsePoint,
    Other,
    Unavailable { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchivePathReport {
    pub path: PathBuf,
    pub state: ArchivePathState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveRecoveryReport {
    pub operation_id: String,
    pub kind: OperationKind,
    pub inputs: Vec<ArchivePathReport>,
    pub destination: Option<ArchivePathReport>,
    pub read_only_operation: bool,
    pub completion_verified: bool,
}

fn is_link(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        metadata.file_type().is_symlink() || metadata.file_attributes() & 0x400 != 0
    }

    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

pub(super) fn inspect_path(path: &Path) -> ArchivePathState {
    if !path.is_absolute() {
        return ArchivePathState::Unavailable {
            reason: "Absolute path required".into(),
        };
    }

    if path
        .components()
        .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return ArchivePathState::Unavailable {
            reason: "Parent path traversal is not supported".into(),
        };
    }

    let ancestors: Vec<_> = path.ancestors().collect();

    // Inspect ancestors first so links are not deliberately followed.
    for ancestor in ancestors.iter().rev() {
        let metadata = match fs::symlink_metadata(ancestor) {
            Ok(metadata) => metadata,

            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return ArchivePathState::Missing;
            }

            Err(error) => {
                return ArchivePathState::Unavailable {
                    reason: error.to_string(),
                };
            }
        };

        if is_link(&metadata) {
            return ArchivePathState::LinkOrReparsePoint;
        }

        if *ancestor != path && !metadata.is_dir() {
            return ArchivePathState::Unavailable {
                reason: "Path ancestor is not a directory".into(),
            };
        }

        if *ancestor == path {
            return if metadata.is_file() {
                ArchivePathState::File {
                    bytes: metadata.len(),
                }
            } else if metadata.is_dir() {
                ArchivePathState::Directory
            } else {
                ArchivePathState::Other
            };
        }
    }

    ArchivePathState::Unavailable {
        reason: "Unable to inspect path".into(),
    }
}

fn path_report(path: &Path) -> ArchivePathReport {
    ArchivePathReport {
        path: path.to_path_buf(),
        state: inspect_path(path),
    }
}

pub fn inspect_archive_unresolved(
    journal: &Journal,
    id: &str,
) -> io::Result<ArchiveRecoveryReport> {
    let entry = journal.get(id)?;

    if !entry.unresolved() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Operation already finalized",
        ));
    }

    if !entry.start.kind.is_archive() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Not an archive operation",
        ));
    }

    let read_only_operation = !matches!(
        entry.start.kind,
        OperationKind::ArchiveCreate
            | OperationKind::ArchiveExtract
            | OperationKind::ArchiveManifestCreate
    );

    let inputs = if entry.start.archive_inputs.is_empty() {
        vec![path_report(&entry.start.source)]
    } else {
        entry
            .start
            .archive_inputs
            .iter()
            .map(|path| path_report(path))
            .collect()
    };

    let destination = entry.start.destination.as_deref().map(path_report);

    Ok(ArchiveRecoveryReport {
        operation_id: entry.start.id,
        kind: entry.start.kind,
        inputs,
        destination,
        read_only_operation,
        completion_verified: false,
    })
}

pub fn acknowledge_archive(journal: &Journal, id: &str) -> io::Result<()> {
    let entry = journal.get(id)?;

    if !entry.unresolved() || !entry.start.kind.is_archive() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "No unresolved archive operation to acknowledge",
        ));
    }

    journal.finish(
        id,
        OperationOutcome::Unconfirmed,
        None,
        Some(
            "Unresolved archive record acknowledged by the user. \
             Original operation outcome remains unverified. \
             No source, destination or temporary files were modified."
                .into(),
        ),
    )
}
