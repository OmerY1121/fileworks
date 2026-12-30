//! Main-window FileFlow preview and native approval for a single no-clobber copy.
use fileworks::core::compare_merge::{CompareContext, CompareLimits, CompareOptions};
use fileworks::modules::fileflow::reviewed_action::ReviewedAction;
use fileworks::{
    core::{directory_move::directory_identity, journal::Journal, storage::ScanCancellation},
    modules::fileflow::{
        Action, FileActionPlan, Trigger, Workflow,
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
    active_id: u64,
    action: Option<Vec<ReviewedAction>>,
    queued: std::collections::BTreeMap<u64, (ApprovalInbox, u64)>,
    queued_actions: std::collections::BTreeMap<u64, Vec<ReviewedAction>>,
    active: Option<ScanCancellation>,
    review: Option<(ApprovalInbox, u64)>,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
    last_id: 0,
    active_id: 0,
    action: None,
    queued: std::collections::BTreeMap::new(),
    queued_actions: std::collections::BTreeMap::new(),
    active: None,
    review: None,
});

struct Job(ScanCancellation);

impl Job {
    fn begin(id: u64) -> Result<Self, String> {
        let mut state = REGISTRY
            .lock()
            .map_err(|_| "Workflow session unavailable")?;
        if state.active.is_some() || id <= state.last_id {
            return Err("Workflow preview already active or request ID is stale".into());
        }
        let cancellation = ScanCancellation::new();
        state.last_id = id;
        state.active_id = id;
        state.active = Some(cancellation.clone());
        state.review = None;
        state.action = None;
        Ok(Self(cancellation))
    }

    fn take_review(id: u64) -> Result<(Self, ApprovalInbox, u64), String> {
        let mut state = REGISTRY
            .lock()
            .map_err(|_| "Workflow session unavailable")?;
        if state.active.is_some() {
            return Err("Workflow copy review is busy or stale".into());
        }
        let (inbox, copy_id) = if id == state.last_id && state.review.is_some() {
            state.review.take()
        } else {
            state.queued.remove(&id)
        }
        .ok_or("Workflow copy review is unavailable")?;
        let cancellation = ScanCancellation::new();
        state.active_id = id;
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
        Err("Automation requires the main window".into())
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
    fileworks::license::Feature::FileFlow.require()?;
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
    fileworks::license::Feature::FileFlow.require()?;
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
    fileworks::license::Feature::FileFlow.require()?;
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
    source: String,
    skipped: bool,
    steps: Vec<Step>,
    copy_review: bool,
    validation_required: bool,
    action_review: Option<String>,
}

#[derive(Serialize)]
struct Step {
    review: &'static str,
    destination_payload_bytes: u64,
    replacements: usize,
    conflicts: usize,
    detail: Option<String>,
}

struct Selection {
    id: u64,
    root: PathBuf,
    identity: fileworks::core::identity::FileIdentity,
    file: Option<String>,
}

#[derive(Default)]
struct Selections {
    last: u64,
    source: Option<Selection>,
    destination: Option<Selection>,
}

static SELECTIONS: Mutex<Selections> = Mutex::new(Selections {
    last: 0,
    source: None,
    destination: None,
});

#[derive(Serialize)]
pub struct Picked {
    id: u64,
    path: String,
    file: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Folders {
    source: u64,
    destination: Option<u64>,
}

impl Selections {
    fn remember(&mut self, path: &Path, role: &str, app_root: &Path) -> Result<Picked, String> {
        let display = path.to_str().ok_or("Invalid workflow path")?.to_owned();
        let (root, file) = if role == "file" {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or("Invalid workflow path")?;
            (
                path.parent().ok_or("Missing workflow source root")?,
                Some(name.to_owned()),
            )
        } else {
            (path, None)
        };
        crate::protected_data::protect(app_root, root).map_err(|e| e.to_string())?;
        let identity = directory_identity(root).map_err(|e| e.to_string())?;
        self.last = self
            .last
            .checked_add(1)
            .ok_or("Workflow session unavailable")?;
        let selection = Selection {
            id: self.last,
            root: root.to_owned(),
            identity,
            file: file.clone(),
        };
        if role == "destination" {
            self.destination = Some(selection);
        } else {
            self.source = Some(selection);
        }
        Ok(Picked {
            id: self.last,
            path: display,
            file,
        })
    }

    fn resolve(
        &self,
        ids: &Folders,
        workflow: &Workflow,
        input: &str,
        app_root: &Path,
    ) -> Result<(PathBuf, PathBuf), String> {
        let changed = "Workflow monitor folder changed. Select the folders again.";
        let check = |slot: &Option<Selection>, id| -> Result<PathBuf, String> {
            let picked = slot.as_ref().filter(|s| s.id == id).ok_or(changed)?;
            crate::protected_data::protect(app_root, &picked.root).map_err(|e| e.to_string())?;
            if directory_identity(&picked.root).map_err(|e| e.to_string())? != picked.identity {
                return Err(changed.into());
            }
            Ok(picked.root.clone())
        };
        let source = check(&self.source, ids.source)?;
        if let Some(file) = self.source.as_ref().and_then(|s| s.file.as_deref())
            && (file != input || !matches!(workflow.trigger, Trigger::Manual {}))
        {
            return Err("Choose the source file again.".into());
        }
        let destination = if workflow
            .actions
            .iter()
            .all(|a| matches!(a, Action::Hash {}))
        {
            source.clone()
        } else {
            check(
                &self.destination,
                ids.destination.ok_or("Choose a destination folder.")?,
            )?
        };
        Ok((source, destination))
    }
}

#[tauri::command]
pub async fn fileflow_pick(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    role: String,
) -> Result<Option<Picked>, String> {
    authorize(&window)?;
    fileworks::license::Feature::FileFlow.require()?;
    tauri::async_runtime::spawn_blocking(move || {
        let dialog = app.dialog().file();
        let path = match role.as_str() {
            "file" => dialog
                .set_title(crate::localize(
                    "Choose source file",
                    "Kaynak dosyayı seçin",
                ))
                .blocking_pick_file(),
            "source" => dialog
                .set_title(crate::localize(
                    "Choose source folder",
                    "Kaynak klasörü seçin",
                ))
                .blocking_pick_folder(),
            "destination" => dialog
                .set_title(crate::localize(
                    "Choose destination folder",
                    "Hedef klasörü seçin",
                ))
                .blocking_pick_folder(),
            _ => return Err("Unknown workflow selection".to_owned()),
        };
        let Some(path) = path else { return Ok(None) };
        let path = path.into_path().map_err(|e| e.to_string())?;
        let selected = SELECTIONS
            .lock()
            .map_err(|_| "Workflow session unavailable")?
            .remember(&path, &role, &data_root(&app)?)?;
        Ok(Some(selected))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn selected_roots(
    app: &tauri::AppHandle,
    ids: &Folders,
    workflow: &Workflow,
    input: &str,
    job: &Job,
) -> Result<(PathBuf, PathBuf), String> {
    if job.0.is_cancelled() {
        return Err("Workflow preview cancelled".into());
    }
    SELECTIONS
        .lock()
        .map_err(|_| "Workflow session unavailable")?
        .resolve(ids, workflow, input, &data_root(app)?)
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
            let path = path.to_str().ok_or("Invalid workflow event path")?;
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
        return Err("Workflow preview cancelled".into());
    }
    let now = Instant::now();
    let limit = Duration::from_secs(60);
    let mut observer = Observer::new(&workflow.trigger, root, now, limit)?;
    loop {
        if cancellation.is_cancelled() {
            return Err("Workflow preview cancelled".into());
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
    folders: Folders,
    id: u64,
    document: String,
    source: String,
    wait_for_trigger: Option<bool>,
) -> Result<Response, String> {
    authorize(&window)?;
    let app = window.app_handle().clone();
    fileworks::license::Feature::FileFlow.require()?;
    let workflow = Workflow::from_json(document.as_bytes()).map_err(|error| error.to_string())?;
    if source.len() > 1024 {
        return Err("Workflow source is too long".into());
    }
    let job = Job::begin(id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (source_root, destination_root) = selected_roots(&app, &folders, &workflow, &source, &job)?;
        let source = if wait_for_trigger.unwrap_or(false) {
            let detected = wait_for_source(&workflow, &source_root, source, &job.0)?;
            selected_roots(&app, &folders, &workflow, &detected, &job)?;
            detected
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
        let copy_review = (!wait_for_trigger.unwrap_or(false) || single_new_file_copy(&workflow))
            && matches!(preview.steps.as_slice(),
                [StepPreview::File(FileActionPlan::Copy(plan))]
                    if plan.bytes <= MAX_APPROVED_COPY_BYTES);
        if copy_review {
            let mut inbox = ApprovalInbox::default();
            let copy_id = inbox.submit_copy(&preview, MAX_APPROVED_COPY_BYTES)
                .map_err(|error| error.to_string())?;
            let mut state = REGISTRY.lock().map_err(|_| "Workflow session unavailable")?;
            if job.0.is_cancelled() {
                return Err("Workflow preview cancelled".into());
            }
            state.review = Some((inbox, copy_id));
        }
        let skipped=preview.state==RunState::Skipped;
        let mut action_review=None;
        let mut validation_required=false;
        if !copy_review && !wait_for_trigger.unwrap_or(false) {
            let actions=ReviewedAction::sequence(preview,&mut action_context(&job.0)?).map_err(|e|e.to_string())?;
            validation_required = cfg!(windows) && !cfg!(feature="beta-native-validation")
                && actions.iter().any(ReviewedAction::changes_existing_files);
            if !actions.is_empty() && !validation_required {
                action_review=Some(actions.iter().map(|action| action.localized_description(crate::turkish())).collect::<Vec<_>>().join("\n"));
                REGISTRY.lock().map_err(|_|"Workflow session unavailable")?.action=Some(actions);
            }
        }
        Ok(Response {
            source,
            action_review,
            validation_required,
            skipped,
            steps,
            copy_review,
        })
    })
    .await
    .map_err(|error| error.to_string())?
}

fn single_new_file_copy(rule: &Workflow) -> bool {
    matches!(&rule.trigger, Trigger::FileCreated { folder } if folder == ".")
        && rule.conditions.is_empty()
        && matches!(rule.actions.as_slice(), [Action::CopyOriginal {}])
}

fn action_context(cancel: &ScanCancellation) -> Result<CompareContext, String> {
    let limits =
        CompareLimits::new(4096, 4096, MAX_APPROVED_COPY_BYTES).map_err(|e| e.to_string())?;
    Ok(CompareContext::new(
        CompareOptions {
            limits,
            ..CompareOptions::default()
        },
        cancel.clone(),
    ))
}

#[tauri::command]
pub async fn fileflow_confirm_action(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    id: u64,
) -> Result<String, String> {
    authorize(&window)?;
    fileworks::license::Feature::FileFlow.require()?;
    let (job, action) = {
        let mut state = REGISTRY
            .lock()
            .map_err(|_| "Workflow session unavailable")?;
        if state.active.is_some() {
            return Err("Stale or busy workflow action".into());
        }
        let action = if id == state.last_id && state.action.is_some() {
            state.action.take()
        } else {
            state.queued_actions.remove(&id)
        }
        .ok_or("Review the action first")?;
        let cancel = ScanCancellation::new();
        state.active_id = id;
        state.active = Some(cancel.clone());
        (Job(cancel), action)
    };
    tauri::async_runtime::spawn_blocking(move || {
        let root = data_root(&app)?;
        let mut completed = Vec::new();
        let mut ctx = action_context(&job.0)?;
        for (index, step) in action.into_iter().enumerate() {
            if job.0.is_cancelled()
                || !app
                    .dialog()
                    .message(step.localized_description(crate::turkish()))
                    .title(crate::localize(
                        "Confirm workflow action",
                        "İş akışı adımını onaylayın",
                    ))
                    .buttons(MessageDialogButtons::OkCancel)
                    .blocking_show()
            {
                completed.push("Stopped before the next action.".into());
                break;
            }
            if job.0.is_cancelled() {
                completed.push(
                    crate::localize(
                        "Stopped before the next action.",
                        "Sonraki işlemden önce durduruldu.",
                    )
                    .to_string(),
                );
                break;
            }
            let result = execute_step(step, &root, &mut ctx);
            match result {
                Ok(message) => completed.push(message),
                Err(error) => {
                    completed.push(format!("Action {} stopped: {error}", index + 1));
                    return Err(completed.join("\n"));
                }
            }
        }
        Ok(completed.join("\n"))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn execute_step(
    action: ReviewedAction,
    root: &Path,
    ctx: &mut CompareContext,
) -> Result<String, String> {
    let journal_path = root.join("journal");
    let _operation = crate::file_ops::OPERATION_LOCK
        .lock()
        .map_err(|_| "Operation lock unavailable")?;
    let (source, destination) = action.paths();
    for path in [source, destination] {
        crate::protected_data::protect(root, path).map_err(|e| e.to_string())?;
    }
    let _process = crate::process_lock::acquire(&journal_path)?;
    fileworks::license::Feature::FileFlow.require()?;
    let journal = Journal::open(&journal_path).map_err(|e| e.to_string())?;
    action.execute(&journal, root, ctx)
}

#[tauri::command]
pub fn fileflow_queue_copy(window: tauri::WebviewWindow, id: u64) -> Result<(), String> {
    authorize(&window)?;
    fileworks::license::Feature::FileFlow.require()?;
    let mut state = REGISTRY
        .lock()
        .map_err(|_| "Workflow session unavailable")?;
    if state.last_id != id
        || state.active.is_some()
        || state.queued.len() + state.queued_actions.len() >= 16
    {
        return Err("Cannot queue this review: stale, busy or queue full".into());
    }
    if let Some(review) = state.review.take() {
        state.queued.insert(id, review);
    } else if let Some(actions) = state.action.take() {
        state.queued_actions.insert(id, actions);
    } else {
        return Err("Review unavailable".into());
    }
    Ok(())
}

#[tauri::command]
pub fn fileflow_discard_queued(window: tauri::WebviewWindow, id: u64) -> Result<(), String> {
    authorize(&window)?;
    let mut state = REGISTRY
        .lock()
        .map_err(|_| "Workflow session unavailable")?;
    if state.queued.remove(&id).is_none() && state.queued_actions.remove(&id).is_none() {
        return Err("Queued review unavailable".into());
    }
    Ok(())
}

#[tauri::command]
pub async fn fileflow_confirm_copy(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    id: u64,
) -> Result<String, String> {
    authorize(&window)?;
    fileworks::license::Feature::FileFlow.require()?;
    let (job, mut inbox, copy_id) = Job::take_review(id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (plan, hash) = inbox.review(copy_id).map_err(|error| error.to_string())?;
        let app_root = data_root(&app)?;
        let prompt = if crate::turkish() {
            format!("Yeni bir kopya oluşturulsun mu?\n\nKaynak: {:?}\nHedef: {:?}\nBoyut: {} bayt\nBLAKE3: {hash}", plan.source, plan.destination, plan.bytes)
        } else { format!(
            "Create one new copy?\n\nSource: {:?}\nDestination: {:?}\nSize: {} bytes\nBLAKE3: {hash}",
            plan.source, plan.destination, plan.bytes,
        ) };
        let confirm = app.dialog().message(prompt).title(crate::localize("Confirm workflow copy", "İş akışındaki kopyalamayı onaylayın")).buttons(MessageDialogButtons::OkCancel).blocking_show();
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
        fileworks::license::Feature::FileFlow.require()?;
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

fn take_triggered_actions<T>(
    armed: &mut Option<T>,
    input: &str,
    approved_input: &str,
) -> Option<T> {
    if input == approved_input {
        armed.take()
    } else {
        None
    }
}

#[tauri::command]
pub async fn fileflow_monitor(
    window: tauri::WebviewWindow,
    folders: Folders,
    id: u64,
    document: String,
    source: String,
    continuous: Option<bool>,
    run_reviewed: Option<bool>,
) -> Result<Vec<MonitorEntry>, String> {
    authorize(&window)?;
    let app = window.app_handle().clone();
    fileworks::license::Feature::FileFlow.require()?;
    let workflow = Workflow::from_json(document.as_bytes()).map_err(|error| error.to_string())?;
    if source.len() > 1024 {
        return Err("Workflow source is too long".into());
    }
    let job = Job::begin(id)?;
    tauri::async_runtime::spawn_blocking(move || {
        const LIMIT: Duration = Duration::from_secs(300);
        const MAX_EVENTS: usize = 8;
        let (source_root, destination_root) = selected_roots(&app, &folders, &workflow, &source, &job)?;
        let source_id = directory_identity(&source_root).map_err(|error| error.to_string())?;
        let destination_id =
            directory_identity(&destination_root).map_err(|error| error.to_string())?;
        let app_root = data_root(&app)?;
        let mut armed = None;
        if run_reviewed.unwrap_or(false) {
            let preview = preview_workflow(
                &workflow,
                &source_root,
                &source,
                &destination_root,
                job.0.clone(),
            )
            .map_err(|e| e.to_string())?;
            let actions = ReviewedAction::sequence(preview, &mut action_context(&job.0)?)
                .map_err(|e| e.to_string())?;
            if actions.is_empty() {
                return Err("No executable actions for this source.".into());
            }
            if cfg!(windows)
                && !cfg!(feature = "beta-native-validation")
                && actions.iter().any(ReviewedAction::changes_existing_files)
            {
                return Err("This action requires the Windows validation build.".into());
            }
            for action in &actions {
                if job.0.is_cancelled()
                    || !app
                        .dialog()
                        .message(if crate::turkish() {
                            format!("Sonraki eşleşen {:?} tetiklemesinde {:?} için bir kez çalıştırılsın mı?\n{}",workflow.trigger,source,action.localized_description(true))
                        } else { format!(
                            "Run once on the next matching {:?} trigger for {:?}?\n{}",
                            workflow.trigger,
                            source,
                            action.localized_description(false)
                        ) })
                        .title(crate::localize("Authorize triggered workflow action", "Tetiklenen iş akışı adımına izin verin"))
                        .buttons(MessageDialogButtons::OkCancel)
                        .blocking_show()
                {
                    return Ok(Vec::new());
                }
            }
            armed = Some(actions);
        }
        let start = Instant::now();
        let continuous = continuous.unwrap_or(false);
        let limit = if continuous { Duration::MAX } else { LIMIT };
        let mut watcher = Observer::new(&workflow.trigger, &source_root, start, limit)?;
        let mut entries = std::collections::VecDeque::with_capacity(MAX_EVENTS);
        let running = |count| {
            !job.0.is_cancelled() && start.elapsed() < limit && (continuous || count < MAX_EVENTS)
        };
        'monitor: while running(entries.len()) {
            for event in watcher.poll()? {
                if !running(entries.len()) {
                    break;
                }
                let Some(input) = event_source(&workflow, event, &source)? else {
                    continue;
                };
                if directory_identity(&source_root).map_err(|error| error.to_string())? != source_id
                    || directory_identity(&destination_root).map_err(|error| error.to_string())?
                        != destination_id
                {
                    return Err("Workflow monitor folder changed. Select the folders again.".into());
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
                let mut dispatched = false;
                let outcome = match result {
                    Ok(preview) if preview.state == RunState::Skipped => {
                        "Conditions did not match.".into()
                    }
                    Ok(_)
                        if let Some(actions) =
                            take_triggered_actions(&mut armed, &input, &source) =>
                    {
                        dispatched = true;
                        let mut messages = Vec::new();
                        let mut ctx = action_context(&job.0)?;
                        for action in actions {
                            if job.0.is_cancelled() {
                                messages.push(crate::localize("Stopped before the next action.", "Sonraki işlemden önce durduruldu.").to_string());
                                break;
                            }
                            match execute_step(action, &app_root, &mut ctx) {
                                Ok(summary) => messages.push(summary),
                                Err(error) => {
                                    messages.push(format!("Workflow stopped: {error}"));
                                    break;
                                }
                            }
                        }
                        messages.join("\n")
                    }
                    Ok(preview) => format!(
                        "{} steps previewed. {} destination payload bytes.",
                        preview.steps.len(),
                        preview.destination_payload_bytes()
                    ),
                    Err(error) => format!("Preview failed: {error}"),
                };
                if entries.len() == MAX_EVENTS {
                    entries.pop_front();
                }
                entries.push_back(MonitorEntry {
                    source: input,
                    outcome,
                });
                if dispatched && !continuous {
                    break 'monitor;
                }
            }
            if running(entries.len()) {
                std::thread::sleep(Duration::from_secs(1));
            }
        }
        Ok(entries.into())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn fileflow_cancel_preview(window: tauri::WebviewWindow, id: u64) -> Result<bool, String> {
    authorize(&window)?;
    let state = REGISTRY
        .lock()
        .map_err(|_| "Workflow session unavailable")?;
    if id == state.active_id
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

    #[test]
    fn selections_are_scoped_to_the_picked_file_and_current_folders() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("protected");
        let root = temp.path().join("source");
        let dest = temp.path().join("dest");
        for dir in [&data, &root, &dest] {
            std::fs::create_dir(dir).unwrap();
        }
        let file = root.join("test.txt");
        std::fs::write(&file, "input").unwrap();
        let mut picks = Selections::default();
        assert!(picks.remember(&data, "source", &data).is_err());
        let src = picks.remember(&file, "file", &data).unwrap();
        let mut ids = Folders {
            source: src.id,
            destination: None,
        };
        let mut rule = workflow(Trigger::Manual {});
        assert!(picks.resolve(&ids, &rule, "other.txt", &data).is_err());
        assert_eq!(
            picks.resolve(&ids, &rule, "test.txt", &data).unwrap(),
            (root.clone(), root.clone())
        );
        rule.actions = vec![Action::CopyOriginal {}];
        assert!(picks.resolve(&ids, &rule, "test.txt", &data).is_err());
        ids.destination = Some(picks.remember(&dest, "destination", &data).unwrap().id);
        assert_eq!(
            picks.resolve(&ids, &rule, "test.txt", &data).unwrap().1,
            dest
        );
        rule.trigger = Trigger::FileCreated { folder: ".".into() };
        assert!(picks.resolve(&ids, &rule, "test.txt", &data).is_err());
        let new = picks.remember(&root, "source", &data).unwrap();
        assert!(picks.resolve(&ids, &rule, "", &data).is_err());
        ids.source = new.id;
        assert!(picks.resolve(&ids, &rule, "", &data).is_ok());
        std::fs::rename(&dest, temp.path().join("previous")).unwrap();
        std::fs::create_dir(&dest).unwrap();
        assert!(picks.resolve(&ids, &rule, "", &data).is_err());
    }

    #[test]
    fn only_the_new_file_preset_offers_copy_review_after_waiting() {
        let mut rule = workflow(Trigger::FileCreated { folder: ".".into() });
        assert!(!single_new_file_copy(&rule));
        rule.actions = vec![Action::CopyOriginal {}];
        assert!(single_new_file_copy(&rule));
        rule.trigger = Trigger::FileModified { folder: ".".into() };
        assert!(!single_new_file_copy(&rule));
        rule.trigger = Trigger::FileCreated { folder: ".".into() };
        rule.actions.push(Action::Hash {});
        assert!(!single_new_file_copy(&rule));
    }

    fn workflow(trigger: Trigger) -> Workflow {
        Workflow {
            name: "Trigger preview".into(),
            trigger,
            conditions: Vec::new(),
            actions: vec![fileworks::modules::fileflow::Action::Hash {}],
        }
    }

    #[test]
    fn trigger_authorization_is_bound_to_one_input_and_consumed_once() {
        let mut approval = Some(17);
        assert_eq!(
            take_triggered_actions(&mut approval, "other", "input"),
            None
        );
        assert_eq!(
            take_triggered_actions(&mut approval, "input", "input"),
            Some(17)
        );
        assert_eq!(
            take_triggered_actions(&mut approval, "input", "input"),
            None
        );
    }

    #[test]
    fn trigger_preview_can_cancel_before_accessing_a_folder() {
        let cancellation = ScanCancellation::new();
        cancellation.cancel();
        let workflow = workflow(Trigger::FileCreated {
            folder: "missing".into(),
        });
        let result = wait_for_source(&workflow, Path::new(""), String::new(), &cancellation);
        assert_eq!(result.unwrap_err(), "Workflow preview cancelled");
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
