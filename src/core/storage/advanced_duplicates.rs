use super::{
    ScanCancellation, ScanCompletion, ScanLimits, StorageFileMetadata, inspect_scanned_file,
    scan_with_control,
};
use crate::core::comparison::{ComparisonResult, compare_readers};
use crate::core::hashing::{HashAlgorithm, hash_reader, open_checked, verify_checked};
use crate::core::identity::{FileIdentity, file_identity, identity_from_handle};
use crate::core::scanner::{FileEntry, ScanOptions};
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, Metadata};
use std::io::{self, Read, Seek, SeekFrom};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

const SAMPLE_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateCopy {
    pub identity: FileIdentity,
    pub paths: Vec<PathBuf>,
    pub modified: Option<std::time::SystemTime>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExactDuplicateGroup {
    pub size: u64,
    pub hash: String,
    pub copies: Vec<DuplicateCopy>,
}

impl ExactDuplicateGroup {
    pub fn redundant_logical_bytes(&self) -> u128 {
        u128::from(self.size) * self.copies.len().saturating_sub(1) as u128
    }
}

#[derive(Debug)]
pub struct AdvancedDuplicateReport {
    pub groups: Vec<ExactDuplicateGroup>,
    pub scanned_roots: Vec<PathBuf>,
    pub completion: ScanCompletion,
    pub complete: bool,
    pub scanned_files: usize,
    pub candidate_files: usize,
    pub unique_candidates: usize,
    pub sampled_files: usize,
    pub full_hashed_files: usize,
    pub comparisons: usize,
    pub skipped_entries: u64,
    pub scan_errors: u64,
    pub filtered_entries: u64,
}

impl Default for AdvancedDuplicateReport {
    fn default() -> Self {
        Self {
            groups: Vec::new(),
            scanned_roots: Vec::new(),
            completion: ScanCompletion::Finished,
            complete: true,
            scanned_files: 0,
            candidate_files: 0,
            unique_candidates: 0,
            sampled_files: 0,
            full_hashed_files: 0,
            comparisons: 0,
            skipped_entries: 0,
            scan_errors: 0,
            filtered_entries: 0,
        }
    }
}

impl AdvancedDuplicateReport {
    pub fn redundant_logical_bytes(&self) -> u128 {
        self.groups
            .iter()
            .map(ExactDuplicateGroup::redundant_logical_bytes)
            .sum()
    }
}

type ObservedCopy = Vec<StorageFileMetadata>;

fn check_cancel(cancellation: &ScanCancellation) -> io::Result<()> {
    if cancellation.is_cancelled() {
        return Err(io::Error::other("Duplicate analysis cancelled"));
    }

    Ok(())
}

struct CancelReader<'a, R> {
    reader: R,
    cancellation: &'a ScanCancellation,
}

impl<R: Read> Read for CancelReader<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        check_cancel(self.cancellation)?;
        self.reader.read(buffer)
    }
}

fn check_safe_path(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;

    if metadata.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Symbolic link is not supported",
        ));
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        if super::windows_attributes_require_skip(metadata.file_attributes()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Offline or reparse-point entry",
            ));
        }
    }

    Ok(())
}

fn changed() -> io::Error {
    io::Error::other("File changed during duplicate analysis")
}

fn open_snapshot(snapshot: &StorageFileMetadata) -> io::Result<(File, Metadata)> {
    check_safe_path(&snapshot.path)?;

    let (file, metadata) = open_checked(&snapshot.path)?;

    if identity_from_handle(&file)? != snapshot.identity
        || metadata.len() != snapshot.logical_bytes
        || metadata.modified().ok() != snapshot.metadata.modified
        || metadata.created().ok() != snapshot.metadata.created
    {
        return Err(changed());
    }

    Ok((file, metadata))
}

fn finish_snapshot(
    snapshot: &StorageFileMetadata,
    file: &File,
    metadata: &Metadata,
) -> io::Result<()> {
    verify_checked(&snapshot.path, file, metadata)?;
    check_safe_path(&snapshot.path)?;

    if file_identity(&snapshot.path)? != snapshot.identity {
        return Err(changed());
    }

    Ok(())
}

fn validate_snapshot(snapshot: &StorageFileMetadata) -> io::Result<()> {
    let (file, metadata) = open_snapshot(snapshot)?;
    finish_snapshot(snapshot, &file, &metadata)
}

fn partial_hash(
    snapshot: &StorageFileMetadata,
    cancellation: &ScanCancellation,
) -> io::Result<String> {
    check_cancel(cancellation)?;

    let (mut file, metadata) = open_snapshot(snapshot)?;

    let mut buffer = vec![0u8; SAMPLE_BYTES as usize];

    let mut hasher = blake3::Hasher::new();

    CancelReader {
        reader: &mut file,
        cancellation,
    }
    .read_exact(&mut buffer)?;

    hasher.update(&buffer);

    file.seek(SeekFrom::Start(snapshot.logical_bytes - SAMPLE_BYTES))?;

    CancelReader {
        reader: &mut file,
        cancellation,
    }
    .read_exact(&mut buffer)?;

    hasher.update(&buffer);

    finish_snapshot(snapshot, &file, &metadata)?;

    Ok(hasher.finalize().to_hex().to_string())
}

fn full_hash(
    snapshot: &StorageFileMetadata,
    algorithm: HashAlgorithm,
    cancellation: &ScanCancellation,
) -> io::Result<String> {
    check_cancel(cancellation)?;

    let (mut file, metadata) = open_snapshot(snapshot)?;

    let hash = hash_reader(
        CancelReader {
            reader: &mut file,
            cancellation,
        },
        algorithm,
    )?;

    if file.stream_position()? != snapshot.logical_bytes {
        return Err(changed());
    }

    finish_snapshot(snapshot, &file, &metadata)?;

    Ok(hash)
}

fn compare_snapshots(
    first: &StorageFileMetadata,
    second: &StorageFileMetadata,
    cancellation: &ScanCancellation,
) -> io::Result<ComparisonResult> {
    check_cancel(cancellation)?;

    let (mut left, left_metadata) = open_snapshot(first)?;
    let (mut right, right_metadata) = open_snapshot(second)?;

    let result = compare_readers(
        CancelReader {
            reader: &mut left,
            cancellation,
        },
        CancelReader {
            reader: &mut right,
            cancellation,
        },
        first.logical_bytes,
    )?;

    finish_snapshot(first, &left, &left_metadata)?;
    finish_snapshot(second, &right, &right_metadata)?;

    Ok(result)
}

fn group_candidates(
    entries: Vec<FileEntry>,
    report: &mut AdvancedDuplicateReport,
    algorithm: HashAlgorithm,
    cancellation: &ScanCancellation,
) -> io::Result<()> {
    let mut by_size: BTreeMap<u64, Vec<FileEntry>> = BTreeMap::new();

    for entry in entries {
        check_cancel(cancellation)?;
        by_size.entry(entry.size).or_default().push(entry);
    }

    for (size, entries) in by_size {
        check_cancel(cancellation)?;

        if entries.len() < 2 {
            continue;
        }

        report.candidate_files += entries.len();

        let mut identities: HashMap<FileIdentity, usize> = HashMap::new();

        let mut copies: Vec<ObservedCopy> = Vec::new();

        for entry in entries {
            check_cancel(cancellation)?;

            let metadata = inspect_scanned_file(&entry)?;

            if let Some(&index) = identities.get(&metadata.identity) {
                let first = &copies[index][0];

                if first.logical_bytes != metadata.logical_bytes
                    || first.metadata.modified != metadata.metadata.modified
                    || first.metadata.created != metadata.metadata.created
                {
                    return Err(changed());
                }

                copies[index].push(metadata);
            } else {
                identities.insert(metadata.identity.clone(), copies.len());

                copies.push(vec![metadata]);
            }
        }

        report.unique_candidates += copies.len();

        if copies.len() < 2 {
            continue;
        }

        let mut by_sample: BTreeMap<String, Vec<ObservedCopy>> = BTreeMap::new();

        for copy in copies {
            check_cancel(cancellation)?;

            let sample = if size > SAMPLE_BYTES * 2 {
                let hash = partial_hash(&copy[0], cancellation)?;

                report.sampled_files += 1;
                hash
            } else {
                // Small files go straight to full hashing.
                String::new()
            };

            by_sample.entry(sample).or_default().push(copy);
        }

        for candidates in by_sample.into_values() {
            if candidates.len() < 2 {
                continue;
            }

            let mut by_hash: BTreeMap<String, Vec<ObservedCopy>> = BTreeMap::new();

            for copy in candidates {
                let hash = full_hash(&copy[0], algorithm, cancellation)?;

                report.full_hashed_files += 1;

                by_hash.entry(hash).or_default().push(copy);
            }

            for (hash, candidates) in by_hash {
                if candidates.len() < 2 {
                    continue;
                }

                let mut partitions: Vec<Vec<ObservedCopy>> = Vec::new();

                for copy in candidates {
                    check_cancel(cancellation)?;

                    let mut matched = None;

                    for (index, group) in partitions.iter().enumerate() {
                        report.comparisons += 1;

                        if compare_snapshots(&group[0][0], &copy[0], cancellation)?
                            == ComparisonResult::Identical
                        {
                            matched = Some(index);
                            break;
                        }
                    }

                    if let Some(index) = matched {
                        partitions[index].push(copy);
                    } else {
                        partitions.push(vec![copy]);
                    }
                }

                for group in partitions {
                    if group.len() < 2 {
                        continue;
                    }

                    let mut verified = Vec::new();

                    for copy in group {
                        for snapshot in &copy {
                            check_cancel(cancellation)?;
                            validate_snapshot(snapshot)?;
                        }

                        let identity = copy[0].identity.clone();
                        let modified = copy[0].metadata.modified;

                        let mut paths: Vec<_> =
                            copy.into_iter().map(|snapshot| snapshot.path).collect();

                        paths.sort();

                        verified.push(DuplicateCopy {
                            identity,
                            paths,
                            modified,
                        });
                    }

                    verified.sort_by(|a, b| a.paths.cmp(&b.paths));

                    report.groups.push(ExactDuplicateGroup {
                        size,
                        hash: hash.clone(),
                        copies: verified,
                    });
                }
            }
        }
    }

    Ok(())
}

/// Read-only duplicate analysis across multiple directory roots.
///
/// Scan limits apply to all roots combined.
/// Cancelled content analysis does not publish duplicate groups.
pub fn find_advanced_duplicates(
    roots: &[PathBuf],
    options: &ScanOptions,
    limits: ScanLimits,
    algorithm: HashAlgorithm,
    cancellation: &ScanCancellation,
) -> io::Result<AdvancedDuplicateReport> {
    if roots.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "At least one directory is required",
        ));
    }

    let mut report = AdvancedDuplicateReport::default();

    let mut remaining = limits.max_visited_entries.get();

    let mut entries: BTreeMap<PathBuf, FileEntry> = BTreeMap::new();

    let mut scanned_roots = std::collections::BTreeSet::new();

    for root in roots {
        if cancellation.is_cancelled() {
            report.completion = ScanCompletion::Cancelled;
            report.complete = false;
            return Ok(report);
        }

        check_safe_path(root)?;

        let root = fs::canonicalize(root)?;

        if !scanned_roots.insert(root.clone()) {
            continue;
        }

        let Some(max_visited_entries) = NonZeroUsize::new(remaining) else {
            report.completion = ScanCompletion::EntryLimitReached;
            report.complete = false;
            break;
        };

        report.scanned_roots.push(root.clone());

        let scan = scan_with_control(
            root,
            options,
            ScanLimits {
                max_visited_entries,
                ..limits
            },
            cancellation,
            |_| {},
        )?;

        remaining = remaining.saturating_sub(scan.progress.visited_entries as usize);

        report.complete &= scan.is_complete();

        report.skipped_entries += scan.progress.skipped_entries;
        report.scan_errors += scan.progress.errors;
        report.filtered_entries += scan.result.filtered_entries as u64;

        for entry in scan.result.files {
            if entries.get(&entry.path).is_some_and(|previous| {
                previous.size != entry.size
                    || previous.metadata.modified != entry.metadata.modified
                    || previous.metadata.created != entry.metadata.created
            }) {
                return Err(changed());
            }

            entries.insert(entry.path.clone(), entry);
        }

        report.scanned_files = entries.len();

        if scan.completion != ScanCompletion::Finished {
            report.completion = scan.completion;
            break;
        }
    }

    if report.completion == ScanCompletion::Cancelled {
        report.complete = false;
        return Ok(report);
    }

    let result = group_candidates(
        entries.into_values().collect(),
        &mut report,
        algorithm,
        cancellation,
    );

    if cancellation.is_cancelled() {
        report.groups.clear();
        report.completion = ScanCompletion::Cancelled;
        report.complete = false;
    } else {
        result?;
    }

    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reader_stops_after_cancellation() {
        let cancellation = ScanCancellation::new();

        let mut reader = CancelReader {
            reader: &b"abcd"[..],
            cancellation: &cancellation,
        };

        let mut buffer = [0u8; 2];

        reader.read_exact(&mut buffer).unwrap();
        assert_eq!(&buffer, b"ab");

        cancellation.cancel();

        assert!(reader.read(&mut buffer).is_err());
        assert_eq!(reader.reader, b"cd");
    }
}
