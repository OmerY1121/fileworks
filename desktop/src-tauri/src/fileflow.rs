//! Main-window FileFlow definitions and preview. File mutation has no IPC route.
use fileworks::{
    core::storage::ScanCancellation,
    modules::fileflow::{
        Trigger, Workflow,
        engine::RunState,
        inputs::{Event, FolderWatcher, IntervalTimer},
        preview::{Review, StepPreview, preview_workflow},
        records::{DefinitionKind, LocalStore},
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
use tauri_plugin_dialog::DialogExt;

#[derive(Default)]
struct Registry {
    last_id: u64,
    active: Option<ScanCancellation>,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
    last_id: 0,
    active: None,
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
        Ok(Self(cancellation))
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
    let mut observer = match &workflow.trigger {
        Trigger::FileCreated { folder } | Trigger::FileModified { folder } => Observer::Folder(
            FolderWatcher::new(root, folder, NonZeroUsize::new(4096).unwrap())
                .map_err(|error| error.to_string())?,
        ),
        Trigger::Interval { seconds } if u64::from(*seconds) < limit.as_secs() => {
            Observer::Timer(IntervalTimer::new(*seconds, now).map_err(|error| error.to_string())?)
        }
        Trigger::Interval { .. } => {
            return Err("Choose an interval shorter than 60 seconds for a trigger preview.".into());
        }
        Trigger::Manual {} | Trigger::UsbConnected { .. } => {
            return Err("Choose a folder or interval trigger for a trigger preview.".into());
        }
    };
    loop {
        if cancellation.is_cancelled() {
            return Err("FileFlow preview cancelled".into());
        }
        let events = match &mut observer {
            Observer::Folder(watcher) => watcher.poll().map_err(|error| error.to_string())?,
            Observer::Timer(timer) => timer.poll(Instant::now()).into_iter().collect(),
        };
        for event in events {
            if workflow
                .graph_for_event(&event)
                .map_err(|error| error.to_string())?
                .is_some()
            {
                return match event {
                    Event::Created(path) | Event::Modified(path) => {
                        let path = path.to_str().ok_or("Invalid FileFlow event path")?;
                        Ok(if cfg!(windows) {
                            path.replace('\\', "/")
                        } else {
                            path.to_owned()
                        })
                    }
                    _ => Ok(input),
                };
            }
        }
        if now.elapsed() >= limit {
            return Err("No matching event was seen within 60 seconds.".into());
        }
        std::thread::sleep(Duration::from_millis(400));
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
        Ok(Response {
            skipped: preview.state == RunState::Skipped,
            steps,
        })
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
