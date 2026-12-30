use fileworks::core::{journal::Journal, tracked::TrackedOperation};
use fileworks::modules::delivery_guard::{
    DeliveryContract, DeliveryExport, DeliveryMapping, DeliveryReview, DeltaApplication,
    DeltaReview, FindingPolicy, PublishedDelivery, ReviewAcknowledgement, review_delivery,
    verify_delivery,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use tauri::Manager;
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder};

enum Plan {
    Full(DeliveryExport),
    Delta(DeltaReview),
    Apply(DeltaApplication),
}

#[derive(Default)]
struct Session {
    last_id: u32,
    active: Option<Arc<AtomicBool>>,
    pending: Option<(u32, Plan)>,
}

static SESSION: Mutex<Session> = Mutex::new(Session {
    last_id: 0,
    active: None,
    pending: None,
});

fn lock() -> Result<std::sync::MutexGuard<'static, Session>, String> {
    SESSION.lock().map_err(message)
}

struct Job(Arc<AtomicBool>);

impl Job {
    fn start(session: &mut Session) -> Result<Self, String> {
        if session.active.is_some() {
            return Err("A package operation is already running".into());
        }
        let token = Arc::new(AtomicBool::new(false));
        session.active = Some(token.clone());
        Ok(Self(token))
    }

    fn publish_review(&self, plan: Plan) -> Result<u32, String> {
        let mut state = lock()?;
        if self.0.load(Ordering::Relaxed) {
            return Err("Delivery review cancelled".into());
        }
        state.last_id = state
            .last_id
            .checked_add(1)
            .ok_or("Restart FileWorks to open another review")?;
        let id = state.last_id;
        state.pending = Some((id, plan));
        Ok(id)
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if let Ok(mut session) = lock() {
            session.active = None;
        }
    }
}

fn message(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn authorize(window: &tauri::WebviewWindow) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Delivery packages require the main window".into());
    }
    Ok(())
}

fn private_root(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path().app_local_data_dir().map_err(message)
}

fn protected(app: &tauri::AppHandle, path: &Path) -> Result<(), String> {
    crate::protected_data::protect(&private_root(app)?, path).map_err(message)
}

fn pick(app: &tauri::AppHandle, title: &str) -> FileDialogBuilder<tauri::Wry> {
    app.dialog().file().set_title(title).add_filter(
        crate::localize("Delivery ZIP", "Teslim ZIP dosyası"),
        &["zip"],
    )
}

fn package(app: &tauri::AppHandle, title: &str) -> Result<PathBuf, String> {
    let path = pick(app, title)
        .blocking_pick_file()
        .ok_or("File selection cancelled")?
        .into_path()
        .map_err(message)?;
    protected(app, &path)?;
    Ok(path)
}

fn destination(app: &tauri::AppHandle, name: &str) -> Result<PathBuf, String> {
    let path = pick(
        app,
        crate::localize(
            "Choose a new ZIP file for the package",
            "Paket için yeni bir ZIP dosyası seçin",
        ),
    )
    .set_file_name(name)
    .blocking_save_file()
    .ok_or("Destination selection cancelled")?
    .into_path()
    .map_err(message)?;
    protected(app, &path)?;
    Ok(path)
}

fn choose_sources(app: &tauri::AppHandle, use_explorer: bool) -> Result<Vec<PathBuf>, String> {
    let mut dialog = app.dialog().file().set_title(crate::localize(
        "Select files to deliver",
        "Teslim edilecek dosyaları seçin",
    ));
    if use_explorer {
        let initial =
            crate::startup::delivery_startup()?.ok_or("No Explorer selection available")?;
        let dir = PathBuf::from(initial.directory);
        if let Some(name) = initial.selected_name {
            let path = dir.join(name);
            protected(app, &path)?;
            return Ok(vec![path]);
        }
        dialog = dialog.set_directory(dir);
    }
    let value = dialog
        .blocking_pick_files()
        .ok_or("Source selection cancelled")?;
    if value.is_empty() || value.len() > 4096 {
        return Err("Select between one and 4096 source files".into());
    }
    value
        .into_iter()
        .map(|file| {
            let path = file.into_path().map_err(message)?;
            protected(app, &path)?;
            Ok(path)
        })
        .collect()
}

fn source_mappings(paths: &[PathBuf]) -> Result<(PathBuf, Vec<DeliveryMapping>), String> {
    let first = paths.first().ok_or("No files selected")?;
    let root = first
        .ancestors()
        .skip(1)
        .find(|root| paths.iter().all(|path| path.starts_with(root)))
        .ok_or("Select files on the same drive")?;
    let mappings = paths
        .iter()
        .map(|path| {
            let relative = path.strip_prefix(root).map_err(message)?;
            let components = relative
                .components()
                .map(|part| {
                    part.as_os_str()
                        .to_str()
                        .ok_or("Unsupported source filename")
                })
                .collect::<Result<Vec<_>, _>>()?;
            let relative = components.join("/");
            Ok(DeliveryMapping {
                source: relative.clone(),
                output: relative,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok((root.to_path_buf(), mappings))
}

fn sender_preview(review: &DeliveryReview) -> Value {
    json!({
        "files": review.manifest(),
        "exclusions": review.contract().exclusions(),
        "findings": review.manifest().iter().any(|entry| !entry.findings.is_empty()),
        "unscanned": review.manifest().iter()
            .filter(|entry| entry.incomplete_scan()).map(|entry| &entry.output).collect::<Vec<_>>(),
    })
}

#[derive(Serialize)]
pub struct Preview {
    id: u32,
    output: PathBuf,
    sender: Option<Value>,
    changes: Value,
    receipt: Value,
}

#[tauri::command]
pub async fn delivery_prepare(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    mode: String,
    use_explorer: bool,
) -> Result<Preview, String> {
    authorize(&window)?;
    fileworks::license::Feature::DeliveryExport.require()?;
    let job = {
        let mut state = lock()?;
        let job = Job::start(&mut state)?;
        state.pending = None;
        job
    };
    tauri::async_runtime::spawn_blocking(move || {
        let (plan, output, sender, changes, receipt) = match mode.as_str() {
            "full" | "delta" => {
                let files = choose_sources(&app, use_explorer)?;
                let (source, mappings) = source_mappings(&files)?;
                let output = destination(
                    &app,
                    if mode == "full" {
                        "delivery.zip"
                    } else {
                        "delivery.delta.zip"
                    },
                )?;
                let contract = DeliveryContract::new(mappings, vec![], FindingPolicy::default())
                    .map_err(message)?;
                let root = output.parent().ok_or("Missing output folder")?;
                let name = output
                    .file_name()
                    .and_then(|name| name.to_str())
                    .ok_or("Unsupported ZIP filename")?;
                let review = review_delivery(&contract, &source, root, &job.0).map_err(message)?;
                let sender = Some(sender_preview(&review));
                let receipt = serde_json::to_value(review.recipient_preview().map_err(message)?)
                    .map_err(message)?;
                if mode == "full" {
                    let plan = DeliveryExport::prepare(review, name).map_err(message)?;
                    (Plan::Full(plan), output, sender, Value::Null, receipt)
                } else {
                    let baseline = package(
                        &app,
                        crate::localize(
                            "Choose the previous full delivery",
                            "Önceki tam teslimi seçin",
                        ),
                    )?;
                    let plan = DeltaReview::prepare(review, name, &baseline, None, &job.0)
                        .map_err(message)?;
                    let changes = serde_json::to_value(plan.changes()).map_err(message)?;
                    (Plan::Delta(plan), output, sender, changes, receipt)
                }
            }
            "apply" => {
                let base = package(
                    &app,
                    crate::localize(
                        "Choose the previous full delivery",
                        "Önceki tam teslimi seçin",
                    ),
                )?;
                let delta = package(
                    &app,
                    crate::localize("Choose the delta package", "Fark paketini seçin"),
                )?;
                let output = destination(&app, "updated-delivery.zip")?;
                let plan =
                    DeltaApplication::review(&base, &delta, &output, &job.0).map_err(message)?;
                let changes = serde_json::to_value(plan.changes()).map_err(message)?;
                let receipt = serde_json::to_value(plan.target()).map_err(message)?;
                (Plan::Apply(plan), output, None, changes, receipt)
            }
            _ => return Err("Unknown delivery package mode".into()),
        };
        let id = job.publish_review(plan)?;
        Ok(Preview {
            id,
            output,
            sender,
            changes,
            receipt,
        })
    })
    .await
    .map_err(message)?
}

#[tauri::command]
pub async fn delivery_publish(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    id: u32,
    acknowledgement: ReviewAcknowledgement,
) -> Result<Value, String> {
    authorize(&window)?;
    fileworks::license::Feature::DeliveryExport.require()?;
    let (job, plan) = {
        let mut state = lock()?;
        if state
            .pending
            .as_ref()
            .is_none_or(|(current, _)| *current != id)
        {
            return Err("Delivery review is missing or stale".into());
        }
        let job = Job::start(&mut state)?;
        let (_, plan) = state.pending.take().ok_or("Delivery review is missing")?;
        (job, plan)
    };
    tauri::async_runtime::spawn_blocking(move || {
        let root = private_root(&app)?.join("delivery-journal");
        let _guard = crate::process_lock::acquire(&root)?;
        let journal = Journal::open(root).map_err(message)?;
        let published: TrackedOperation<PublishedDelivery> = match plan {
            Plan::Full(plan) => plan.approve_and_export(acknowledgement, &journal, &job.0),
            Plan::Delta(plan) => plan.approve_and_export(acknowledgement, &journal, &job.0),
            Plan::Apply(plan) => plan.apply(&journal, &job.0),
        }
        .map_err(message)?;
        let output = published.result.map_err(message)?;
        Ok(json!({
            "path": output.path,
            "receipt_id": output.receipt_id,
            "operation_id": published.operation_id,
            "journal_error": published.journal_error.map(message),
        }))
    })
    .await
    .map_err(message)?
}

#[tauri::command]
pub async fn delivery_verify(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    expected: Option<String>,
    sender_key: Option<String>,
    signature: Option<String>,
) -> Result<Value, String> {
    authorize(&window)?;
    let job = {
        let mut state = lock()?;
        Job::start(&mut state)?
    };
    tauri::async_runtime::spawn_blocking(move || {
        let path = package(
            &app,
            crate::localize(
                "Choose a complete delivery ZIP",
                "Tam teslim ZIP dosyasını seçin",
            ),
        )?;
        let view = verify_delivery(&path, expected.as_deref(), &job.0).map_err(message)?;
        let signed = match (sender_key, signature) {
            (Some(key), Some(signature)) => {
                view.receipt
                    .verify_sender_signature(&key, &signature)
                    .map_err(message)?;
                true
            }
            (None, None) => false,
            _ => return Err("Enter both the trusted sender key and signature".into()),
        };
        Ok(json!({ "view": view, "sender_signature_verified": signed }))
    })
    .await
    .map_err(message)?
}

#[tauri::command]
pub fn delivery_cancel(window: tauri::WebviewWindow) -> Result<(), String> {
    authorize(&window)?;
    let mut state = lock()?;
    state.pending = None;
    if let Some(active) = &state.active {
        active.store(true, Ordering::Relaxed);
    }
    Ok(())
}

#[tauri::command]
pub fn delivery_startup(
    window: tauri::WebviewWindow,
) -> Result<Option<crate::startup::StartupLocation>, String> {
    authorize(&window)?;
    crate::startup::delivery_startup()
}

#[tauri::command]
pub async fn delivery_recover(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    id: String,
) -> Result<Option<Value>, String> {
    authorize(&window)?;
    let job = {
        let mut state = lock()?;
        Job::start(&mut state)?
    };
    tauri::async_runtime::spawn_blocking(move || {
        let root = private_root(&app)?.join("delivery-journal");
        let _guard = crate::process_lock::acquire(&root)?;
        let journal = Journal::open(root).map_err(message)?;
        let published =
            fileworks::modules::delivery_guard::recover_delivery_publication(&journal, &id, &job.0)
                .map_err(message)?;
        Ok(published.map(|output| json!({ "path": output.path, "receipt_id": output.receipt_id })))
    })
    .await
    .map_err(message)?
}

#[tauri::command]
pub async fn delivery_pending_recovery(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
) -> Result<Vec<Value>, String> {
    authorize(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        let root = private_root(&app)?.join("delivery-journal");
        if !root.try_exists().map_err(message)? {
            return Ok(Vec::new());
        }
        let journal = Journal::open(root).map_err(message)?;
        Ok(journal
            .entries()
            .map_err(message)?
            .into_iter()
            .filter(|entry| entry.unresolved() && entry.start.expected_delivery_package.is_some())
            .map(|entry| json!({ "id": entry.start.id, "path": entry.start.destination }))
            .take(100)
            .collect())
    })
    .await
    .map_err(message)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_mappings_preserve_unicode_and_relative_structure() {
        let root = tempfile::tempdir().unwrap();
        let files = [
            root.path().join("first/Rapor.txt"),
            root.path().join("second/Özet.txt"),
        ];
        let (base, entries) = source_mappings(&files).unwrap();
        assert_eq!(base, root.path());
        assert_eq!(entries[1].source, "second/Özet.txt");
        assert_eq!(entries[0].output, "first/Rapor.txt");
    }
}
