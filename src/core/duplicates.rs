use super::comparison::{ComparisonResult, compare_files};
use super::hashing::{
    BUFFER_SIZE, HashAlgorithm, hash_snapshot_buffered, open_checked, verify_checked,
};
use super::scanner::{FileEntry, ScanError, ScanOptions, scan_with_options};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct DuplicateGroup {
    pub size: u64,
    pub hash: String,
    pub paths: Vec<PathBuf>,
}

impl DuplicateGroup {
    pub fn redundant_bytes(&self) -> u128 {
        u128::from(self.size) * self.paths.len().saturating_sub(1) as u128
    }
}

#[derive(Debug, Default)]
pub struct DuplicateReport {
    pub groups: Vec<DuplicateGroup>,
    pub scanned_files: usize,
    pub candidate_files: usize,
    pub hashed_files: usize,
    pub filtered_entries: usize,
    pub skipped_entries: usize,
    pub errors: Vec<ScanError>,
}

impl DuplicateReport {
    pub fn redundant_files(&self) -> usize {
        self.groups
            .iter()
            .map(|group| group.paths.len().saturating_sub(1))
            .sum()
    }

    pub fn logical_redundant_bytes(&self) -> u128 {
        self.groups
            .iter()
            .map(DuplicateGroup::redundant_bytes)
            .sum()
    }
}

fn check_snapshot(entry: &FileEntry) -> io::Result<()> {
    let metadata = fs::symlink_metadata(&entry.path)?;

    if !metadata.is_file()
        || metadata.len() != entry.size
        || metadata.modified().ok() != entry.metadata.modified
    {
        return Err(io::Error::other("File changed since directory scan"));
    }

    Ok(())
}

fn hash_candidate(
    entry: &FileEntry,
    algorithm: HashAlgorithm,
    buffer: &mut [u8],
) -> io::Result<String> {
    check_snapshot(entry)?;

    let (mut input, metadata) = open_checked(&entry.path)?;
    let hash = hash_snapshot_buffered(&mut input, entry.size, algorithm, buffer)?;
    verify_checked(&entry.path, &input, &metadata)?;

    check_snapshot(entry)?;

    Ok(hash)
}

fn split_hash_bucket(entries: Vec<FileEntry>) -> Result<Vec<Vec<FileEntry>>, ScanError> {
    let mut partitions: Vec<Vec<FileEntry>> = Vec::new();

    for entry in entries {
        let mut matching_index = None;

        for (index, group) in partitions.iter().enumerate() {
            match compare_files(&group[0].path, &entry.path) {
                Ok(ComparisonResult::Identical) => {
                    matching_index = Some(index);
                    break;
                }
                Ok(ComparisonResult::Different) => {}
                Err(error) => {
                    return Err(ScanError {
                        path: entry.path.clone(),
                        message: format!("Comparison with {:?} failed: {error}", group[0].path),
                    });
                }
            }
        }

        match matching_index {
            Some(index) => partitions[index].push(entry),
            None => partitions.push(vec![entry]),
        }
    }

    Ok(partitions)
}

pub fn find_duplicates(
    root: impl AsRef<Path>,
    options: &ScanOptions,
    algorithm: HashAlgorithm,
) -> io::Result<DuplicateReport> {
    let scan = scan_with_options(root, options)?;

    let mut report = DuplicateReport {
        scanned_files: scan.file_count(),
        filtered_entries: scan.filtered_entries,
        skipped_entries: scan.skipped_entries.len(),
        errors: scan.errors,
        ..Default::default()
    };

    // Group in-place rather than allocating one vector for every distinct size.
    let mut files = scan.files;
    files.sort_unstable_by(|a, b| a.size.cmp(&b.size).then_with(|| a.path.cmp(&b.path)));
    let mut files = files.into_iter().peekable();
    let mut scratch = Vec::new();
    while let Some(first) = files.next() {
        let size = first.size;
        if files.peek().is_none_or(|e| e.size != size) {
            continue;
        }
        if scratch.is_empty() {
            scratch.resize(BUFFER_SIZE, 0);
        }
        let entries =
            std::iter::once(first).chain(std::iter::from_fn(|| files.next_if(|e| e.size == size)));
        let mut by_hash: BTreeMap<String, Vec<FileEntry>> = BTreeMap::new();

        for entry in entries {
            report.candidate_files += 1;
            match hash_candidate(&entry, algorithm, &mut scratch) {
                Ok(hash) => {
                    report.hashed_files += 1;
                    by_hash.entry(hash).or_default().push(entry);
                }
                Err(error) => {
                    report.errors.push(ScanError {
                        path: entry.path,
                        message: error.to_string(),
                    });
                }
            }
        }

        for (hash, entries) in by_hash {
            if entries.len() < 2 {
                continue;
            }

            let partitions = match split_hash_bucket(entries) {
                Ok(partitions) => partitions,
                Err(error) => {
                    report.errors.push(error);
                    continue;
                }
            };

            for group in partitions {
                if group.len() < 2 {
                    continue;
                }

                let mut valid = true;

                for entry in &group {
                    if let Err(error) = check_snapshot(entry) {
                        report.errors.push(ScanError {
                            path: entry.path.clone(),
                            message: error.to_string(),
                        });
                        valid = false;
                    }
                }

                if !valid {
                    continue;
                }

                let mut paths: Vec<PathBuf> = group.into_iter().map(|entry| entry.path).collect();

                paths.sort();

                report.groups.push(DuplicateGroup {
                    size,
                    hash: hash.clone(),
                    paths,
                });
            }
        }
    }

    report.errors.sort_by(|a, b| a.path.cmp(&b.path));

    Ok(report)
}
