use super::{CompareContext, CompareError, CompareResult};
use crate::core::hashing::{BUFFER_SIZE, open_checked, verify_checked};
use crate::core::identity::{FileFingerprint, FileIdentity, identity_from_handle};
use std::fs::{File, Metadata};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

const MAX_PATH_BYTES: usize = 128 * 1024;

pub(super) fn validate_path(path: &Path) -> CompareResult<()> {
    let bytes = path.as_os_str().as_encoded_bytes();
    if !path.is_absolute() || bytes.len() > MAX_PATH_BYTES || bytes.contains(&0) {
        return Err(CompareError::InvalidInput(
            "Invalid absolute comparison path",
        ));
    }
    for part in path.components() {
        if matches!(part, Component::ParentDir) {
            return Err(CompareError::InvalidInput(
                "Parent path components are not supported",
            ));
        }
        #[cfg(windows)]
        if let Component::Normal(name) = part {
            let name = name.to_string_lossy();
            if name.contains(':') || name.ends_with('.') || name.ends_with(' ') {
                return Err(CompareError::InvalidInput(
                    "Ambiguous Windows comparison path",
                ));
            }
        }
    }
    Ok(())
}

fn open_regular(path: &Path) -> CompareResult<(File, Metadata)> {
    if let Some(parent) = path.parent() {
        crate::core::operations::validate_parent(parent)?;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        let attributes = std::fs::symlink_metadata(path)?.file_attributes();
        if crate::core::storage::windows_attributes_require_skip(attributes) {
            return Err(CompareError::InvalidInput("Offline or reparse-point file"));
        }
    }
    let (file, metadata) = open_checked(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if crate::core::storage::windows_attributes_require_skip(metadata.file_attributes()) {
            return Err(CompareError::InvalidInput("Offline or reparse-point file"));
        }
    }
    Ok((file, metadata))
}

/// Observed metadata and identity, not a filesystem snapshot or a content proof.
/// All inputs are read-only. External mutation races cannot be eliminated by this type.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FileSnapshot {
    path: PathBuf,
    identity: FileIdentity,
    bytes: u64,
    modified: SystemTime,
}

impl FileSnapshot {
    pub fn capture(path: impl AsRef<Path>, context: &mut CompareContext) -> CompareResult<Self> {
        context.record_entry()?;
        let path = path.as_ref();
        validate_path(path)?;
        let (file, metadata) = open_regular(path)?;
        let snapshot = Self {
            path: path.to_path_buf(),
            identity: identity_from_handle(&file)?,
            bytes: metadata.len(),
            modified: metadata.modified()?,
        };
        snapshot.verify_handle(&file, &metadata)?;
        context.check_cancelled()?;
        Ok(snapshot)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn identity(&self) -> &FileIdentity {
        &self.identity
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    pub fn modified(&self) -> SystemTime {
        self.modified
    }

    fn matches_handle(&self, file: &File, metadata: &Metadata) -> CompareResult<()> {
        if metadata.len() != self.bytes
            || metadata.modified()? != self.modified
            || identity_from_handle(file)? != self.identity
        {
            return Err(CompareError::SnapshotChanged);
        }
        Ok(())
    }

    pub(super) fn verify_handle(&self, file: &File, before: &Metadata) -> CompareResult<()> {
        self.matches_handle(file, before)?;
        verify_checked(&self.path, file, before)?;
        let (current, metadata) = open_regular(&self.path)?;
        self.matches_handle(&current, &metadata)?;
        verify_checked(&self.path, &current, &metadata)?;
        self.matches_handle(file, &file.metadata()?)
    }

    pub fn verify(&self, context: &CompareContext) -> CompareResult<()> {
        context.check_cancelled()?;
        let (file, metadata) = open_regular(&self.path)?;
        self.verify_handle(&file, &metadata)?;
        context.check_cancelled()
    }

    /// Hash exactly the observed length using bounded reads and BLAKE3.
    /// Metadata/identity are checked again before returning a fingerprint.
    pub fn fingerprint(&self, context: &mut CompareContext) -> CompareResult<FileFingerprint> {
        context.require_read_budget(self.bytes)?;
        let (mut file, metadata) = open_regular(&self.path)?;
        self.matches_handle(&file, &metadata)?;
        let mut hasher = blake3::Hasher::new();
        let mut remaining = self.bytes;
        let mut buffer = vec![0u8; remaining.min(BUFFER_SIZE as u64) as usize];
        while remaining > 0 {
            context.check_cancelled()?;
            let count = remaining.min(BUFFER_SIZE as u64) as usize;
            let read = match file.read(&mut buffer[..count]) {
                Ok(0) => return Err(CompareError::SnapshotChanged),
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error.into()),
            };
            context.account_read(read as u64)?;
            hasher.update(&buffer[..read]);
            remaining -= read as u64;
        }
        self.verify_handle(&file, &metadata)?;
        context.check_cancelled()?;
        Ok(FileFingerprint {
            identity: self.identity.clone(),
            bytes: self.bytes,
            hash: hasher.finalize().to_hex().to_string(),
        })
    }
}

impl FileSnapshot {
    pub(super) fn open_for_comparison(&self) -> CompareResult<(File, Metadata)> {
        let (file, metadata) = open_regular(&self.path)?;
        self.verify_handle(&file, &metadata)?;
        Ok((file, metadata))
    }
}
