use super::{
    AdvancedDuplicateReport, DirectoryReport, DuplicateSelection, SpaceScope, VolumeSpace,
};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const TARGET_FREE_PERCENT: f64 = 20.0;
pub const MAX_DUPLICATE_PERCENT: f64 = 30.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScoreLevel {
    Good,
    NeedsAttention,
    Low,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StorageScore {
    pub points: u8,
    pub level: ScoreLevel,
}

impl StorageScore {
    fn from_points(points: f64) -> Self {
        let points = points.clamp(0.0, 100.0).round() as u8;

        let level = match points {
            80..=100 => ScoreLevel::Good,
            50..=79 => ScoreLevel::NeedsAttention,
            _ => ScoreLevel::Low,
        };

        Self { points, level }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssessmentUnavailable {
    NotRequested,
    InvalidCapacity,
    QuotaAmbiguous,
    IncompleteInventory,
    EmptyInventory,
    ScopeMismatch,
    InconsistentInventory,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CapacityAssessment {
    pub score: StorageScore,
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub available_percent: f64,
    pub scope: SpaceScope,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DuplicateAssessment {
    pub score: StorageScore,
    pub root: PathBuf,
    pub inventory_logical_bytes: u128,
    pub redundant_logical_bytes: u128,
    pub redundant_percent: f64,
    pub duplicate_groups: usize,
}

/// Capacity assessment only.
///
/// This does not measure hardware condition, SSD wear,
/// SMART data or future disk reliability.
pub fn assess_capacity_health(
    space: &VolumeSpace,
) -> Result<CapacityAssessment, AssessmentUnavailable> {
    if space.total_bytes == 0 || space.available_bytes > space.free_bytes {
        return Err(AssessmentUnavailable::InvalidCapacity);
    }

    if space.scope == SpaceScope::CallerMayBeQuotaLimited
        && space.available_bytes != space.free_bytes
    {
        return Err(AssessmentUnavailable::QuotaAmbiguous);
    }

    if space.free_bytes > space.total_bytes {
        return Err(AssessmentUnavailable::InvalidCapacity);
    }

    let available_percent = space.available_bytes as f64 / space.total_bytes as f64 * 100.0;

    let score = StorageScore::from_points(available_percent / TARGET_FREE_PERCENT * 100.0);

    Ok(CapacityAssessment {
        score,
        total_bytes: space.total_bytes,
        available_bytes: space.available_bytes,
        available_percent,
        scope: space.scope,
    })
}

/// Assess known exact duplicates within the same
/// complete directory inventory.
///
/// Logical byte estimates are not physical disk usage
/// or guaranteed reclaimable storage.
pub fn assess_duplicate_health(
    directory: &DirectoryReport,
    duplicates: &AdvancedDuplicateReport,
) -> Result<DuplicateAssessment, AssessmentUnavailable> {
    if !directory.complete || !duplicates.complete {
        return Err(AssessmentUnavailable::IncompleteInventory);
    }

    // Require matching root representations. Do not
    // silently combine unrelated or ambiguous inventories.
    if duplicates.scanned_roots.as_slice() != std::slice::from_ref(&directory.root) {
        return Err(AssessmentUnavailable::ScopeMismatch);
    }

    if directory.files.len() != duplicates.scanned_files {
        return Err(AssessmentUnavailable::InconsistentInventory);
    }

    let root_usage = directory
        .root_usage()
        .ok_or(AssessmentUnavailable::InconsistentInventory)?;

    let mut inventory = BTreeMap::new();
    let mut total_bytes = 0u128;

    for file in &directory.files {
        if !file.path.starts_with(&directory.root)
            || inventory.insert(file.path.as_path(), file.size).is_some()
        {
            return Err(AssessmentUnavailable::InconsistentInventory);
        }

        total_bytes += u128::from(file.size);
    }

    if root_usage.logical_bytes != total_bytes
        || root_usage.file_count != directory.files.len() as u64
    {
        return Err(AssessmentUnavailable::InconsistentInventory);
    }

    // Reuse the duplicate report's structural validation:
    // independent identities and unique known paths.
    DuplicateSelection::new(duplicates)
        .map_err(|_| AssessmentUnavailable::InconsistentInventory)?;

    for group in &duplicates.groups {
        for copy in &group.copies {
            for path in &copy.paths {
                if inventory.get(path.as_path()) != Some(&group.size) {
                    return Err(AssessmentUnavailable::InconsistentInventory);
                }
            }
        }
    }

    let redundant_bytes = duplicates.redundant_logical_bytes();

    if redundant_bytes > total_bytes {
        return Err(AssessmentUnavailable::InconsistentInventory);
    }

    if total_bytes == 0 {
        return Err(AssessmentUnavailable::EmptyInventory);
    }

    let redundant_percent = redundant_bytes as f64 / total_bytes as f64 * 100.0;

    let score =
        StorageScore::from_points(100.0 - redundant_percent / MAX_DUPLICATE_PERCENT * 100.0);

    Ok(DuplicateAssessment {
        score,
        root: directory.root.clone(),
        inventory_logical_bytes: total_bytes,
        redundant_logical_bytes: redundant_bytes,
        redundant_percent,
        duplicate_groups: duplicates.groups.len(),
    })
}
