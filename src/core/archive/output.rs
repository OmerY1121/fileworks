use super::disk_space::ensure_space;
use super::invalid;
use super::progress::checkpoint;
use crate::core::directory_move::directory_identity;
use crate::core::operations::validate_destination;

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;

pub(super) fn write_new_file<T>(
    destination: &Path,
    operation: impl FnOnce(&mut File) -> io::Result<T>,
) -> io::Result<(PathBuf, T, u64)> {
    write_new_file_with_parent(destination, |output, _| operation(output))
}

pub(super) fn write_new_file_with_parent<T>(
    destination: &Path,
    operation: impl FnOnce(&mut File, &Path) -> io::Result<T>,
) -> io::Result<(PathBuf, T, u64)> {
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
            .ok_or_else(|| invalid("Missing destination filename"))?,
    );

    let parent_identity = directory_identity(&parent)?;

    match fs::symlink_metadata(&destination) {
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Archive destination already exists",
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }

    checkpoint()?;
    ensure_space(&parent, 0)?;

    let mut temporary = NamedTempFile::new_in(&parent)?;

    let result = operation(temporary.as_file_mut(), &parent)?;

    temporary.as_file().sync_all()?;

    let bytes = temporary.as_file().metadata()?.len();

    if directory_identity(&parent)? != parent_identity {
        return Err(invalid("Destination directory changed"));
    }

    validate_destination(&destination)?;
    ensure_space(&parent, 0)?;
    checkpoint()?;

    temporary
        .persist_noclobber(&destination)
        .map_err(|error| error.error)?;

    Ok((destination, result, bytes))
}
