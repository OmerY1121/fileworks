//! Shared guard for ordinary file operations; dedicated storage APIs own private data.
use crate::file_ops::resolve_future_path;
use std::io;
use std::path::Path;

fn prefix(path: &Path, root: &Path) -> bool {
    #[cfg(not(windows))]
    {
        path.starts_with(root)
    }
    #[cfg(windows)]
    {
        let mut parts = path.components();
        root.components().all(|part| {
            parts.next().is_some_and(|next| {
                next.as_os_str()
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&part.as_os_str().to_string_lossy())
            })
        })
    }
}

pub(super) fn protect(root: &Path, path: &Path) -> io::Result<()> {
    if !root.is_absolute() || !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Absolute paths required",
        ));
    }
    let root = resolve_future_path(root)?;
    let path = resolve_future_path(path)?;
    if prefix(&path, &root) || prefix(&root, &path) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Operations involving FileWorks protected data are forbidden",
        ));
    }
    Ok(())
}

pub(super) fn protect_reserved(journal: &Path, path: &Path) -> io::Result<()> {
    protect(journal, path)?;
    let parent = journal
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Missing journal parent"))?;
    for name in [
        "cleanup-recovery",
        "storage-passports.sqlite3",
        "storage-passports.sqlite3-journal",
        "storage-passports.sqlite3-wal",
        "storage-passports.sqlite3-shm",
    ] {
        protect(&parent.join(name), path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn protects_existing_and_future_children() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("app");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("database"), b"private").unwrap();
        for path in [root.join("database"), root.join("future/file")] {
            assert_eq!(
                protect(&root, &path).unwrap_err().kind(),
                io::ErrorKind::PermissionDenied
            );
        }
    }

    #[test]
    fn protects_root_and_ancestor_even_before_creation() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("future-app");
        assert!(protect(&root, &root).is_err());
        assert!(protect(&root, temp.path()).is_err());
        assert!(!root.exists());
    }

    #[test]
    fn unrelated_and_similarly_named_paths_remain_allowed() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("app");
        assert!(protect(&root, &temp.path().join("app-backup/file")).is_ok());
        assert!(protect(&root, &temp.path().join("documents/file")).is_ok());
    }

    #[test]
    fn protects_all_reserved_storage_paths() {
        let temp = tempfile::tempdir().unwrap();
        let journal = temp.path().join("journal");
        for name in [
            "journal/entry",
            "cleanup-recovery/batch/file",
            "storage-passports.sqlite3",
            "storage-passports.sqlite3-journal",
            "storage-passports.sqlite3-wal",
            "storage-passports.sqlite3-shm",
        ] {
            assert!(protect_reserved(&journal, &temp.path().join(name)).is_err());
        }
        assert!(protect_reserved(&journal, &temp.path().join("normal.txt")).is_ok());
    }

    #[test]
    fn relative_paths_are_rejected() {
        let temp = tempfile::tempdir().unwrap();
        assert!(protect(temp.path(), Path::new("relative")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn alias_to_protected_directory_is_rejected() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("app");
        fs::create_dir(&root).unwrap();
        let alias = temp.path().join("alias");
        std::os::unix::fs::symlink(&root, &alias).unwrap();
        assert!(protect(&root, &alias.join("future-file")).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn windows_case_variation_is_protected() {
        let temp = tempfile::tempdir().unwrap();
        assert!(protect(&temp.path().join("App"), &temp.path().join("aPP/file")).is_err());
    }
}
