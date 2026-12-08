use super::{
    FileCategory, ScanCancellation, ScanCompletion, ScanLimits, ScanProgress, classify_file,
    scan_with_control,
};
use crate::core::scanner::{FileEntry, ScanOptions};
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const MAX_PAGE_SIZE: usize = 1000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectoryUsage {
    pub path: PathBuf,
    pub logical_bytes: u128,
    pub file_count: u64,
    pub direct_file_count: u64,
}

impl DirectoryUsage {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            logical_bytes: 0,
            file_count: 0,
            direct_file_count: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CategoryUsage {
    pub category: FileCategory,
    pub file_count: u64,
    pub logical_bytes: u128,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FileSort {
    #[default]
    Largest,
    Smallest,
    OldestModified,
    NewestModified,
    Path,
}

#[derive(Debug, Clone, Default)]
pub struct DirectoryFilter {
    pub category: Option<FileCategory>,
    pub min_bytes: Option<u64>,
    pub max_bytes: Option<u64>,
    pub modified_before: Option<SystemTime>,
    pub within: Option<PathBuf>,
    pub include_hidden: bool,
}

impl DirectoryFilter {
    pub fn all() -> Self {
        Self {
            include_hidden: true,
            ..Self::default()
        }
    }

    fn validate(&self) -> io::Result<()> {
        if self
            .min_bytes
            .zip(self.max_bytes)
            .is_some_and(|(min, max)| min > max)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Minimum size exceeds maximum size",
            ));
        }

        Ok(())
    }

    fn matches(&self, file: &FileEntry) -> bool {
        if !self.include_hidden && file.metadata.hidden {
            return false;
        }

        if self
            .category
            .is_some_and(|category| classify_file(&file.path) != category)
        {
            return false;
        }

        if self.min_bytes.is_some_and(|minimum| file.size < minimum) {
            return false;
        }

        if self.max_bytes.is_some_and(|maximum| file.size > maximum) {
            return false;
        }

        if self.modified_before.is_some_and(|cutoff| {
            file.metadata
                .modified
                .is_none_or(|modified| modified >= cutoff)
        }) {
            return false;
        }

        if self
            .within
            .as_ref()
            .is_some_and(|directory| !file.path.starts_with(directory))
        {
            return false;
        }

        true
    }
}

#[derive(Debug)]
pub struct DirectoryReport {
    pub root: PathBuf,
    pub scan_options: ScanOptions,
    pub filtered_entries: usize,
    pub completion: ScanCompletion,
    pub progress: ScanProgress,
    pub complete: bool,
    pub files: Vec<FileEntry>,
    pub directories: Vec<DirectoryUsage>,
    pub categories: Vec<CategoryUsage>,
    pub empty_directories: Vec<PathBuf>,
}

fn validate_page_size(limit: usize) -> io::Result<()> {
    if limit == 0 || limit > MAX_PAGE_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Page size must be between 1 and 1000",
        ));
    }

    Ok(())
}

impl DirectoryReport {
    pub fn root_usage(&self) -> Option<&DirectoryUsage> {
        self.directories
            .iter()
            .find(|directory| directory.path == self.root)
    }

    pub fn directory_usage(&self, path: &Path) -> Option<&DirectoryUsage> {
        self.directories
            .iter()
            .find(|directory| directory.path == path)
    }

    pub fn query_files(
        &self,
        filter: &DirectoryFilter,
        sort: FileSort,
        offset: usize,
        limit: usize,
    ) -> io::Result<Vec<&FileEntry>> {
        validate_page_size(limit)?;
        filter.validate()?;

        let mut files: Vec<&FileEntry> = self
            .files
            .iter()
            .filter(|file| filter.matches(file))
            .collect();

        files.sort_unstable_by(|a, b| {
            let ordering = match sort {
                FileSort::Largest => b.size.cmp(&a.size),
                FileSort::Smallest => a.size.cmp(&b.size),

                FileSort::OldestModified => (a.metadata.modified.is_none(), a.metadata.modified)
                    .cmp(&(b.metadata.modified.is_none(), b.metadata.modified)),

                FileSort::NewestModified => {
                    (a.metadata.modified.is_none(), Reverse(a.metadata.modified))
                        .cmp(&(b.metadata.modified.is_none(), Reverse(b.metadata.modified)))
                }

                FileSort::Path => a.path.cmp(&b.path),
            };

            ordering.then_with(|| a.path.cmp(&b.path))
        });

        Ok(files.into_iter().skip(offset).take(limit).collect())
    }

    pub fn matching_file_count(&self, filter: &DirectoryFilter) -> io::Result<usize> {
        filter.validate()?;

        Ok(self
            .files
            .iter()
            .filter(|file| filter.matches(file))
            .count())
    }

    pub fn largest_directories(&self, limit: usize) -> io::Result<Vec<&DirectoryUsage>> {
        validate_page_size(limit)?;

        let mut directories: Vec<_> = self
            .directories
            .iter()
            .filter(|directory| directory.path != self.root)
            .collect();

        directories.sort_unstable_by(|a, b| {
            b.logical_bytes
                .cmp(&a.logical_bytes)
                .then_with(|| a.path.cmp(&b.path))
        });

        directories.truncate(limit);

        Ok(directories)
    }
}

fn missing_directory() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Missing directory in scan inventory",
    )
}

/// Builds a read-only directory report using scanner metadata.
///
/// All size totals are logical sizes, not allocated disk space.
/// Incomplete scans report only the entries that were observed.
pub fn analyze_directory(
    root: impl AsRef<Path>,
    limits: ScanLimits,
    cancellation: &ScanCancellation,
) -> io::Result<DirectoryReport> {
    analyze_directory_with_options(root, &ScanOptions::default(), limits, cancellation)
}

/// Build a directory report while retaining the exact scan policy for dependent scans.
pub fn analyze_directory_with_options(
    root: impl AsRef<Path>,
    options: &ScanOptions,
    limits: ScanLimits,
    cancellation: &ScanCancellation,
) -> io::Result<DirectoryReport> {
    let root = root.as_ref().to_path_buf();

    let scan = scan_with_control(&root, options, limits, cancellation, |_| {})?;

    let complete = scan.is_complete();

    let mut directories: BTreeMap<PathBuf, DirectoryUsage> = scan
        .directories
        .into_iter()
        .map(|path| {
            let usage = DirectoryUsage::new(path.clone());
            (path, usage)
        })
        .collect();

    let mut categories: Vec<CategoryUsage> = [
        FileCategory::Image,
        FileCategory::Video,
        FileCategory::Audio,
        FileCategory::Document,
        FileCategory::Archive,
        FileCategory::Application,
        FileCategory::Code,
        FileCategory::Other,
    ]
    .into_iter()
    .map(|category| CategoryUsage {
        category,
        file_count: 0,
        logical_bytes: 0,
    })
    .collect();

    for file in &scan.result.files {
        let parent = file.path.parent().ok_or_else(missing_directory)?;

        let directory = directories.get_mut(parent).ok_or_else(missing_directory)?;

        directory.logical_bytes += u128::from(file.size);
        directory.file_count += 1;
        directory.direct_file_count += 1;

        let category = classify_file(&file.path);

        if let Some(usage) = categories
            .iter_mut()
            .find(|usage| usage.category == category)
        {
            usage.file_count += 1;
            usage.logical_bytes += u128::from(file.size);
        }
    }

    // Aggregate child totals into their parents once per directory.
    let mut paths: Vec<_> = directories.keys().cloned().collect();

    paths.sort_unstable_by_key(|path| Reverse(path.components().count()));

    for path in paths {
        if path == root {
            continue;
        }

        let (bytes, count) = {
            let directory = directories.get(&path).ok_or_else(missing_directory)?;

            (directory.logical_bytes, directory.file_count)
        };

        let parent = path.parent().ok_or_else(missing_directory)?;

        let directory = directories.get_mut(parent).ok_or_else(missing_directory)?;

        directory.logical_bytes += bytes;
        directory.file_count += count;
    }

    // A partial inventory must not be used to claim a directory
    // is safe to remove.
    let empty_directories = if complete {
        scan.empty_directories
    } else {
        Vec::new()
    };

    Ok(DirectoryReport {
        root,
        scan_options: options.clone(),
        filtered_entries: scan.result.filtered_entries,
        completion: scan.completion,
        progress: scan.progress,
        complete,
        files: scan.result.files,
        directories: directories.into_values().collect(),
        categories,
        empty_directories,
    })
}
