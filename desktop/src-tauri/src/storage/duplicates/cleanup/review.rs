pub(crate) mod execution;

use super::{
    AdvancedDuplicateReport, CleanupPreview, MAX_SELECTIONS, ScanCancellation, build_preview,
    current_report, ensure_current_report, preview_response,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Clone)]
struct PendingReview {
    id: String,
    duplicate_job_id: String,
    directory_job_id: String,
    report: Arc<AdvancedDuplicateReport>,
    preview: CleanupPreview,
}

impl PendingReview {
    fn validate_current(&self, current: &Arc<AdvancedDuplicateReport>) -> Result<(), String> {
        ensure_current_report(&self.report, current)
    }

    fn response(&self) -> Value {
        let mut response = preview_response(&self.preview);

        response["plan_id"] = json!(self.id);

        response
    }
}

#[derive(Default)]
struct ReviewState {
    generation: u64,
    preparing: bool,
    pending: Option<PendingReview>,
    active: Option<execution::ActiveExecution>,
}

#[derive(Default)]
struct ReviewStore {
    state: Mutex<ReviewState>,
}

struct Reservation<'a> {
    store: &'a ReviewStore,
    generation: u64,
}

impl ReviewStore {
    fn invalidate_pending(&self) -> Result<(), String> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| "Cleanup review lock unavailable")?;
        state.pending = None;
        Ok(())
    }

    fn reserve(&self) -> Result<Reservation<'_>, String> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| "Cleanup review lock unavailable".to_owned())?;

        if state.preparing || state.active.is_some() {
            return Err("Cleanup review already in progress".into());
        }

        let generation = state
            .generation
            .checked_add(1)
            .ok_or_else(|| "Cleanup plan identifier exhausted".to_owned())?;

        state.generation = generation;
        state.pending = None;
        state.preparing = true;

        Ok(Reservation {
            store: self,
            generation,
        })
    }

    fn snapshot(&self, id: &str) -> Result<PendingReview, String> {
        let state = self
            .state
            .lock()
            .map_err(|_| "Cleanup review lock unavailable".to_owned())?;

        state
            .pending
            .as_ref()
            .filter(|plan| plan.id == id)
            .cloned()
            .ok_or_else(|| "Cleanup plan unavailable or expired".into())
    }

    fn take(&self, id: &str) -> Result<PendingReview, String> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| "Cleanup review lock unavailable".to_owned())?;

        if !state.pending.as_ref().is_some_and(|plan| plan.id == id) {
            return Err("Cleanup plan unavailable or expired".into());
        }

        state
            .pending
            .take()
            .ok_or_else(|| "Cleanup plan unavailable".into())
    }
}

impl Reservation<'_> {
    fn publish(
        self,
        duplicate_job_id: String,
        directory_job_id: String,
        report: Arc<AdvancedDuplicateReport>,
        preview: CleanupPreview,
    ) -> Result<Option<String>, String> {
        let mut state = self
            .store
            .state
            .lock()
            .map_err(|_| "Cleanup review lock unavailable".to_owned())?;

        if !state.preparing || state.generation != self.generation {
            return Err("Cleanup review reservation expired".into());
        }

        if !preview.ready_for_review() {
            return Ok(None);
        }

        let id = format!("cleanup-{}", self.generation);

        state.pending = Some(PendingReview {
            id: id.clone(),
            duplicate_job_id,
            directory_job_id,
            report,
            preview,
        });

        Ok(Some(id))
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        let Ok(mut state) = self.store.state.lock() else {
            return;
        };

        if state.generation == self.generation {
            state.preparing = false;
        }
    }
}

fn review_store() -> &'static ReviewStore {
    static STORE: OnceLock<ReviewStore> = OnceLock::new();

    STORE.get_or_init(ReviewStore::default)
}

pub(in crate::storage) fn invalidate_pending() -> Result<(), String> {
    review_store().invalidate_pending()
}

#[tauri::command]
pub async fn storage_prepare_cleanup_plan(
    job_id: String,
    duplicate_job_id: String,
    directory_job_id: String,
    selections: Vec<(usize, usize)>,
) -> Result<Value, String> {
    if selections.len() > MAX_SELECTIONS {
        return Err("Cleanup selection limit exceeded".into());
    }

    let lease = crate::storage::coordination::duplicates(false)?;
    let simulation = super::simulations().start(job_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let _lease = lease;
        let reservation = review_store().reserve()?;

        let report = current_report(&duplicate_job_id, &directory_job_id)?;

        let preview = build_preview(&report, &selections, &simulation.cancellation)?;

        let current = current_report(&duplicate_job_id, &directory_job_id)?;

        ensure_current_report(&report, &current)?;

        let mut response = preview_response(&preview);

        simulation.finish(|| {
            let plan_id =
                reservation.publish(duplicate_job_id, directory_job_id, report, preview)?;
            response["plan_id"] = json!(plan_id);
            Ok(response)
        })
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn storage_get_cleanup_plan(plan_id: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _lease = crate::storage::coordination::duplicates(false)?;
        let plan = review_store().snapshot(&plan_id)?;

        let current = current_report(&plan.duplicate_job_id, &plan.directory_job_id)?;

        plan.validate_current(&current)?;

        Ok(plan.response())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn storage_discard_cleanup_plan(plan_id: String) -> Result<(), String> {
    drop(review_store().take(&plan_id)?);

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::CleanupPlanStatus;
    use super::*;

    fn preview(status: CleanupPlanStatus) -> CleanupPreview {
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

    fn ready_plan(store: &ReviewStore) -> String {
        store
            .reserve()
            .unwrap()
            .publish(
                "duplicates-1".into(),
                "directory-1".into(),
                Arc::new(AdvancedDuplicateReport::default()),
                preview(CleanupPlanStatus::ReadyForReview),
            )
            .unwrap()
            .unwrap()
    }

    #[test]
    fn ready_plan_preserves_backend_context() {
        let store = ReviewStore::default();
        let id = ready_plan(&store);
        let plan = store.snapshot(&id).unwrap();

        assert_eq!(plan.id, id);
        assert_eq!(plan.duplicate_job_id, "duplicates-1");
        assert_eq!(plan.directory_job_id, "directory-1");
        assert!(plan.preview.ready_for_review());
        assert_eq!(plan.response()["plan_id"], id);
    }

    #[test]
    fn blocked_plans_receive_no_identifier() {
        let store = ReviewStore::default();

        for status in [
            CleanupPlanStatus::NothingSelected,
            CleanupPlanStatus::BlockedByGuardian,
            CleanupPlanStatus::BlockedIncompleteScan,
        ] {
            let result = store
                .reserve()
                .unwrap()
                .publish(
                    "duplicates-1".into(),
                    "directory-1".into(),
                    Arc::new(AdvancedDuplicateReport::default()),
                    preview(status),
                )
                .unwrap();

            assert!(result.is_none());
        }
    }

    #[test]
    fn new_preparation_invalidates_previous_plan() {
        let store = ReviewStore::default();
        let old = ready_plan(&store);

        let reservation = store.reserve().unwrap();

        assert!(store.snapshot(&old).is_err());

        drop(reservation);

        assert!(store.snapshot(&old).is_err());
    }

    #[test]
    fn concurrent_preparation_is_rejected() {
        let store = ReviewStore::default();
        let reservation = store.reserve().unwrap();

        assert!(store.reserve().is_err());

        drop(reservation);

        assert!(store.reserve().is_ok());
    }

    #[test]
    fn abandoned_reservation_releases_preparation_slot() {
        let store = ReviewStore::default();

        {
            let _reservation = store.reserve().unwrap();
        }

        let id = ready_plan(&store);

        assert!(store.snapshot(&id).is_ok());
    }

    #[test]
    fn incorrect_identifier_cannot_consume_plan() {
        let store = ReviewStore::default();
        let id = ready_plan(&store);

        assert!(store.take("invalid-id").is_err());
        assert!(store.snapshot(&id).is_ok());
    }

    #[test]
    fn plan_can_only_be_consumed_once() {
        let store = ReviewStore::default();
        let id = ready_plan(&store);

        assert!(store.take(&id).is_ok());
        assert!(store.take(&id).is_err());
        assert!(store.snapshot(&id).is_err());
    }

    #[test]
    fn replaced_report_invalidates_plan() {
        let store = ReviewStore::default();
        let id = ready_plan(&store);
        let plan = store.snapshot(&id).unwrap();

        let same = Arc::clone(&plan.report);
        let different = Arc::new(AdvancedDuplicateReport::default());

        assert!(plan.validate_current(&same).is_ok());
        assert!(plan.validate_current(&different).is_err());
    }

    #[test]
    fn invalidation_drops_pending_plan_without_reusing_identifier() {
        let store = ReviewStore::default();
        let previous = ready_plan(&store);
        store.invalidate_pending().unwrap();
        assert!(store.snapshot(&previous).is_err());
        assert_ne!(previous, ready_plan(&store));
    }

    #[test]
    fn identifiers_are_not_reused() {
        let store = ReviewStore::default();

        let first = ready_plan(&store);

        store.take(&first).unwrap();

        let second = ready_plan(&store);

        assert_ne!(first, second);
        assert!(store.snapshot(&first).is_err());
        assert!(store.snapshot(&second).is_ok());
    }
    #[test]
    fn cancelled_simulation_cannot_publish_review_plan() {
        let store = ReviewStore::default();
        let simulations = super::super::simulation::SimulationStore::default();
        let job = simulations.start("prepare-1".into()).unwrap();
        let reservation = store.reserve().unwrap();
        assert!(simulations.cancel("prepare-1").unwrap());
        let result = job.finish(|| {
            reservation.publish(
                "duplicates-1".into(),
                "directory-1".into(),
                Arc::new(AdvancedDuplicateReport::default()),
                preview(CleanupPlanStatus::ReadyForReview),
            )
        });
        assert!(result.is_err());
        assert!(store.snapshot("cleanup-1").is_err());
        assert!(store.reserve().is_ok());
    }
}
