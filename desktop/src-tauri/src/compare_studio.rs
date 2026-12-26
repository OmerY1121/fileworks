//! Single bounded read-only worker. IDs cannot be reused within a desktop process.
use fileworks::core::compare_merge::{CompareRequest, MAX_REQUEST_BYTES, run_comparison};
use fileworks::core::storage::ScanCancellation;
use std::sync::Mutex;
use tauri::Manager;

const MAX_ID: u64 = (1 << 53) - 1;
struct Active {
    id: u64,
    cancellation: ScanCancellation,
}
struct State {
    last_id: u64,
    active: Option<Active>,
}
static STATE: Mutex<State> = Mutex::new(State {
    last_id: 0,
    active: None,
});
struct Job {
    id: u64,
    cancellation: ScanCancellation,
}
impl Job {
    fn begin(id: u64) -> Result<Self, String> {
        let mut state = STATE.lock().map_err(|_| "Comparison state unavailable")?;
        if state.active.is_some() {
            return Err("Comparison already running".into());
        }
        if id <= state.last_id || id > MAX_ID {
            return Err("Invalid or reused comparison job ID".into());
        }
        let cancellation = ScanCancellation::new();
        state.last_id = id;
        state.active = Some(Active {
            id,
            cancellation: cancellation.clone(),
        });
        Ok(Self { id, cancellation })
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        if let Ok(mut state) = STATE.lock()
            && state
                .active
                .as_ref()
                .is_some_and(|active| active.id == self.id)
        {
            state.active = None;
        }
    }
}
#[tauri::command]
pub fn compare_studio_cancel(job_id: u64) -> Result<bool, String> {
    let state = STATE.lock().map_err(|_| "Comparison state unavailable")?;
    if let Some(active) = state.active.as_ref().filter(|active| active.id == job_id) {
        active.cancellation.cancel();
        Ok(true)
    } else {
        Ok(false)
    }
}
#[tauri::command]
pub fn compare_studio_last_id() -> Result<u64, String> {
    Ok(STATE
        .lock()
        .map_err(|_| "Comparison state unavailable")?
        .last_id)
}
#[tauri::command]
pub async fn compare_studio_run(
    app: tauri::AppHandle,
    job_id: u64,
    request_json: String,
) -> Result<String, String> {
    if request_json.len() > MAX_REQUEST_BYTES {
        return Err("Comparison request too large".into());
    }
    let request = CompareRequest::parse(&request_json)?;
    request.validate()?;
    if !matches!(request, CompareRequest::File { .. }) {
        fileworks::license::Feature::Studio.require()?;
    }
    let root = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    let job = Job::begin(job_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        for path in request.paths() {
            crate::protected_data::protect(&root, path).map_err(|e| e.to_string())?;
        }
        let result = run_comparison(request, job.cancellation.clone());
        drop(job);
        result
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn job_admission_cancel_and_reuse() {
        let job = Job::begin(1).unwrap();
        assert!(Job::begin(2).is_err());
        assert!(!compare_studio_cancel(2).unwrap());
        assert!(compare_studio_cancel(1).unwrap());
        assert!(job.cancellation.is_cancelled());
        drop(job);
        assert!(Job::begin(1).is_err());
        assert!(Job::begin(MAX_ID + 1).is_err());
        let next = Job::begin(2).unwrap();
        assert!(!compare_studio_cancel(1).unwrap());
        assert!(!next.cancellation.is_cancelled());
    }
}

pub(super) mod session;
