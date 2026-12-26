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
    write_new_file_checked(destination, operation, |_| Ok(()))
}

pub(crate) fn write_new_file_checked<T>(
    destination: &Path,
    operation: impl FnOnce(&mut File, &Path) -> io::Result<T>,
    before_publish: impl FnOnce(&Path) -> io::Result<()>,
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

    // The callback can outlive the name we created. Do not unlink a replacement.
    temporary.disable_cleanup(true);
    let prepared = (|| {
        let result = operation(temporary.as_file_mut(), &parent)?;

        temporary.as_file().sync_all()?;

        let bytes = temporary.as_file().metadata()?.len();

        if directory_identity(&parent)? != parent_identity {
            return Err(invalid("Destination directory changed"));
        }

        validate_destination(&destination)?;
        ensure_space(&parent, 0)?;
        checkpoint()?;
        before_publish(&parent)?;

        Ok::<_, io::Error>((result, bytes))
    })();

    crate::core::operations::validate_parent(&parent)?;
    if directory_identity(&parent)? != parent_identity
        || crate::core::identity::identity_from_handle(temporary.as_file())?
            != crate::core::identity::file_identity(temporary.path())?
    {
        return Err(invalid("Archive staging file changed"));
    }
    temporary.disable_cleanup(false);
    let (result, bytes) = prepared?;
    temporary
        .persist_noclobber(&destination)
        .map_err(|error| error.error)?;

    Ok((destination, result, bytes))
}

#[cfg(test)]
mod staging_tests {
    use super::*;

    #[test]
    fn failed_writer_removes_its_own_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("failed.zip");
        let result = write_new_file(&target, |_| Err::<(), _>(io::Error::other("writer failed")));
        assert!(result.is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn late_destination_is_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("existing.zip");
        let result = write_new_file(&target, |_| fs::write(&target, b"original"));
        assert!(result.is_err());
        assert_eq!(fs::read(&target).unwrap(), b"original");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn foreign_staging_name_is_neither_published_nor_removed() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("archive.zip");
        let mut foreign = PathBuf::new();
        let result = write_new_file(&target, |_| {
            foreign = fs::read_dir(dir.path())?.next().unwrap()?.path();
            fs::rename(&foreign, dir.path().join("original"))?;
            fs::write(&foreign, b"foreign")
        });
        assert!(result.is_err());
        assert!(!target.exists());
        assert_eq!(fs::read(foreign).unwrap(), b"foreign");
    }
}
