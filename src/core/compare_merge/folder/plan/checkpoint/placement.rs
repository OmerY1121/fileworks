//! Read-only selection of an approved same-volume retention location.
//! This does not create directories or authorize cross-volume execution.
use super::super::DirectorySnapshot;
use crate::core::compare_merge::{CompareContext, CompareError, CompareResult};
use crate::core::identity::FileIdentity;
use std::fs;
use std::path::Path;

pub(super) fn same_volume(a: &FileIdentity, b: &FileIdentity) -> bool {
    match (a, b) {
        (FileIdentity::Unix { device: a, .. }, FileIdentity::Unix { device: b, .. }) => a == b,
        (FileIdentity::Windows { volume: a, .. }, FileIdentity::Windows { volume: b, .. }) => {
            a == b
        }
        _ => false,
    }
}
/// Identify the nearest existing destination parent. Missing descendants are
/// allowed for planned directory creation; other errors must fail closed.
pub(super) fn destination_parent_identity(
    destination: &Path,
    ctx: &CompareContext,
) -> CompareResult<FileIdentity> {
    let mut ancestor = destination
        .parent()
        .ok_or(CompareError::InvalidInput("Missing execution parent"))?;
    loop {
        ctx.check_cancelled()?;
        match fs::symlink_metadata(ancestor) {
            Ok(_) => return Ok(DirectorySnapshot::capture(ancestor, ctx)?.identity),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                ancestor = ancestor
                    .parent()
                    .ok_or(CompareError::InvalidInput("Missing execution parent"))?;
            }
            Err(error) => return Err(error.into()),
        }
    }
}

/// Candidates must already have passed location, identity and access checks.
/// A match is a volume mapping, not authorization to write to a directory.
pub(super) fn select_checkpoint(
    destination: &FileIdentity,
    candidates: &[FileIdentity],
) -> CompareResult<usize> {
    candidates
        .iter()
        .position(|candidate| same_volume(destination, candidate))
        .ok_or(CompareError::InvalidInput(
            "Rollback retention requires the same filesystem for every destination",
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::compare_merge::CompareOptions;
    use crate::core::storage::ScanCancellation;

    fn context() -> CompareContext {
        CompareContext::new(CompareOptions::default(), ScanCancellation::new())
    }

    fn unix(device: u64, inode: u64) -> FileIdentity {
        FileIdentity::Unix { device, inode }
    }

    fn windows(volume: u64, id: u8) -> FileIdentity {
        FileIdentity::Windows {
            volume,
            file_id: [id; 16],
        }
    }

    #[test]
    fn selects_matching_unix_device_not_inode() {
        assert_eq!(
            select_checkpoint(&unix(2, 7), &[unix(1, 7), unix(2, 9)]).unwrap(),
            1
        );
    }

    #[test]
    fn selects_matching_windows_volume_not_file_id() {
        assert_eq!(
            select_checkpoint(&windows(4, 8), &[windows(3, 8), windows(4, 9)]).unwrap(),
            1
        );
    }

    #[test]
    fn rejects_unmapped_and_mixed_platform_volumes() {
        assert!(select_checkpoint(&unix(1, 7), &[windows(1, 7), unix(2, 7)]).is_err());
        assert!(select_checkpoint(&windows(1, 7), &[]).is_err());
    }

    #[test]
    fn missing_destination_parents_resolve_without_creation() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let missing = root.join("new").join("nested");
        let ctx = context();
        let actual = destination_parent_identity(&missing.join("file"), &ctx).unwrap();
        assert_eq!(
            actual,
            DirectorySnapshot::capture(&root, &ctx).unwrap().identity
        );
        assert!(!missing.exists());
    }

    #[test]
    fn existing_file_cannot_be_a_destination_parent() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let file = root.join("not-directory");
        fs::write(&file, b"original").unwrap();
        assert!(destination_parent_identity(&file.join("child"), &context()).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"original");
    }
}
