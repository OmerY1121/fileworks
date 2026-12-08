pub(crate) mod review;
mod simulation;

use super::{AdvancedDuplicateReport, ScanCancellation, current_report};
use fileworks::core::storage::{CleanupPlanStatus, CleanupPreview, simulate_duplicate_cleanup};
use serde_json::{Value, json};
use std::sync::Arc;

const MAX_SELECTIONS: usize = fileworks::core::storage::MAX_CLEANUP_PATHS;

fn simulations() -> &'static simulation::SimulationStore {
    static STORE: std::sync::OnceLock<simulation::SimulationStore> = std::sync::OnceLock::new();
    STORE.get_or_init(simulation::SimulationStore::default)
}

#[tauri::command]
pub fn storage_cancel_cleanup_simulation(job_id: String) -> Result<bool, String> {
    simulations().cancel(&job_id)
}

fn status_name(status: &CleanupPlanStatus) -> &'static str {
    match status {
        CleanupPlanStatus::NothingSelected => "nothing-selected",
        CleanupPlanStatus::ReadyForReview => "ready-for-review",
        CleanupPlanStatus::BlockedByGuardian => "blocked-by-guardian",
        CleanupPlanStatus::BlockedIncompleteScan => "blocked-incomplete-scan",
    }
}

fn build_preview(
    report: &AdvancedDuplicateReport,
    selections: &[(usize, usize)],
    cancellation: &ScanCancellation,
) -> Result<CleanupPreview, String> {
    if selections.len() > MAX_SELECTIONS {
        return Err("Cleanup selection limit exceeded".into());
    }

    simulate_duplicate_cleanup(report, selections, cancellation).map_err(|error| error.to_string())
}

fn ensure_current_report(
    original: &Arc<AdvancedDuplicateReport>,
    current: &Arc<AdvancedDuplicateReport>,
) -> Result<(), String> {
    if !Arc::ptr_eq(original, current) {
        return Err("Duplicate scan changed".into());
    }

    Ok(())
}

fn preview_response(preview: &CleanupPreview) -> Value {
    let groups: Vec<_> = preview
        .groups
        .iter()
        .map(|group| {
            let paths: Vec<_> = group
                .selected_paths
                .iter()
                .map(|path| path.to_string_lossy())
                .collect();

            json!({
                "group_index": group.group_index,
                "selected_copy_indices": group.selected_copy_indices,
                "selected_paths": paths,
                "selected_logical_bytes":
                    group.selected_logical_bytes.to_string(),
                "retained_copy_verified":
                    group.guardian.has_verified_retained_copy(),
            })
        })
        .collect();

    json!({
        "status": status_name(&preview.status),
        "source_scan_complete": preview.source_scan_complete,
        "ready_for_review": preview.ready_for_review(),
        "selected_groups": preview.selected_groups,
        "selected_copies": preview.selected_copies,
        "selected_paths": preview.selected_paths,
        "requested_logical_bytes":
            preview.requested_logical_bytes.to_string(),
        "verified_logical_bytes":
            preview.verified_logical_bytes.to_string(),
        "blocked_groups": preview.blocked_groups,
        "physical_space_reclaimed": false,
        "advisory_only": true,
        "groups": groups,
    })
}

#[tauri::command]
pub async fn storage_cleanup_preview(
    job_id: String,
    duplicate_job_id: String,
    directory_job_id: String,
    selections: Vec<(usize, usize)>,
) -> Result<Value, String> {
    if selections.len() > MAX_SELECTIONS {
        return Err("Cleanup selection limit exceeded".into());
    }

    let lease = crate::storage::coordination::duplicates(false)?;
    let simulation = simulations().start(job_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let _lease = lease;
        let report = current_report(&duplicate_job_id, &directory_job_id)?;
        let preview = build_preview(&report, &selections, &simulation.cancellation)?;

        let current = current_report(&duplicate_job_id, &directory_job_id)?;

        ensure_current_report(&report, &current)?;

        let response = preview_response(&preview);
        simulation.finish(|| Ok(response))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_preview(status: CleanupPlanStatus) -> CleanupPreview {
        CleanupPreview {
            status,
            source_scan_complete: true,
            groups: Vec::new(),
            selected_groups: 0,
            selected_copies: 0,
            selected_paths: 0,
            requested_logical_bytes: 0,
            verified_logical_bytes: 0,
            blocked_groups: 0,
        }
    }

    #[test]
    fn cleanup_status_mapping_is_stable() {
        assert_eq!(
            status_name(&CleanupPlanStatus::NothingSelected),
            "nothing-selected"
        );
        assert_eq!(
            status_name(&CleanupPlanStatus::ReadyForReview),
            "ready-for-review"
        );
        assert_eq!(
            status_name(&CleanupPlanStatus::BlockedByGuardian),
            "blocked-by-guardian"
        );
        assert_eq!(
            status_name(&CleanupPlanStatus::BlockedIncompleteScan),
            "blocked-incomplete-scan"
        );
    }

    #[test]
    fn cleanup_preview_is_advisory_only() {
        let preview = sample_preview(CleanupPlanStatus::ReadyForReview);

        let response = preview_response(&preview);

        assert_eq!(response["ready_for_review"], true);
        assert_eq!(response["advisory_only"], true);
        assert_eq!(response["physical_space_reclaimed"], false);
    }

    #[test]
    fn blocked_preview_cannot_be_ready() {
        for status in [
            CleanupPlanStatus::NothingSelected,
            CleanupPlanStatus::BlockedByGuardian,
            CleanupPlanStatus::BlockedIncompleteScan,
        ] {
            let response = preview_response(&sample_preview(status));

            assert_eq!(response["ready_for_review"], false);
        }
    }

    #[test]
    fn cleanup_byte_counts_preserve_integer_precision() {
        let mut preview = sample_preview(CleanupPlanStatus::ReadyForReview);

        preview.requested_logical_bytes = u128::MAX;
        preview.verified_logical_bytes = u128::MAX - 1;

        let response = preview_response(&preview);

        assert_eq!(response["requested_logical_bytes"], u128::MAX.to_string());
        assert_eq!(
            response["verified_logical_bytes"],
            (u128::MAX - 1).to_string()
        );
    }

    #[test]
    fn oversized_cleanup_selection_is_rejected() {
        let report = AdvancedDuplicateReport::default();
        let selections = vec![(0, 0); MAX_SELECTIONS + 1];

        assert!(build_preview(&report, &selections, &ScanCancellation::new(),).is_err());
    }

    #[test]
    fn invalid_cleanup_selection_is_rejected() {
        let report = AdvancedDuplicateReport::default();

        assert!(
            build_preview(
                &report,
                &[(usize::MAX, usize::MAX)],
                &ScanCancellation::new(),
            )
            .is_err()
        );
    }

    #[test]
    fn cancelled_cleanup_simulation_is_rejected() {
        let report = AdvancedDuplicateReport::default();
        let cancellation = ScanCancellation::new();

        cancellation.cancel();

        assert!(build_preview(&report, &[], &cancellation,).is_err());
    }

    #[test]
    fn replaced_duplicate_report_invalidates_preview() {
        let original = Arc::new(AdvancedDuplicateReport::default());

        let same = Arc::clone(&original);

        let replacement = Arc::new(AdvancedDuplicateReport::default());

        assert!(ensure_current_report(&original, &same).is_ok());

        assert!(ensure_current_report(&original, &replacement).is_err());
    }
}
