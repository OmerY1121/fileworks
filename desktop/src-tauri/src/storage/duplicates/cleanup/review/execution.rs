pub(crate) mod recovery;

use super::{PendingReview, ReviewStore, ScanCancellation, current_report, review_store};
use crate::storage::validate_directory;
use fileonaut::core::journal::Journal;
use fileonaut::core::storage::{
    CleanupExecutionReport, CleanupExecutionStatus, execute_duplicate_cleanup,
};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::Manager;

pub(super) struct ActiveExecution {
    id: String,
    cancellation: Arc<ScanCancellation>,
}

struct ExecutionGuard<'a> {
    store: &'a ReviewStore,
    plan: PendingReview,
    cancellation: Arc<ScanCancellation>,
}

impl ReviewStore {
    fn claim(&self, id: &str, confirmed: bool) -> Result<ExecutionGuard<'_>, String> {
        if !confirmed {
            return Err("Explicit cleanup confirmation required".into());
        }

        let mut state = self
            .state
            .lock()
            .map_err(|_| "Cleanup review lock unavailable".to_owned())?;

        if state.preparing || state.active.is_some() {
            return Err("Cleanup backend busy".into());
        }

        if !state.pending.as_ref().is_some_and(|plan| plan.id == id) {
            return Err("Cleanup plan unavailable or expired".into());
        }

        let plan = state
            .pending
            .take()
            .ok_or_else(|| "Cleanup plan unavailable".to_owned())?;

        let cancellation = Arc::new(ScanCancellation::new());

        state.active = Some(ActiveExecution {
            id: plan.id.clone(),
            cancellation: Arc::clone(&cancellation),
        });

        Ok(ExecutionGuard {
            store: self,
            plan,
            cancellation,
        })
    }

    fn cancel_execution(&self, id: &str) -> Result<(), String> {
        let state = self
            .state
            .lock()
            .map_err(|_| "Cleanup review lock unavailable".to_owned())?;

        let active = state
            .active
            .as_ref()
            .filter(|execution| execution.id == id)
            .ok_or_else(|| "Cleanup execution unavailable".to_owned())?;

        active.cancellation.cancel();

        Ok(())
    }
}

impl Drop for ExecutionGuard<'_> {
    fn drop(&mut self) {
        let Ok(mut state) = self.store.state.lock() else {
            return;
        };

        if state
            .active
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(&active.cancellation, &self.cancellation))
        {
            state.active = None;
        }
    }
}

fn error_text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn ensure_directory(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err("Absolute application directory required".into());
    }

    let mut ancestor = path;

    loop {
        match fs::symlink_metadata(ancestor) {
            Ok(_) => break,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                ancestor = ancestor.parent().ok_or("Invalid application directory")?;
            }
            Err(error) => return Err(error_text(error)),
        }
    }

    validate_directory(ancestor)?;

    fs::create_dir_all(path).map_err(error_text)?;

    validate_directory(path)?;

    let canonical = fs::canonicalize(path).map_err(error_text)?;

    validate_directory(&canonical)?;

    Ok(canonical)
}

fn protect_application_data(root: &Path, plan: &PendingReview) -> Result<(), String> {
    for group in &plan.preview.groups {
        let original = plan
            .report
            .groups
            .get(group.group_index)
            .ok_or("Cleanup group unavailable")?;

        for copy in &original.copies {
            for path in &copy.paths {
                let canonical = fs::canonicalize(path).map_err(error_text)?;

                if canonical.starts_with(root) {
                    return Err("Cleanup cannot include Fileonaut application data".into());
                }
            }
        }
    }

    Ok(())
}

fn execution_response(report: &CleanupExecutionReport) -> Value {
    let status = match &report.status {
        CleanupExecutionStatus::Completed => "completed",
        CleanupExecutionStatus::Cancelled => "cancelled",
        CleanupExecutionStatus::Stopped => "stopped",
    };

    let items: Vec<_> = report
        .items
        .iter()
        .map(|item| {
            json!({
                "source": item.source.to_string_lossy(),
                "destination": item.destination.to_string_lossy(),
                "operation_id": item.operation_id,
                "completed": item.completed,
                "error": item.error,
            })
        })
        .collect();

    json!({
        "status": status,
        "recovery_directory":
            report.recovery_directory.to_string_lossy(),
        "planned_paths": report.planned_paths,
        "completed_paths": report.completed_paths,
        "remaining_paths": report.remaining_paths(),
        "permanent_deletion": false,
        "physical_space_measured": false,
        "physical_space_reclaimed": null,
        "items": items,
    })
}

fn execute_plan(
    app_root: &Path,
    plan: &PendingReview,
    cancellation: &ScanCancellation,
    verify_current: impl FnOnce() -> Result<(), String>,
) -> Result<Value, String> {
    if cancellation.is_cancelled() {
        return Err("Cleanup execution cancelled".into());
    }

    if !plan.preview.ready_for_review() {
        return Err("Cleanup plan is not ready".into());
    }

    let root = ensure_directory(app_root)?;

    protect_application_data(&root, plan)?;

    let journal_root = ensure_directory(&root.join("journal"))?;

    let recovery_root = ensure_directory(&root.join("cleanup-recovery"))?;

    let journal = Journal::open(&journal_root).map_err(error_text)?;

    verify_current()?;

    // The Core implementation owns the cross-process lock.
    // Do not acquire process_lock::acquire again here.
    let result = execute_duplicate_cleanup(
        &journal,
        &plan.report,
        &plan.preview,
        &recovery_root,
        true,
        cancellation,
    )
    .map_err(error_text)?;

    Ok(execution_response(&result))
}

#[tauri::command]
pub async fn storage_execute_cleanup_plan(
    app: tauri::AppHandle,
    plan_id: String,
    confirmed: bool,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _lease = crate::storage::coordination::directory(true)?;
        if !confirmed {
            return Err("Explicit cleanup confirmation required".into());
        }

        let _operation_guard = crate::file_ops::OPERATION_LOCK
            .try_lock()
            .map_err(|_| "Another Fileonaut operation is active".to_owned())?;

        let execution = review_store().claim(&plan_id, confirmed)?;

        let app_root = app.path().app_local_data_dir().map_err(error_text)?;

        let result = execute_plan(&app_root, &execution.plan, &execution.cancellation, || {
            let current = current_report(
                &execution.plan.duplicate_job_id,
                &execution.plan.directory_job_id,
            )?;

            execution.plan.validate_current(&current)
        });

        crate::storage::finish_storage_mutation(result)
    })
    .await
    .map_err(error_text)?
}

#[tauri::command]
pub fn storage_cancel_cleanup_execution(plan_id: String) -> Result<(), String> {
    review_store().cancel_execution(&plan_id)
}

#[cfg(test)]
mod tests {
    use super::super::super::{CleanupPlanStatus, build_preview};
    use super::super::{AdvancedDuplicateReport, CleanupPreview};
    use super::*;

    fn ready_id(store: &ReviewStore) -> String {
        store
            .reserve()
            .unwrap()
            .publish(
                "duplicates-1".into(),
                "directory-1".into(),
                Arc::new(AdvancedDuplicateReport::default()),
                CleanupPreview {
                    status: CleanupPlanStatus::ReadyForReview,
                    source_scan_complete: true,
                    groups: Vec::new(),
                    selected_groups: 0,
                    selected_copies: 0,
                    selected_paths: 0,
                    requested_logical_bytes: 0,
                    verified_logical_bytes: 0,
                    blocked_groups: 0,
                },
            )
            .unwrap()
            .unwrap()
    }

    pub(super) fn fixture_plan(root: &Path) -> PendingReview {
        let data = root.join("data");

        fs::create_dir(&data).unwrap();

        let content = vec![0x5a; 128 * 1024];

        fs::write(data.join("first.bin"), &content).unwrap();
        fs::write(data.join("second.bin"), &content).unwrap();

        let cancellation = ScanCancellation::new();

        let directory = crate::storage::run_directory_scan(&data, &cancellation).unwrap();

        let report = Arc::new(
            crate::storage::duplicates::run_duplicate_scan(&directory, &cancellation).unwrap(),
        );

        assert_eq!(report.groups.len(), 1);
        assert_eq!(report.groups[0].copies.len(), 2);

        let preview = build_preview(&report, &[(0, 0)], &cancellation).unwrap();

        assert!(preview.ready_for_review());

        PendingReview {
            id: "fixture-plan".into(),
            duplicate_job_id: "duplicates-1".into(),
            directory_job_id: "directory-1".into(),
            report,
            preview,
        }
    }

    #[test]
    fn unconfirmed_execution_preserves_plan() {
        let store = ReviewStore::default();
        let id = ready_id(&store);

        assert!(store.claim(&id, false).is_err());
        assert!(store.snapshot(&id).is_ok());
    }

    #[test]
    fn incorrect_execution_id_preserves_plan() {
        let store = ReviewStore::default();
        let id = ready_id(&store);

        assert!(store.claim("wrong-id", true).is_err());
        assert!(store.snapshot(&id).is_ok());
    }

    #[test]
    fn execution_consumes_plan_and_blocks_preparation() {
        let store = ReviewStore::default();
        let id = ready_id(&store);

        let execution = store.claim(&id, true).unwrap();

        assert!(store.snapshot(&id).is_err());
        assert!(store.claim(&id, true).is_err());
        assert!(store.reserve().is_err());

        drop(execution);

        assert!(store.claim(&id, true).is_err());
    }

    #[test]
    fn cancellation_is_scoped_to_active_plan() {
        let store = ReviewStore::default();
        let id = ready_id(&store);

        let execution = store.claim(&id, true).unwrap();

        assert!(store.cancel_execution("wrong-id").is_err());
        assert!(!execution.cancellation.is_cancelled());

        store.cancel_execution(&id).unwrap();

        assert!(execution.cancellation.is_cancelled());

        drop(execution);

        assert!(store.cancel_execution(&id).is_err());
    }

    #[test]
    fn execution_guard_releases_active_slot() {
        let store = ReviewStore::default();
        let first = ready_id(&store);

        {
            let _execution = store.claim(&first, true).unwrap();
        }

        let second = ready_id(&store);

        assert_ne!(first, second);
        assert!(store.claim(&second, true).is_ok());
    }

    #[test]
    fn approved_cleanup_moves_file_and_records_journal() {
        let fixture = tempfile::tempdir().unwrap();
        let plan = fixture_plan(fixture.path());

        let selected = &plan.preview.groups[0].selected_paths[0];
        let retained = &plan.report.groups[0].copies[1].paths[0];

        let app_root = fixture.path().join("app-data");

        let response = execute_plan(&app_root, &plan, &ScanCancellation::new(), || Ok(())).unwrap();

        assert_eq!(response["status"], "completed");
        assert_eq!(response["completed_paths"], 1);
        assert_eq!(response["remaining_paths"], 0);
        assert_eq!(response["permanent_deletion"], false);
        assert!(response["physical_space_reclaimed"].is_null());

        assert!(!selected.exists());
        assert!(retained.is_file());

        let destination = response["items"][0]["destination"].as_str().unwrap();

        assert_eq!(fs::read(destination).unwrap(), fs::read(retained).unwrap());

        let operation_id = response["items"][0]["operation_id"].as_str().unwrap();

        let journal = Journal::open(app_root.join("journal")).unwrap();

        assert!(journal.get(operation_id).unwrap().finish.is_some());
    }

    #[test]
    fn desktop_process_lock_blocks_core_cleanup() {
        let fixture = tempfile::tempdir().unwrap();
        let plan = fixture_plan(fixture.path());

        let app_root = fixture.path().join("app-data");

        let guard = crate::process_lock::acquire(&app_root.join("journal")).unwrap();

        let result = execute_plan(&app_root, &plan, &ScanCancellation::new(), || Ok(()));

        assert!(result.is_err());

        for copy in &plan.report.groups[0].copies {
            for path in &copy.paths {
                assert!(path.is_file());
            }
        }

        drop(guard);

        let response = execute_plan(&app_root, &plan, &ScanCancellation::new(), || Ok(())).unwrap();

        assert_eq!(response["status"], "completed");
    }

    #[test]
    fn application_data_cannot_be_cleaned() {
        let fixture = tempfile::tempdir().unwrap();
        let plan = fixture_plan(fixture.path());

        let result = execute_plan(
            &fixture.path().join("data"),
            &plan,
            &ScanCancellation::new(),
            || Ok(()),
        );

        assert!(result.is_err());

        for copy in &plan.report.groups[0].copies {
            for path in &copy.paths {
                assert!(path.is_file());
            }
        }
    }

    #[test]
    fn pre_cancelled_execution_does_not_move_files() {
        let fixture = tempfile::tempdir().unwrap();
        let plan = fixture_plan(fixture.path());

        let cancellation = ScanCancellation::new();

        cancellation.cancel();

        let app_root = fixture.path().join("app-data");

        assert!(execute_plan(&app_root, &plan, &cancellation, || Ok(()),).is_err());

        assert!(!app_root.exists());

        for copy in &plan.report.groups[0].copies {
            for path in &copy.paths {
                assert!(path.is_file());
            }
        }
    }

    #[test]
    fn incomplete_execution_reports_remaining_paths() {
        let report = CleanupExecutionReport {
            status: CleanupExecutionStatus::Stopped,
            recovery_directory: PathBuf::from("recovery"),
            planned_paths: 5,
            completed_paths: 2,
            items: Vec::new(),
        };

        let response = execution_response(&report);

        assert_eq!(response["status"], "stopped");
        assert_eq!(response["planned_paths"], 5);
        assert_eq!(response["completed_paths"], 2);
        assert_eq!(response["remaining_paths"], 3);
        assert_eq!(response["permanent_deletion"], false);
    }
}
