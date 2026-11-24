use super::comparison::{ComparisonResult, compare_files};
use super::hashing::{HashAlgorithm, hash_file};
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

fn hash_candidate(entry: &FileEntry, algorithm: HashAlgorithm) -> io::Result<String> {
    check_snapshot(entry)?;

    let hash = hash_file(&entry.path, algorithm)?;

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

    let mut by_size: BTreeMap<u64, Vec<FileEntry>> = BTreeMap::new();

    for entry in scan.files {
        by_size.entry(entry.size).or_default().push(entry);
    }

    for (size, entries) in by_size {
        if entries.len() < 2 {
            continue;
        }

        report.candidate_files += entries.len();

        let mut by_hash: BTreeMap<String, Vec<FileEntry>> = BTreeMap::new();

        for entry in entries {
            match hash_candidate(&entry, algorithm) {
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
