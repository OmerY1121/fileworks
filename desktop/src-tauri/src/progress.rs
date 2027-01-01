mod rate;
use fileonaut::core::operations::{CopyPhase, CopyProgress};
use serde::Serialize;
use std::path::Path;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;

#[derive(Debug, Clone, Serialize)]
pub struct ProgressSnapshot {
    pub phase: String,
    pub current_file: String,
    pub transferred_bytes: f64,
    pub session_bytes: f64,
    pub total_bytes: f64,
    pub percentage: f64,
    pub completed_files: usize,
    pub total_files: usize,
    pub bytes_per_second: f64,
    pub remaining_seconds: Option<f64>,
}

pub(super) struct Control {
    id: String,
    pub cancel: AtomicBool,
    cancellable: bool,
    started: Instant,
    rate: rate::Rate,
    pub(super) pace: Mutex<crate::workspace_tools::Pace>,
    progress: Mutex<ProgressSnapshot>,
}

impl Control {
    pub fn new(id: String, cancellable: bool) -> Self {
        Self {
            id,
            cancel: AtomicBool::new(false),
            cancellable,
            started: Instant::now(),
            rate: rate::Rate::default(),
            pace: Mutex::default(),
            progress: Mutex::new(ProgressSnapshot {
                phase: "Preparing".into(),
                current_file: String::new(),
                transferred_bytes: 0.0,
                session_bytes: 0.0,
                total_bytes: 0.0,
                percentage: 0.0,
                completed_files: 0,
                total_files: 0,
                bytes_per_second: 0.0,
                remaining_seconds: None,
            }),
        }
    }

    pub fn snapshot(&self) -> Result<ProgressSnapshot, String> {
        self.progress
            .lock()
            .map(|value| value.clone())
            .map_err(|_| "Progress unavailable".into())
    }

    pub fn copy_progress(
        &self,
        event: CopyProgress,
        path: &Path,
        base: u128,
        completed: usize,
        total: u128,
        files: usize,
    ) {
        if matches!(event.phase, CopyPhase::Copying | CopyPhase::Completed)
            && let Ok(mut pace) = self.pace.lock()
        {
            pace.account(base + u128::from(event.bytes_copied), &self.cancel);
        }
        let intermediate = event.phase == CopyPhase::Copying
            && event.bytes_copied > 0
            && event.bytes_copied < event.total_bytes;
        if !self.rate.show(event.elapsed, intermediate) {
            return;
        }
        let transferred = (base + u128::from(event.bytes_copied)) as f64;

        let total = total as f64;

        let completed_files = completed + usize::from(event.phase == CopyPhase::Completed);

        let seconds = self.started.elapsed().as_secs_f64();

        // Already verified bytes in a resumed file advance progress, not throughput.
        let session_bytes = self.pace.lock().map_or(0., |pace| pace.written as f64);
        let speed = if seconds > 0.0 {
            session_bytes / seconds
        } else {
            0.0
        };

        let percentage = if total > 0.0 {
            (transferred / total * 100.0).clamp(0.0, 100.0)
        } else if completed_files == files {
            100.0
        } else {
            0.0
        };

        if let Ok(mut snapshot) = self.progress.lock() {
            *snapshot = ProgressSnapshot {
                phase: format!("{:?}", event.phase),
                current_file: path.to_string_lossy().into_owned(),
                transferred_bytes: transferred,
                session_bytes,
                total_bytes: total,
                percentage,
                completed_files,
                total_files: files,
                bytes_per_second: speed,
                remaining_seconds: if speed > 0.0 && event.phase == CopyPhase::Copying {
                    Some((total - transferred).max(0.0) / speed)
                } else {
                    None
                },
            };
        }
    }
}

static ACTIVE: Mutex<Option<Arc<Control>>> = Mutex::new(None);

pub(super) struct ActiveJob {
    pub control: Arc<Control>,
}

impl Drop for ActiveJob {
    fn drop(&mut self) {
        if let Ok(pace) = self.control.pace.lock() {
            crate::workspace_tools::remember(
                &self.control.id,
                pace.written,
                self.control.started.elapsed().as_secs_f64(),
            );
        }
        if let Ok(mut active) = ACTIVE.lock()
            && active
                .as_ref()
                .is_some_and(|job| Arc::ptr_eq(job, &self.control))
        {
            *active = None;
        }
    }
}

pub(super) fn register(id: String, cancellable: bool) -> Result<ActiveJob, String> {
    if id.is_empty() || id.len() > 128 {
        return Err("Invalid job identifier".into());
    }

    let mut active = ACTIVE
        .lock()
        .map_err(|_| "Operation state unavailable".to_owned())?;

    if active.is_some() {
        return Err("Another operation is running".into());
    }

    let control = Arc::new(Control::new(id, cancellable));

    *active = Some(Arc::clone(&control));

    Ok(ActiveJob { control })
}

fn find_job(id: &str) -> Result<Option<Arc<Control>>, String> {
    let active = ACTIVE
        .lock()
        .map_err(|_| "Operation state unavailable".to_owned())?;

    Ok(active.as_ref().filter(|job| job.id == id).cloned())
}

#[tauri::command]
pub fn get_operation_progress(job_id: String) -> Result<Option<ProgressSnapshot>, String> {
    find_job(&job_id)?.map(|job| job.snapshot()).transpose()
}

#[tauri::command]
pub fn cancel_file_operation(job_id: String) -> Result<bool, String> {
    let Some(job) = find_job(&job_id)? else {
        return Ok(false);
    };

    if !job.cancellable {
        return Ok(false);
    }

    job.cancel.store(true, Ordering::Relaxed);

    Ok(true)
}
