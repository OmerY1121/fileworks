use super::hashing::{HashAlgorithm, hash_reader, open_checked, verify_checked};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{self, Seek};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FileIdentity {
    Unix { device: u64, inode: u64 },
    Windows { volume: u64, file_id: [u8; 16] },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileFingerprint {
    pub identity: FileIdentity,
    pub bytes: u64,
    pub hash: String,
}

#[cfg(unix)]
pub(super) fn identity_from_handle(file: &File) -> io::Result<FileIdentity> {
    use std::os::unix::fs::MetadataExt;

    let metadata = file.metadata()?;

    Ok(FileIdentity::Unix {
        device: metadata.dev(),
        inode: metadata.ino(),
    })
}

#[cfg(windows)]
pub(super) fn identity_from_handle(file: &File) -> io::Result<FileIdentity> {
    use std::mem::MaybeUninit;
    use std::os::windows::io::AsRawHandle;

    use windows_sys::Win32::Storage::FileSystem::{FileIdInfo, GetFileInformationByHandleEx};

    #[repr(C)]
    struct NativeFileId {
        volume: u64,
        identifier: [u8; 16],
    }

    let mut info = MaybeUninit::<NativeFileId>::uninit();

    // The buffer matches the FILE_ID_INFO layout.
    let result = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            info.as_mut_ptr().cast(),
            std::mem::size_of::<NativeFileId>() as u32,
        )
    };

    if result == 0 {
        return Err(io::Error::last_os_error());
    }

    // The API initialized the buffer successfully.
    let info = unsafe { info.assume_init() };

    Ok(FileIdentity::Windows {
        volume: info.volume,
        file_id: info.identifier,
    })
}

#[cfg(not(any(unix, windows)))]
pub(super) fn identity_from_handle(_file: &File) -> io::Result<FileIdentity> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "File identity is not supported",
    ))
}

pub fn file_identity(path: impl AsRef<Path>) -> io::Result<FileIdentity> {
    let path = path.as_ref();

    let (file, metadata) = open_checked(path)?;
    let identity = identity_from_handle(&file)?;

    verify_checked(path, &file, &metadata)?;

    Ok(identity)
}

pub fn fingerprint_file(path: impl AsRef<Path>) -> io::Result<FileFingerprint> {
    let path = path.as_ref();

    let (mut file, metadata) = open_checked(path)?;

    let identity = identity_from_handle(&file)?;

    let hash = hash_reader(&mut file, HashAlgorithm::Blake3)?;

    if file.stream_position()? != metadata.len() {
        return Err(io::Error::other("File size changed during fingerprinting"));
    }

    verify_checked(path, &file, &metadata)?;

    if file_identity(path)? != identity {
        return Err(io::Error::other("File identity changed"));
    }

    Ok(FileFingerprint {
        identity,
        bytes: metadata.len(),
        hash,
    })
}
