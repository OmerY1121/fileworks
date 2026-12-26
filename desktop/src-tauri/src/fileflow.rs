//! Main-window FileFlow preview and native approval for a single no-clobber copy.
use fileworks::{
    core::{directory_move::directory_identity, journal::Journal, storage::ScanCancellation},
    modules::fileflow::{
        FileActionPlan, Trigger, Workflow,
        engine::RunState,
        inputs::{Event, FolderWatcher, IntervalTimer},
        preview::{Review, StepPreview, preview_workflow},
        records::{DefinitionKind, LocalStore},
        safety::{ApprovalInbox, MAX_APPROVED_COPY_BYTES},
    },
};
use serde::Serialize;
use std::{
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::Manager;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

#[derive(Default)]
struct Registry {
    last_id: u64,
    active: Option<ScanCancellation>,
    review: Option<(ApprovalInbox, u64)>,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
    last_id: 0,
    active: None,
    review: None,
});

struct Job(ScanCancellation);

impl Job {
    fn begin(id: u64) -> Result<Self, String> {
        let mut state = REGISTRY
            .lock()
            .map_err(|_| "FileFlow session unavailable")?;
        if state.active.is_some() || id <= state.last_id {
            return Err("FileFlow preview already active or request ID is stale".into());
        }
        let cancellation = ScanCancellation::new();
        state.last_id = id;
        state.active = Some(cancellation.clone());
        state.review = None;
        Ok(Self(cancellation))
    }

    fn take_review(id: u64) -> Result<(Self, ApprovalInbox, u64), String> {
        let mut state = REGISTRY
            .lock()
            .map_err(|_| "FileFlow session unavailable")?;
        if state.active.is_some() || id != state.last_id {
            return Err("FileFlow copy review is busy or stale".into());
        }
        let (inbox, copy_id) = state
            .review
            .take()
            .ok_or("FileFlow copy review is unavailable")?;
        let cancellation = ScanCancellation::new();
        state.active = Some(cancellation.clone());
        Ok((Self(cancellation), inbox, copy_id))
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if let Ok(mut state) = REGISTRY.lock() {
            state.active = None;
        }
    }
}

fn authorize(window: &tauri::WebviewWindow) -> Result<(), String> {
    if window.label() == "main" {
        Ok(())
    } else {
        Err("FileFlow requires the main window".into())
    }
}

fn kind(template: bool) -> DefinitionKind {
    if template {
        DefinitionKind::Template
    } else {
        DefinitionKind::Workflow
    }
}

fn data_root(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_local_data_dir()
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn fileflow_validate_definition(
    window: tauri::WebviewWindow,
    document: String,
) -> Result<(), String> {
    authorize(&window)?;
    Workflow::from_json(document.as_bytes()).map_err(|error| error.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn fileflow_save_definition(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    id: String,
    template: bool,
    document: String,
) -> Result<(), String> {
    authorize(&window)?;
    let workflow = Workflow::from_json(document.as_bytes()).map_err(|error| error.to_string())?;
    let root = data_root(&app)?.join("fileflow");
    tauri::async_runtime::spawn_blocking(move || {
        let store = LocalStore::create(&root).map_err(|error| error.to_string())?;
        store
            .save(kind(template), &id, &workflow)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn fileflow_load_definition(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    id: String,
    template: bool,
) -> Result<String, String> {
    authorize(&window)?;
    let root = data_root(&app)?.join("fileflow");
    tauri::async_runtime::spawn_blocking(move || {
        let store = LocalStore::open(&root).map_err(|error| error.to_string())?;
        let workflow = store
            .load(kind(template), &id)
            .map_err(|error| error.to_string())?;
        let bytes = workflow.to_json().map_err(|error| error.to_string())?;
        String::from_utf8(bytes).map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[derive(Serialize)]
pub struct Response {
    skipped: bool,
    steps: Vec<Step>,
    copy_review: bool,
}

#[derive(Serialize)]
struct Step {
    review: &'static str,
    destination_payload_bytes: u64,
    replacements: usize,
    conflicts: usize,
    detail: Option<String>,
}

fn pick_root(app: &tauri::AppHandle, title: &str, job: &Job) -> Result<PathBuf, String> {
    if job.0.is_cancelled() {
        return Err("FileFlow preview cancelled".into());
    }
    let root = app
        .dialog()
        .file()
        .set_title(title)
        .blocking_pick_folder()
        .ok_or("FileFlow folder selection cancelled")?
        .into_path()
        .map_err(|error| error.to_string())?;
    crate::protected_data::protect(&data_root(app)?, &root).map_err(|error| error.to_string())?;
    Ok(root)
}

enum Observer {
    Folder(FolderWatcher),
    Timer(IntervalTimer),
    #[cfg(windows)]
    Usb(fileworks::modules::fileflow::inputs::UsbWatcher),
}

impl Observer {
    fn new(trigger: &Trigger, root: &Path, now: Instant, limit: Duration) -> Result<Self, String> {
        match trigger {
            Trigger::FileCreated { folder } | Trigger::FileModified { folder } => Ok(Self::Folder(
                FolderWatcher::new(root, folder, NonZeroUsize::new(4096).unwrap())
                    .map_err(|error| error.to_string())?,
            )),
            Trigger::Interval { seconds } if u64::from(*seconds) < limit.as_secs() => Ok(
                Self::Timer(IntervalTimer::new(*seconds, now).map_err(|error| error.to_string())?),
            ),
            Trigger::Interval { .. } => Err(format!(
                "Choose an interval shorter than {} seconds.",
                limit.as_secs()
            )),
            #[cfg(windows)]
            Trigger::UsbConnected { .. } => Ok(Self::Usb(
                fileworks::modules::fileflow::inputs::UsbWatcher::new()
                    .map_err(|error| error.to_string())?,
            )),
            #[cfg(not(windows))]
            Trigger::UsbConnected { .. } => Err("USB trigger monitoring requires Windows.".into()),
            Trigger::Manual {} => {
                Err("Choose a folder, timer or USB trigger for monitoring.".into())
            }
        }
    }

    fn poll(&mut self) -> Result<Vec<Event>, String> {
        match self {
            Self::Folder(watcher) => watcher.poll().map_err(|error| error.to_string()),
            Self::Timer(timer) => Ok(timer.poll(Instant::now()).into_iter().collect()),
            #[cfg(windows)]
            Self::Usb(watcher) => watcher.poll().map_err(|error| error.to_string()),
        }
    }
}

fn event_source(workflow: &Workflow, event: Event, input: &str) -> Result<Option<String>, String> {
    if workflow
        .graph_for_event(&event)
        .map_err(|error| error.to_string())?
        .is_none()
    {
        return Ok(None);
    }
    match event {
        Event::Created(path) | Event::Modified(path) => {
            let path = path.to_str().ok_or("Invalid FileFlow event path")?;
            Ok(Some(if cfg!(windows) {
                path.replace('\\', "/")
            } else {
                path.to_owned()
            }))
        }
        _ => Ok(Some(input.to_owned())),
    }
}

fn wait_for_source(
    workflow: &Workflow,
    root: &Path,
    input: String,
    cancellation: &ScanCancellation,
) -> Result<String, String> {
    if cancellation.is_cancelled() {
        return Err("FileFlow preview cancelled".into());
    }
    let now = Instant::now();
    let limit = Duration::from_secs(60);
    let mut observer = Observer::new(&workflow.trigger, root, now, limit)?;
    loop {
        if cancellation.is_cancelled() {
            return Err("FileFlow preview cancelled".into());
        }
        for event in observer.poll()? {
            if let Some(source) = event_source(workflow, event, &input)? {
                return Ok(source);
            }
        }
        if now.elapsed() >= limit {
            return Err("No matching event was seen within 60 seconds.".into());
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

#[tauri::command]
pub async fn fileflow_preview(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    id: u64,
    document: String,
    source: String,
    wait_for_trigger: Option<bool>,
) -> Result<Response, String> {
    authorize(&window)?;
    let workflow = Workflow::from_json(document.as_bytes()).map_err(|error| error.to_string())?;
    if source.len() > 1024 {
        return Err("FileFlow source is too long".into());
    }
    let job = Job::begin(id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let source_root = pick_root(&app, "Select FileFlow source folder", &job)?;
        let destination_root = pick_root(&app, "Select FileFlow destination folder", &job)?;
        let source = if wait_for_trigger.unwrap_or(false) {
            wait_for_source(&workflow, &source_root, source, &job.0)?
        } else {
            source
        };
        let preview = preview_workflow(
            &workflow,
            &source_root,
            &source,
            &destination_root,
            job.0.clone(),
        )
        .map_err(|error| error.to_string())?;
        let steps = preview
            .steps
            .iter()
            .map(|step| {
                let (review, replacements, conflicts) = match step.review() {
                    Review::ReadOnly => ("read_only", 0, 0),
                    Review::NewOutput => ("new_output", 0, 0),
                    Review::SourceChange => ("source_change", 0, 0),
                    Review::SyncReview {
                        replacements,
                        conflicts,
                    } => ("sync_review", replacements, conflicts),
                };
                Step {
                    review,
                    destination_payload_bytes: step.destination_payload_bytes(),
                    replacements,
                    conflicts,
                    detail: match step {
                        StepPreview::Hash { blake3 } => Some(format!("BLAKE3 {blake3}")),
                        StepPreview::Compare { outcome } => Some(match outcome {
                            fileworks::core::compare_merge::CompareOutcome::IdenticalContent => "Identical content",
                            fileworks::core::compare_merge::CompareOutcome::Different => "Different content",
                            fileworks::core::compare_merge::CompareOutcome::MetadataMatchUnverified => "Content unverified",
                        }.into()),
                        _ => None,
                    },
                }
            })
            .collect();
        let copy_review = !wait_for_trigger.unwrap_or(false)
            && matches!(preview.steps.as_slice(),
                [StepPreview::File(FileActionPlan::Copy(plan))]
                    if plan.bytes <= MAX_APPROVED_COPY_BYTES);
        if copy_review {
            let mut inbox = ApprovalInbox::default();
            let copy_id = inbox.submit_copy(&preview, MAX_APPROVED_COPY_BYTES)
                .map_err(|error| error.to_string())?;
            let mut state = REGISTRY.lock().map_err(|_| "FileFlow session unavailable")?;
            if job.0.is_cancelled() {
                return Err("FileFlow preview cancelled".into());
            }
            state.review = Some((inbox, copy_id));
        }
        Ok(Response {
            skipped: preview.state == RunState::Skipped,
            steps,
            copy_review,
        })
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn fileflow_confirm_copy(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    id: u64,
) -> Result<String, String> {
    authorize(&window)?;
    let (job, mut inbox, copy_id) = Job::take_review(id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (plan, hash) = inbox.review(copy_id).map_err(|error| error.to_string())?;
        let app_root = data_root(&app)?;
        let confirm = app.dialog().message(format!(
            "Create one new copy?\n\nSource: {:?}\nDestination: {:?}\nSize: {} bytes\nBLAKE3: {hash}",
            plan.source, plan.destination, plan.bytes,
        )).title("Confirm FileFlow copy").buttons(MessageDialogButtons::OkCancel).blocking_show();
        if !confirm || job.0.is_cancelled() {
            return Ok("Copy cancelled. No files changed.".into());
        }
        let _operation = crate::file_ops::OPERATION_LOCK.lock().map_err(|_| "Operation lock unavailable")?;
        for path in [&plan.source, &plan.destination] {
            crate::protected_data::protect(&app_root, path).map_err(|error| error.to_string())?;
        }
        if job.0.is_cancelled() {
            return Ok("Copy cancelled. No files changed.".into());
        }
        let journal_path = app_root.join("journal");
        let _process_guard = crate::process_lock::acquire(&journal_path)?;
        let journal = Journal::open(journal_path).map_err(|error| error.to_string())?;
        let result = inbox.approve(copy_id).map_err(|error| error.to_string())?
            .execute_with_cancellation(&journal, &job.0).map_err(|error| error.to_string())?;
        match (result.result, result.journal_error) {
            (Ok(_), None) => Ok(format!("Copy completed. Operation ID: {}", result.operation_id)),
            (Ok(_), Some(error)) => Ok(format!("Copy published. Journal finish failed for {}: {error}", result.operation_id)),
            (Err(error), None) => Err(format!("Copy failed: {error} (operation {})", result.operation_id)),
            (Err(error), Some(journal_error)) => Err(format!("Copy failed: {error}. Journal finish failed for {}: {journal_error}", result.operation_id)),
        }
    }).await.map_err(|error| error.to_string())?
}

#[derive(Serialize)]
pub struct MonitorEntry {
    source: String,
    outcome: String,
}

#[tauri::command]
pub async fn fileflow_monitor(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    id: u64,
    document: String,
    source: String,
) -> Result<Vec<MonitorEntry>, String> {
    authorize(&window)?;
    let workflow = Workflow::from_json(document.as_bytes()).map_err(|error| error.to_string())?;
    if source.len() > 1024 {
        return Err("FileFlow source is too long".into());
    }
    let job = Job::begin(id)?;
    tauri::async_runtime::spawn_blocking(move || {
        const LIMIT: Duration = Duration::from_secs(300);
        const MAX_EVENTS: usize = 8;
        let source_root = pick_root(&app, "Select FileFlow monitor source folder", &job)?;
        let destination_root = pick_root(&app, "Select FileFlow monitor destination folder", &job)?;
        let source_id = directory_identity(&source_root).map_err(|error| error.to_string())?;
        let destination_id =
            directory_identity(&destination_root).map_err(|error| error.to_string())?;
        let start = Instant::now();
        let mut watcher = Observer::new(&workflow.trigger, &source_root, start, LIMIT)?;
        let mut entries = Vec::new();
        while !job.0.is_cancelled() && start.elapsed() < LIMIT && entries.len() < MAX_EVENTS {
            for event in watcher.poll()? {
                if job.0.is_cancelled() || start.elapsed() >= LIMIT || entries.len() == MAX_EVENTS {
                    break;
                }
                let Some(input) = event_source(&workflow, event, &source)? else {
                    continue;
                };
                if directory_identity(&source_root).map_err(|error| error.to_string())? != source_id
                    || directory_identity(&destination_root).map_err(|error| error.to_string())?
                        != destination_id
                {
                    return Err("FileFlow monitor folder changed. Select the folders again.".into());
                }
                let result = preview_workflow(
                    &workflow,
                    &source_root,
                    &input,
                    &destination_root,
                    job.0.clone(),
                );
                if job.0.is_cancelled() {
                    break;
                }
                let outcome = match result {
                    Ok(preview) if preview.state == RunState::Skipped => {
                        "Conditions did not match.".into()
                    }
                    Ok(preview) => format!(
                        "{} steps previewed. {} destination payload bytes.",
                        preview.steps.len(),
                        preview.destination_payload_bytes()
                    ),
                    Err(error) => format!("Preview failed: {error}"),
                };
                entries.push(MonitorEntry {
                    source: input,
                    outcome,
                });
            }
            if !job.0.is_cancelled() && entries.len() < MAX_EVENTS && start.elapsed() < LIMIT {
                std::thread::sleep(Duration::from_secs(1));
            }
        }
        Ok(entries)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn fileflow_cancel_preview(window: tauri::WebviewWindow, id: u64) -> Result<bool, String> {
    authorize(&window)?;
    let state = REGISTRY
        .lock()
        .map_err(|_| "FileFlow session unavailable")?;
    if id == state.last_id
        && let Some(active) = &state.active
    {
        active.cancel();
        return Ok(true);
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workflow(trigger: Trigger) -> Workflow {
        Workflow {
            name: "Trigger preview".into(),
            trigger,
            conditions: Vec::new(),
            actions: vec![fileworks::modules::fileflow::Action::Hash {}],
        }
    }

    #[test]
    fn trigger_preview_can_cancel_before_accessing_a_folder() {
        let cancellation = ScanCancellation::new();
        cancellation.cancel();
        let workflow = workflow(Trigger::FileCreated {
            folder: "missing".into(),
        });
        let result = wait_for_source(&workflow, Path::new(""), String::new(), &cancellation);
        assert_eq!(result.unwrap_err(), "FileFlow preview cancelled");
    }

    #[test]
    fn trigger_preview_rejects_unsupported_or_out_of_window_triggers() {
        for trigger in [Trigger::Manual {}, Trigger::Interval { seconds: 60 }] {
            let result = wait_for_source(
                &workflow(trigger),
                Path::new(""),
                String::new(),
                &ScanCancellation::new(),
            );
            assert!(result.is_err());
        }
    }
}
