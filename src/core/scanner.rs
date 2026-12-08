use super::metadata::{FileMetadata, is_hidden};
use super::storage::{ScanCancellation, ScanCompletion, ScanLimits, ScanProgress};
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
    /// Exact directory names, matched without ASCII case distinctions.
    pub excluded_directory_names: Vec<String>,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            max_depth: None,
            extensions: Vec::new(),
            min_size: None,
            max_size: None,
            include_hidden: true,
            excluded_directory_names: Vec::new(),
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
fn is_unsafe_scan_entry(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;

    metadata.file_type().is_symlink()
        || super::storage::windows_attributes_require_skip(metadata.file_attributes())
}

#[cfg(not(windows))]
fn is_unsafe_scan_entry(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

pub fn scan(root: impl AsRef<Path>) -> io::Result<ScanResult> {
    scan_with_options(root, &ScanOptions::default())
}

pub fn scan_with_options(root: impl AsRef<Path>, options: &ScanOptions) -> io::Result<ScanResult> {
    scan_internal(root.as_ref(), options, None, None, |_| {}).map(|outcome| outcome.result)
}

/// A storage scan with explicit completion and progress information.
#[derive(Debug)]
pub struct ControlledScanResult {
    pub result: ScanResult,
    pub completion: ScanCompletion,
    pub progress: ScanProgress,
    pub directories: Vec<PathBuf>,
    pub empty_directories: Vec<PathBuf>,
}

impl ControlledScanResult {
    pub fn is_complete(&self) -> bool {
        self.completion == ScanCompletion::Finished
            && self.progress.errors == 0
            && self.progress.skipped_entries == 0
            && self.result.filtered_entries == 0
    }

    pub fn omitted_issues(&self) -> u64 {
        let recorded = self.result.errors.len() + self.result.skipped_entries.len();

        (self.progress.errors + self.progress.skipped_entries).saturating_sub(recorded as u64)
    }
}

pub fn scan_with_control(
    root: impl AsRef<Path>,
    options: &ScanOptions,
    limits: ScanLimits,
    cancellation: &ScanCancellation,
    on_progress: impl FnMut(ScanProgress),
) -> io::Result<ControlledScanResult> {
    scan_internal(
        root.as_ref(),
        options,
        Some(limits),
        Some(cancellation),
        on_progress,
    )
}

fn progress_snapshot(result: &ScanResult, mut progress: ScanProgress) -> ScanProgress {
    progress.discovered_files = result.files.len() as u64;
    progress.discovered_directories = result.directory_count as u64;
    progress.logical_bytes = result.total_size;
    progress
}

fn can_record_issue(result: &ScanResult, limits: Option<ScanLimits>) -> bool {
    limits.is_none_or(|limits| {
        result.errors.len() + result.skipped_entries.len() < limits.max_recorded_issues.get()
    })
}

fn record_scan_error(
    result: &mut ScanResult,
    progress: &mut ScanProgress,
    limits: Option<ScanLimits>,
    path: PathBuf,
    error: io::Error,
) {
    progress.errors += 1;

    if can_record_issue(result, limits) {
        result.record_error(path, error);
    }
}

fn record_skipped(
    result: &mut ScanResult,
    progress: &mut ScanProgress,
    limits: Option<ScanLimits>,
    path: PathBuf,
) {
    progress.skipped_entries += 1;

    if can_record_issue(result, limits) {
        result.skipped_entries.push(path);
    }
}

fn scan_internal(
    root: &Path,
    options: &ScanOptions,
    limits: Option<ScanLimits>,
    cancellation: Option<&ScanCancellation>,
    mut on_progress: impl FnMut(ScanProgress),
) -> io::Result<ControlledScanResult> {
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

    if options.excluded_directory_names.len() > 64
        || options.excluded_directory_names.iter().any(|name| {
            name.is_empty()
                || name.len() > 255
                || name == "."
                || name == ".."
                || name.trim() != name
                || name
                    .chars()
                    .any(|ch| ch.is_control() || matches!(ch, '/' | '\\' | ':'))
        })
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid excluded directory names",
        ));
    }

    let metadata = fs::symlink_metadata(root)?;

    if !metadata.is_dir() || is_unsafe_scan_entry(&metadata) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Root must be a regular directory",
        ));
    }

    let mut result = ScanResult::default();
    let mut progress = ScanProgress::default();
    let mut completion = ScanCompletion::Finished;
    let mut pending = vec![(root.to_path_buf(), 0usize)];

    let mut directories = Vec::new();
    let mut empty_directories = Vec::new();

    if limits.is_some() {
        directories.push(root.to_path_buf());
    }

    'walk: while let Some((directory, depth)) = pending.pop() {
        on_progress(progress_snapshot(&result, progress));

        if cancellation.is_some_and(ScanCancellation::is_cancelled) {
            completion = ScanCompletion::Cancelled;
            break;
        }

        // Recheck directories before opening them.
        match fs::symlink_metadata(&directory) {
            Ok(metadata) if is_unsafe_scan_entry(&metadata) => {
                record_skipped(&mut result, &mut progress, limits, directory);
                continue;
            }
            Ok(metadata) if !metadata.is_dir() => {
                record_scan_error(
                    &mut result,
                    &mut progress,
                    limits,
                    directory,
                    io::Error::other("Directory changed during scan"),
                );
                continue;
            }
            Ok(_) => {}
            Err(error) => {
                record_scan_error(&mut result, &mut progress, limits, directory, error);
                continue;
            }
        }
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) => {
                record_scan_error(&mut result, &mut progress, limits, directory, error);
                continue;
            }
        };

        let mut directory_has_entries = false;

        for entry in entries {
            directory_has_entries = true;
            on_progress(progress_snapshot(&result, progress));

            if cancellation.is_some_and(ScanCancellation::is_cancelled) {
                completion = ScanCompletion::Cancelled;
                break 'walk;
            }

            if limits.is_some_and(|limits| {
                progress.visited_entries >= limits.max_visited_entries.get() as u64
            }) {
                completion = ScanCompletion::EntryLimitReached;
                break 'walk;
            }

            progress.visited_entries += 1;

            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    record_scan_error(&mut result, &mut progress, limits, directory.clone(), error);
                    continue;
                }
            };

            let path = entry.path();

            let metadata = match fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(error) => {
                    record_scan_error(&mut result, &mut progress, limits, path, error);
                    continue;
                }
            };

            if is_unsafe_scan_entry(&metadata) {
                record_skipped(&mut result, &mut progress, limits, path);
                continue;
            }

            if !options.include_hidden && is_hidden(&path, &metadata) {
                result.filtered_entries += 1;
                continue;
            }

            if metadata.is_dir() {
                if options.excluded_directory_names.iter().any(|name| {
                    entry
                        .file_name()
                        .eq_ignore_ascii_case(std::ffi::OsStr::new(name))
                }) {
                    result.filtered_entries += 1;
                    continue;
                }
                if options.max_depth.is_some_and(|max| depth >= max) {
                    result.filtered_entries += 1;
                    continue;
                }

                result.directory_count += 1;
                if limits.is_some() {
                    directories.push(path.clone());
                }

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
                record_skipped(&mut result, &mut progress, limits, path);
            }
        }

        if limits.is_some() && !directory_has_entries {
            empty_directories.push(directory);
        }
    }

    directories.sort();
    empty_directories.sort();

    result.files.sort_by(|a, b| a.path.cmp(&b.path));
    result.skipped_entries.sort();
    result.errors.sort_by(|a, b| a.path.cmp(&b.path));

    let progress = progress_snapshot(&result, progress);
    on_progress(progress);

    Ok(ControlledScanResult {
        result,
        completion,
        progress,
        directories,
        empty_directories,
    })
}
