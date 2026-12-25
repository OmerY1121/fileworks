use super::{
    AdvancedDuplicateReport, DuplicateSelection, GuardianAssessment, GuardianCandidate,
    GuardianContent, ScanCancellation, assess_last_copy,
};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::PathBuf;

pub const MAX_CLEANUP_PATHS: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanupPlanStatus {
    NothingSelected,
    ReadyForReview,
    BlockedByGuardian,
    BlockedIncompleteScan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanupGroupPreview {
    pub group_index: usize,
    pub selected_copy_indices: Vec<usize>,
    pub selected_paths: Vec<PathBuf>,
    pub selected_logical_bytes: u128,
    pub expected_content: GuardianContent,
    pub guardian: GuardianAssessment,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanupPreview {
    pub status: CleanupPlanStatus,
    pub source_scan_complete: bool,
    pub groups: Vec<CleanupGroupPreview>,
    pub selected_groups: usize,
    pub selected_copies: usize,
    pub selected_paths: usize,
    pub requested_logical_bytes: u128,
    pub verified_logical_bytes: u128,
    pub blocked_groups: usize,
}

impl CleanupPreview {
    pub fn ready_for_review(&self) -> bool {
        self.status == CleanupPlanStatus::ReadyForReview
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn check_cancel(cancellation: &ScanCancellation) -> io::Result<()> {
    if cancellation.is_cancelled() {
        return Err(io::Error::other("Cleanup simulation cancelled"));
    }

    Ok(())
}

/// Simulate an exact-duplicate cleanup selection.
///
/// Selections contain (group index, independent copy index).
/// The duplicate report must contain BLAKE3 hashes.
///
/// This function never deletes, moves or modifies file content.
/// Its output is advisory and cannot authorize cleanup.
pub fn simulate_duplicate_cleanup(
    report: &AdvancedDuplicateReport,
    selections: &[(usize, usize)],
    cancellation: &ScanCancellation,
) -> io::Result<CleanupPreview> {
    check_cancel(cancellation)?;

    if selections.len() > MAX_CLEANUP_PATHS {
        return Err(invalid("Cleanup selection limit exceeded"));
    }

    let mut selection = DuplicateSelection::new(report)?;

    let unique: BTreeSet<_> = selections.iter().copied().collect();

    let mut by_group: BTreeMap<usize, Vec<usize>> = BTreeMap::new();

    for (group, copy) in unique {
        check_cancel(cancellation)?;

        selection.set_copy(group, copy, true)?;

        by_group.entry(group).or_default().push(copy);
    }

    let selection_summary = selection.summary();

    if selection_summary.selected_paths > MAX_CLEANUP_PATHS {
        return Err(invalid("Cleanup path limit exceeded"));
    }

    // Bound the total verification work across all
    // selected groups before reading file contents.
    let mut candidate_count = 0usize;

    for &group_index in by_group.keys() {
        for copy in &report.groups[group_index].copies {
            candidate_count = candidate_count
                .checked_add(copy.paths.len())
                .ok_or_else(|| invalid("Cleanup candidate count overflow"))?;

            if candidate_count > MAX_CLEANUP_PATHS {
                return Err(invalid("Cleanup candidate limit exceeded"));
            }
        }
    }

    let mut preview = CleanupPreview {
        status: CleanupPlanStatus::NothingSelected,
        source_scan_complete: report.complete,
        groups: Vec::new(),
        selected_groups: selection_summary.selected_groups,
        selected_copies: selection_summary.selected_copies,
        selected_paths: selection_summary.selected_paths,
        requested_logical_bytes: selection_summary.potential_logical_bytes,
        verified_logical_bytes: 0,
        blocked_groups: 0,
    };

    for (group_index, copy_indices) in by_group {
        check_cancel(cancellation)?;

        let group = &report.groups[group_index];

        let content = GuardianContent::from_blake3(group.size, &group.hash)?;

        let candidates: Vec<_> = group
            .copies
            .iter()
            .flat_map(GuardianCandidate::from_duplicate_copy)
            .collect();

        let mut selected_paths = Vec::new();

        for &copy_index in &copy_indices {
            selected_paths.extend(group.copies[copy_index].paths.iter().cloned());
        }

        selected_paths.sort();

        let selected_logical_bytes = u128::from(group.size) * copy_indices.len() as u128;

        let guardian = assess_last_copy(&content, &candidates, &selected_paths, cancellation)?;

        if guardian.has_verified_retained_copy() {
            preview.verified_logical_bytes += selected_logical_bytes;
        } else {
            preview.blocked_groups += 1;
        }

        preview.groups.push(CleanupGroupPreview {
            group_index,
            selected_copy_indices: copy_indices,
            selected_paths,
            selected_logical_bytes,
            expected_content: content,
            guardian,
        });
    }

    check_cancel(cancellation)?;

    preview.status = if preview.selected_copies == 0 {
        CleanupPlanStatus::NothingSelected
    } else if preview.blocked_groups != 0 {
        CleanupPlanStatus::BlockedByGuardian
    } else if !preview.source_scan_complete {
        CleanupPlanStatus::BlockedIncompleteScan
    } else {
        CleanupPlanStatus::ReadyForReview
    };

    Ok(preview)
}
