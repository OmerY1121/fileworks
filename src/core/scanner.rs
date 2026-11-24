use super::metadata::{FileMetadata, is_hidden};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub path: PathBuf,
    pub size: u64,
    pub extension: Option<OsString>,
    pub metadata: FileMetadata,
}

#[derive(Debug)]
pub struct ScanError {
    pub path: PathBuf,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct ScanOptions {
    pub max_depth: Option<usize>,
    pub extensions: Vec<OsString>,
    pub min_size: Option<u64>,
    pub max_size: Option<u64>,
    pub include_hidden: bool,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            max_depth: None,
            extensions: Vec::new(),
            min_size: None,
            max_size: None,
            include_hidden: true,
        }
    }
}

#[derive(Debug, Default)]
pub struct ScanResult {
    pub files: Vec<FileEntry>,
    pub directory_count: usize,
    pub total_size: u128,
    pub filtered_entries: usize,
    pub skipped_entries: Vec<PathBuf>,
    pub errors: Vec<ScanError>,
}

impl ScanResult {
    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    fn record_error(&mut self, path: PathBuf, error: io::Error) {
        self.errors.push(ScanError {
            path,
            message: error.to_string(),
        });
    }
}

#[cfg(windows)]
fn is_link_or_reparse_point(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;

    const REPARSE_POINT: u32 = 0x400;

    metadata.file_type().is_symlink() || metadata.file_attributes() & REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_link_or_reparse_point(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

pub fn scan(root: impl AsRef<Path>) -> io::Result<ScanResult> {
    scan_with_options(root, &ScanOptions::default())
}

pub fn scan_with_options(root: impl AsRef<Path>, options: &ScanOptions) -> io::Result<ScanResult> {
    if options
        .min_size
        .zip(options.max_size)
        .is_some_and(|(min, max)| min > max)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Minimum size exceeds maximum size",
        ));
    }

    let root = root.as_ref();
    let metadata = fs::symlink_metadata(root)?;

    if !metadata.is_dir() || is_link_or_reparse_point(&metadata) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Root must be a regular directory",
        ));
    }

    let mut result = ScanResult::default();
    let mut pending = vec![(root.to_path_buf(), 0usize)];

    while let Some((directory, depth)) = pending.pop() {
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) => {
                result.record_error(directory, error);
                continue;
            }
        };

        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    result.record_error(directory.clone(), error);
                    continue;
                }
            };

            let path = entry.path();

            let metadata = match fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(error) => {
                    result.record_error(path, error);
                    continue;
                }
            };

            if is_link_or_reparse_point(&metadata) {
                result.skipped_entries.push(path);
                continue;
            }

            if !options.include_hidden && is_hidden(&path, &metadata) {
                result.filtered_entries += 1;
                continue;
            }

            if metadata.is_dir() {
                if options.max_depth.is_some_and(|max| depth >= max) {
                    result.filtered_entries += 1;
                    continue;
                }

                result.directory_count += 1;
                pending.push((path, depth + 1));
            } else if metadata.is_file() {
                let size = metadata.len();
                let extension = path.extension().map(OsString::from);

                if options.min_size.is_some_and(|min| size < min)
                    || options.max_size.is_some_and(|max| size > max)
                {
                    result.filtered_entries += 1;
                    continue;
                }

                if !options.extensions.is_empty()
                    && !extension.as_deref().is_some_and(|ext| {
                        options
                            .extensions
                            .iter()
                            .any(|allowed| ext.eq_ignore_ascii_case(allowed.as_os_str()))
                    })
                {
                    result.filtered_entries += 1;
                    continue;
                }

                result.total_size += u128::from(size);

                let file_metadata = FileMetadata::from_fs(&path, &metadata);

                result.files.push(FileEntry {
                    path,
                    size,
                    extension,
                    metadata: file_metadata,
                });
            } else {
                result.skipped_entries.push(path);
            }
        }
    }

    result.files.sort_by(|a, b| a.path.cmp(&b.path));
    result.skipped_entries.sort();
    result.errors.sort_by(|a, b| a.path.cmp(&b.path));

    Ok(result)
}
