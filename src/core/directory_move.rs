use super::identity::{FileIdentity, identity_from_handle};
use super::journal::{Journal, OperationKind, OperationOutcome};
use super::moving::rename_no_replace;
use super::tracked::TrackedOperation;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectoryMovePlan {
    source: PathBuf,
    destination: PathBuf,
    source_identity: FileIdentity,
    source_parent_identity: FileIdentity,
    destination_parent_identity: FileIdentity,
}

impl DirectoryMovePlan {
    pub fn source(&self) -> &Path {
        &self.source
    }

    pub fn destination(&self) -> &Path {
        &self.destination
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectoryMoveResult {
    pub source: PathBuf,
    pub destination: PathBuf,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn validate_directory(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;

    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(invalid("Expected a regular directory"));
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        if metadata.file_attributes() & 0x400 != 0 {
            return Err(invalid("Directory reparse points are unsupported"));
        }
    }

    Ok(())
}

pub fn directory_identity(path: &Path) -> io::Result<FileIdentity> {
    validate_directory(path)?;

    let mut options = OpenOptions::new();
    options.read(true);

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;

        options.custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW);
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;

        // BACKUP_SEMANTICS | OPEN_REPARSE_POINT
        options.custom_flags(0x02000000 | 0x00200000);
    }

    let directory = options.open(path)?;

    let metadata = directory.metadata()?;

    if !metadata.is_dir() {
        return Err(invalid("Directory changed during inspection"));
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        if metadata.file_attributes() & 0x400 != 0 {
            return Err(invalid("Unexpected directory reparse point"));
        }
    }

    identity_from_handle(&directory)
}

fn ensure_missing(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Destination already exists",
        )),

        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),

        Err(error) => Err(error),
    }
}

pub fn plan_directory_move(
    source: impl AsRef<Path>,
    destination: impl AsRef<Path>,
) -> io::Result<DirectoryMovePlan> {
    let source = std::path::absolute(source)?;
    let destination = std::path::absolute(destination)?;

    if source.file_name().is_none() || destination.file_name().is_none() {
        return Err(invalid("Root directories cannot be moved"));
    }

    let source_parent = source
        .parent()
        .ok_or_else(|| invalid("Missing source parent"))?;

    let destination_parent = destination
        .parent()
        .ok_or_else(|| invalid("Missing destination parent"))?;

    let source_identity = directory_identity(&source)?;

    let source_parent_identity = directory_identity(source_parent)?;

    let destination_parent_identity = directory_identity(destination_parent)?;

    ensure_missing(&destination)?;

    let canonical_source = fs::canonicalize(&source)?;

    let canonical_parent = fs::canonicalize(destination_parent)?;

    if canonical_parent.starts_with(&canonical_source)
        || destination_parent_identity == source_identity
    {
        return Err(invalid("Cannot move a directory into itself"));
    }

    Ok(DirectoryMovePlan {
        source,
        destination,
        source_identity,
        source_parent_identity,
        destination_parent_identity,
    })
}

pub fn execute_directory_move(
    journal: &Journal,
    plan: &DirectoryMovePlan,
) -> io::Result<TrackedOperation<DirectoryMoveResult>> {
    if fs::canonicalize(journal.root())?.starts_with(fs::canonicalize(plan.source())?) {
        return Err(invalid("Journal must be outside the moved directory"));
    }

    let id = journal.begin(
        OperationKind::DirectoryMove,
        plan.source(),
        Some(plan.destination()),
        0,
    )?;

    let result = (|| {
        let current = plan_directory_move(plan.source(), plan.destination())?;

        if &current != plan {
            return Err(invalid("Directory identity changed since planning"));
        }

        // Native no-replacement move.
        // No recursive deletion or cross-volume fallback.
        rename_no_replace(plan.source(), plan.destination())?;

        Ok(DirectoryMoveResult {
            source: plan.source.clone(),
            destination: plan.destination.clone(),
        })
    })();

    let (outcome, message) = match &result {
        Ok(_) => (OperationOutcome::Completed, None),

        Err(error) => (OperationOutcome::Failed, Some(error.to_string())),
    };

    let journal_error = journal.finish(&id, outcome, None, message).err();

    Ok(TrackedOperation {
        operation_id: id,
        result,
        journal_error,
    })
}
