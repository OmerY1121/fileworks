use crate::core::hashing::{open_checked, verify_checked};
use crate::core::identity::{FileIdentity, file_identity, identity_from_handle};
use crate::core::metadata::FileMetadata;
use crate::core::scanner::FileEntry;
use std::ffi::OsStr;
use std::fs::{File, Metadata};
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum FileCategory {
    Image,
    Video,
    Audio,
    Document,
    Archive,
    Application,
    Code,
    Other,
}

pub fn classify_file(path: &Path) -> FileCategory {
    let extension = path
        .extension()
        .and_then(OsStr::to_str)
        .unwrap_or_default()
        .to_ascii_lowercase();

    match extension.as_str() {
        "jpg" | "jpeg" | "png" | "webp" | "bmp" | "gif" | "tiff" | "tif" | "heic" | "svg" => {
            FileCategory::Image
        }
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" | "m4v" => FileCategory::Video,
        "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" | "opus" => FileCategory::Audio,
        "pdf" | "doc" | "docx" | "txt" | "rtf" | "xls" | "xlsx" | "ppt" | "pptx" | "csv"
        | "odt" => FileCategory::Document,
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "bz2" | "zst" => FileCategory::Archive,
        "exe" | "msi" | "dll" | "msix" | "appx" => FileCategory::Application,
        "rs" | "py" | "js" | "ts" | "html" | "css" | "c" | "cpp" | "h" | "java" | "json"
        | "toml" | "yaml" | "yml" | "sh" | "ps1" | "sql" => FileCategory::Code,
        _ => FileCategory::Other,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageFileMetadata {
    pub path: PathBuf,
    pub identity: FileIdentity,
    pub category: FileCategory,
    pub logical_bytes: u64,
    pub allocated_bytes: Option<u64>,
    pub metadata: FileMetadata,
}

pub fn read_storage_metadata(path: impl AsRef<Path>) -> io::Result<StorageFileMetadata> {
    let path = path.as_ref();
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        let attributes = std::fs::symlink_metadata(path)?.file_attributes();

        if super::windows_attributes_require_skip(attributes) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Offline or reparse-point file is excluded",
            ));
        }
    }

    let (file, metadata) = open_checked(path)?;

    let identity = identity_from_handle(&file)?;
    let allocation = allocated_bytes(&file, &metadata);

    verify_checked(path, &file, &metadata)?;

    if file_identity(path)? != identity {
        return Err(io::Error::other(
            "File identity changed during metadata inspection",
        ));
    }

    Ok(StorageFileMetadata {
        path: path.to_path_buf(),
        identity,
        category: classify_file(path),
        logical_bytes: metadata.len(),
        allocated_bytes: allocation,
        metadata: FileMetadata::from_fs(path, &metadata),
    })
}

/// Refresh a scanner entry without accepting known stale metadata.
pub fn inspect_scanned_file(entry: &FileEntry) -> io::Result<StorageFileMetadata> {
    let current = read_storage_metadata(&entry.path)?;

    if current.logical_bytes != entry.size
        || current.metadata.modified != entry.metadata.modified
        || current.metadata.created != entry.metadata.created
    {
        return Err(io::Error::other("File changed since storage scan"));
    }

    Ok(current)
}

#[cfg(unix)]
fn allocated_bytes(_file: &File, metadata: &Metadata) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;

    metadata.blocks().checked_mul(512)
}

#[cfg(windows)]
fn allocated_bytes(file: &File, metadata: &Metadata) -> Option<u64> {
    use std::mem::MaybeUninit;
    use std::os::windows::fs::MetadataExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_COMPRESSION_INFO, FILE_STANDARD_INFO, FileCompressionInfo, FileStandardInfo,
        GetFileInformationByHandleEx,
    };

    const SPARSE_FILE: u32 = 0x200;
    const COMPRESSED: u32 = 0x800;

    let attributes = metadata.file_attributes();

    if attributes & (SPARSE_FILE | COMPRESSED) != 0 {
        let mut info = MaybeUninit::<FILE_COMPRESSION_INFO>::zeroed();

        // The buffer matches the native API structure.
        let success = unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileCompressionInfo,
                info.as_mut_ptr().cast(),
                std::mem::size_of::<FILE_COMPRESSION_INFO>() as u32,
            )
        };

        if success == 0 {
            return None;
        }

        let info = unsafe { info.assume_init() };

        return u64::try_from(info.CompressedFileSize).ok();
    }

    let mut info = MaybeUninit::<FILE_STANDARD_INFO>::zeroed();

    let success = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileStandardInfo,
            info.as_mut_ptr().cast(),
            std::mem::size_of::<FILE_STANDARD_INFO>() as u32,
        )
    };

    if success == 0 {
        return None;
    }

    let info = unsafe { info.assume_init() };

    if u64::try_from(info.EndOfFile).ok() != Some(metadata.len()) {
        return None;
    }

    u64::try_from(info.AllocationSize).ok()
}

#[cfg(not(any(unix, windows)))]
fn allocated_bytes(_file: &File, _metadata: &Metadata) -> Option<u64> {
    None
}
