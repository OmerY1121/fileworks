use super::metadata::StorageFileMetadata;
use crate::core::identity::FileIdentity;
use std::collections::HashMap;
use std::io;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AllocationSummary {
    pub file_entries: u64,
    pub unique_files: u64,
    pub repeated_identity_entries: u64,
    pub logical_bytes: u128,
    pub unique_logical_bytes: u128,
    pub known_allocated_bytes: u128,
    pub unknown_allocation_files: u64,
}

impl AllocationSummary {
    pub fn allocation_is_complete(&self) -> bool {
        self.unknown_allocation_files == 0
    }
}

/// Summarize observations, counting each file identity only once
/// for allocation totals.
///
/// The input must contain one observation per directory entry.
pub fn summarize_allocations<'a>(
    files: impl IntoIterator<Item = &'a StorageFileMetadata>,
) -> io::Result<AllocationSummary> {
    let mut summary = AllocationSummary::default();

    let mut seen: HashMap<FileIdentity, (u64, Option<u64>)> = HashMap::new();

    for file in files {
        let observation = (file.logical_bytes, file.allocated_bytes);

        summary.file_entries += 1;
        summary.logical_bytes += u128::from(file.logical_bytes);

        if let Some(previous) = seen.get(&file.identity) {
            if *previous != observation {
                return Err(io::Error::other(
                    "Conflicting allocation observations for file identity",
                ));
            }

            summary.repeated_identity_entries += 1;
            continue;
        }

        seen.insert(file.identity.clone(), observation);

        summary.unique_files += 1;
        summary.unique_logical_bytes += u128::from(file.logical_bytes);

        match file.allocated_bytes {
            Some(bytes) => {
                summary.known_allocated_bytes += u128::from(bytes);
            }
            None => {
                summary.unknown_allocation_files += 1;
            }
        }
    }

    Ok(summary)
}
