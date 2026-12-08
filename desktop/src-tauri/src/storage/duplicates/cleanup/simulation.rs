use crate::storage::{ScanCancellation, coordination::UsedIds, validate_job_id};
use std::sync::Mutex;

#[derive(Default)]
struct State {
    used: UsedIds,
    active: Option<(String, ScanCancellation)>,
}

#[derive(Default)]
pub(super) struct SimulationStore(Mutex<State>);

pub(super) struct Simulation<'a> {
    store: &'a SimulationStore,
    id: String,
    pub(super) cancellation: ScanCancellation,
}

impl SimulationStore {
    pub(super) fn start(&self, id: String) -> Result<Simulation<'_>, String> {
        validate_job_id(&id)?;
        let mut state = self
            .0
            .lock()
            .map_err(|_| "Cleanup simulation state unavailable")?;
        if state.active.is_some() {
            return Err("Cleanup simulation already in progress".into());
        }
        state.used.reserve(&id)?;
        let cancellation = ScanCancellation::new();
        state.active = Some((id.clone(), cancellation.clone()));
        Ok(Simulation {
            store: self,
            id,
            cancellation,
        })
    }

    pub(super) fn cancel(&self, id: &str) -> Result<bool, String> {
        validate_job_id(id)?;
        let state = self
            .0
            .lock()
            .map_err(|_| "Cleanup simulation state unavailable")?;
        if let Some((_, cancellation)) = state.active.as_ref().filter(|(active, _)| active == id) {
            cancellation.cancel();
            return Ok(true);
        }
        Ok(false)
    }
}

impl Simulation<'_> {
    // Linearize cancellation with publication. The callback must only publish
    // already computed data, never perform filesystem work.
    pub(super) fn finish<T>(
        self,
        publish: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        let mut state = self
            .store
            .0
            .lock()
            .map_err(|_| "Cleanup simulation state unavailable")?;
        if self.cancellation.is_cancelled() {
            return Err("Cleanup simulation cancelled".into());
        }
        let result = publish();
        state.active = None;
        result
    }
}

impl Drop for Simulation<'_> {
    fn drop(&mut self) {
        let Ok(mut state) = self.store.0.lock() else {
            return;
        };
        if state.active.as_ref().is_some_and(|(id, _)| id == &self.id) {
            state.active = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_simulation_at_a_time_and_ids_are_not_reused() {
        let store = SimulationStore::default();
        let first = store.start("first".into()).unwrap();
        assert!(store.start("second".into()).is_err());
        drop(first);
        assert!(store.start("first".into()).is_err());
        assert!(store.start("second".into()).is_ok());
    }

    #[test]
    fn invalid_id_is_rejected_without_consuming_slot() {
        let store = SimulationStore::default();
        assert!(store.start("../invalid".into()).is_err());
        assert!(store.start("valid".into()).is_ok());
    }

    #[test]
    fn cancellation_is_scoped_and_prevents_publication() {
        let store = SimulationStore::default();
        let job = store.start("first".into()).unwrap();
        assert!(!store.cancel("other").unwrap());
        assert!(!job.cancellation.is_cancelled());
        assert!(store.cancel("first").unwrap());
        assert!(job.cancellation.is_cancelled());
        assert!(
            job.finish(|| -> Result<(), String> { panic!("cancelled job published") })
                .is_err()
        );
        assert!(store.start("second".into()).is_ok());
    }

    #[test]
    fn completed_simulation_cannot_be_cancelled_later() {
        let store = SimulationStore::default();
        let job = store.start("first".into()).unwrap();
        assert_eq!(job.finish(|| Ok(42)).unwrap(), 42);
        assert!(!store.cancel("first").unwrap());
        let next = store.start("second".into()).unwrap();
        assert!(!store.cancel("first").unwrap());
        assert!(!next.cancellation.is_cancelled());
    }

    #[test]
    fn publication_failure_releases_slot() {
        let store = SimulationStore::default();
        let job = store.start("first".into()).unwrap();
        assert!(job.finish(|| Err::<(), _>("failed".into())).is_err());
        assert!(store.start("second".into()).is_ok());
    }
}
