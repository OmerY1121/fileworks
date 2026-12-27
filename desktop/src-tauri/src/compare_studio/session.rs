//! Server-owned merge previews, reviewed drafts and explicit original-preserving execution.
use super::Job;
use fileworks::core::compare_merge::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::Manager;

const MAX_RESPONSE: usize = 32 * 1024 * 1024;
struct Output(Vec<u8>);
impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_RESPONSE - self.0.len() {
            return Err(io::Error::other("Merge response limit exceeded"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
fn encode(value: &impl Serialize) -> Result<String, String> {
    let mut out = Output(Vec::new());
    serde_json::to_writer(&mut out, value).map_err(err)?;
    String::from_utf8(out.0).map_err(err)
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn parse<T: serde::de::DeserializeOwned>(json: &str) -> Result<T, String> {
    if json.len() > MAX_REQUEST_BYTES {
        return Err("Merge request too large".into());
    }
    serde_json::from_str(json).map_err(|_| "Invalid merge request".into())
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Text {
        inputs: [PathBuf; 3],
        destination: PathBuf,
    },
    Multi {
        sources: Vec<PathBuf>,
        destination: PathBuf,
        #[serde(default)]
        prefer_first: bool,
        #[serde(default)]
        choices: BTreeMap<PathBuf, usize>,
    },
    Sync {
        left: PathBuf,
        right: PathBuf,
        #[serde(default)]
        bidirectional: bool,
        #[serde(default)]
        use_baseline: bool,
        #[serde(default)]
        propagate_file_deletions: bool,
    },
}
impl Request {
    fn paths(&self) -> Vec<PathBuf> {
        match self {
            Self::Text {
                inputs,
                destination,
            } => inputs
                .iter()
                .chain(std::iter::once(destination))
                .cloned()
                .collect(),
            Self::Multi {
                sources,
                destination,
                ..
            } => sources
                .iter()
                .chain(std::iter::once(destination))
                .cloned()
                .collect(),
            Self::Sync { left, right, .. } => vec![left.clone(), right.clone()],
        }
    }
}
fn protect(root: &Path, paths: &[PathBuf]) -> Result<(), String> {
    for path in paths {
        if !path.is_absolute()
            || path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err("Absolute paths without parent components required".into());
        }
        crate::protected_data::protect(root, path).map_err(err)?;
    }
    Ok(())
}
fn context(job: &Job) -> CompareContext {
    CompareContext::new(CompareOptions::default(), job.cancellation.clone())
}
fn primary(window: &tauri::WebviewWindow) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Merge commands require the main window".into());
    }
    Ok(())
}
fn root(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path().app_local_data_dir().map_err(err)
}

enum Preview {
    Text {
        inputs: [PathBuf; 3],
        destination: PathBuf,
        value: MergePreview,
    },
    Multi {
        destination: PathBuf,
        options: MultiMergeOptions,
        value: MultiMergePreview,
    },
    Sync {
        baseline: Option<SyncBaseline>,
        value: Box<SyncPreview>,
    },
}
impl Preview {
    fn build(
        request: Request,
        baseline: Option<&SyncBaseline>,
        ctx: &mut CompareContext,
    ) -> Result<Self, String> {
        Ok(match request {
            Request::Text {
                inputs,
                destination,
            } => {
                let value =
                    merge_text_files(&inputs[0], &inputs[1], &inputs[2], ctx).map_err(err)?;
                Self::Text {
                    inputs,
                    destination,
                    value,
                }
            }
            Request::Multi {
                sources,
                destination,
                prefer_first,
                choices,
            } => {
                let options = MultiMergeOptions {
                    policy: if prefer_first {
                        MultiConflictPolicy::PreferFirstSource
                    } else {
                        MultiConflictPolicy::Manual
                    },
                    choices,
                };
                let value = preview_multi_merge(&sources, &options, ctx).map_err(err)?;
                Self::Multi {
                    destination,
                    options,
                    value,
                }
            }
            Request::Sync {
                left,
                right,
                bidirectional,
                use_baseline,
                propagate_file_deletions,
            } => {
                if use_baseline && !bidirectional {
                    return Err("Baseline requires bidirectional sync".into());
                }
                if propagate_file_deletions && !(bidirectional && use_baseline) {
                    return Err(
                        "Deletion propagation requires bidirectional sync with a baseline".into(),
                    );
                }
                let baseline = if use_baseline {
                    Some(baseline.ok_or("No captured baseline")?.clone())
                } else {
                    None
                };
                let options = SyncOptions {
                    mode: if bidirectional {
                        SyncMode::Bidirectional
                    } else {
                        SyncMode::LeftToRight
                    },
                    propagate_file_deletions,
                };
                let value = preview_folder_sync(left, right, baseline.as_ref(), options, ctx)
                    .map_err(err)?;
                Self::Sync {
                    baseline,
                    value: Box::new(value),
                }
            }
        })
    }
    fn response(&self, id: u64) -> Result<String, String> {
        #[derive(Serialize)]
        struct View<'a, T> {
            session_id: u64,
            kind: &'static str,
            preview: &'a T,
        }
        match self {
            Self::Text { value, .. } => encode(&View {
                session_id: id,
                kind: "text",
                preview: value,
            }),
            Self::Multi { value, .. } => encode(&View {
                session_id: id,
                kind: "multi",
                preview: value,
            }),
            Self::Sync { value, .. } => encode(&View {
                session_id: id,
                kind: "sync",
                preview: value.as_ref(),
            }),
        }
    }
    fn prepare(
        &self,
        resolutions: &[MergeResolution],
        ctx: &mut CompareContext,
    ) -> Result<MergePlanDraft, String> {
        if !matches!(self, Self::Text { .. }) && !resolutions.is_empty() {
            return Err("Unexpected text resolutions".into());
        }
        match self {
            Self::Text {
                inputs,
                destination,
                value,
            } => prepare_text_plan(inputs, value, resolutions, destination, ctx),
            Self::Multi {
                destination,
                options,
                value,
            } => prepare_multi_plan(value, options, destination, ctx),
            Self::Sync { baseline, value } => prepare_sync_plan(value, baseline.as_ref(), ctx),
        }
        .map_err(err)
    }
}
fn create_only(draft: &MergePlanDraft) -> bool {
    draft.operations().iter().all(|op| {
        !matches!(
            op,
            PlannedMergeOperation::DeleteFile { .. }
                | PlannedMergeOperation::CopyFile {
                    expected_destination: Some(_),
                    ..
                }
        )
    })
}
struct Session {
    id: u64,
    paths: Vec<PathBuf>,
    phase: Phase,
}
enum Phase {
    Preview(Preview),
    Draft { id: u64, value: MergePlanDraft },
    Receipt(MergeExecution),
    Consumed,
}
struct Registry {
    session: Option<Session>,
    baseline: Option<SyncBaseline>,
}
static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
    session: None,
    baseline: None,
});
fn registry() -> Result<std::sync::MutexGuard<'static, Registry>, String> {
    REGISTRY
        .lock()
        .map_err(|_| "Merge state unavailable".into())
}
fn take_session(id: u64) -> Result<Session, String> {
    let mut state = registry()?;
    if state.session.as_ref().map(|s| s.id) != Some(id) {
        return Err("Unknown or stale merge session".into());
    }
    state
        .session
        .take()
        .ok_or_else(|| "Missing merge session".into())
}
// The shared Job admission gate serializes all merge and compare workers. Restore
// the session on ordinary errors; never hold the registry mutex during I/O.
fn with_session<T>(
    id: u64,
    f: impl FnOnce(&mut Session) -> Result<T, String>,
) -> Result<T, String> {
    let mut session = take_session(id)?;
    let result = f(&mut session);
    registry()?.session = Some(session);
    result
}
fn check_draft(
    phase: &Phase,
    plan_id: u64,
    confirmed: bool,
    retain_originals: bool,
) -> Result<(), String> {
    if !confirmed {
        return Err("Explicit plan confirmation required".into());
    }
    match phase {
        Phase::Draft { id, value } if *id == plan_id => {
            if !create_only(value) && !retain_originals {
                return Err("Explicit original-retention confirmation required".into());
            }
            Ok(())
        }
        _ => Err("Unknown, stale or unsupported merge plan".into()),
    }
}
// The server chooses the engine from the reviewed plan, never a client operation list.
fn execute_reviewed(
    draft: MergePlanDraft,
    root: &Path,
    ctx: &mut CompareContext,
) -> Result<MergeExecution, String> {
    let preserve = !create_only(&draft);
    let checkpoint = prepare_merge_checkpoint(draft.approve(), root, ctx).map_err(err)?;
    let checkpoint_path = checkpoint.directory().to_path_buf();
    let result = if preserve {
        execute_merge_checkpoint_preserving_originals(checkpoint, ctx)
    } else {
        execute_merge_checkpoint(checkpoint, ctx)
    };
    result.map_err(|e| format!("{}; checkpoint: {}", e, checkpoint_path.display()))
}
#[derive(Serialize)]
struct ReceiptView<'a> {
    completed: bool,
    created_count: usize,
    failure: Option<String>,
    checkpoint_directory: &'a Path,
    rollback_error: Option<String>,
}
fn receipt_view(
    receipt: &MergeExecution,
    rollback_error: Option<String>,
) -> Result<String, String> {
    encode(&ReceiptView {
        completed: receipt.completed(),
        created_count: receipt.created_count(),
        failure: receipt.failure().map(err),
        checkpoint_directory: receipt.checkpoint_directory(),
        rollback_error,
    })
}
#[tauri::command]
pub async fn compare_studio_capture_baseline(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    job_id: u64,
    left: PathBuf,
    right: PathBuf,
) -> Result<usize, String> {
    fileworks::license::Feature::Studio.require()?;
    primary(&window)?;
    let root = root(&app)?;
    let job = Job::begin(job_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        require_idle_session()?;
        protect(&root, &[left.clone(), right.clone()])?;
        let baseline = capture_sync_baseline(left, right, &mut context(&job)).map_err(err)?;
        let count = baseline.len();
        registry()?.baseline = Some(baseline);
        Ok(count)
    })
    .await
    .map_err(err)?
}
#[tauri::command]
pub async fn compare_studio_merge_preview(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    job_id: u64,
    request_json: String,
) -> Result<String, String> {
    fileworks::license::Feature::Studio.require()?;
    primary(&window)?;
    let request: Request = parse(&request_json)?;
    let root = root(&app)?;
    let job = Job::begin(job_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        if matches!(&request, Request::Multi { sources, .. } if !(2..=32).contains(&sources.len()))
        {
            return Err("Invalid merge source count".into());
        }
        let paths = request.paths();
        protect(&root, &paths)?;
        let baseline = {
            let state = registry()?;
            if state.session.is_some() {
                return Err("Close the previous merge session first".into());
            }
            if matches!(
                &request,
                Request::Sync {
                    use_baseline: true,
                    ..
                }
            ) {
                state.baseline.clone()
            } else {
                None
            }
        };
        let mut ctx = context(&job);
        let preview = Preview::build(request, baseline.as_ref(), &mut ctx)?;
        let response = preview.response(job_id)?;
        ctx.check_cancelled().map_err(err)?;
        registry()?.session = Some(Session {
            id: job_id,
            paths,
            phase: Phase::Preview(preview),
        });
        Ok(response)
    })
    .await
    .map_err(err)?
}
#[tauri::command]
pub async fn compare_studio_merge_prepare(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    job_id: u64,
    session_id: u64,
    resolutions_json: String,
) -> Result<String, String> {
    fileworks::license::Feature::Studio.require()?;
    primary(&window)?;
    let resolutions: Vec<MergeResolution> = parse(&resolutions_json)?;
    let root = root(&app)?;
    let job = Job::begin(job_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        with_session(session_id, |session| {
            protect(&root, &session.paths)?;
            let Phase::Preview(preview) = &session.phase else {
                return Err("Merge preview required".into());
            };
            let mut ctx = context(&job);
            let draft = preview.prepare(&resolutions, &mut ctx)?;
            #[derive(Serialize)]
            struct View<'a> {
                session_id: u64,
                plan_id: u64,
                executable: bool,
                requires_original_retention: bool,
                operations: &'a [PlannedMergeOperation],
            }
            let response = encode(&View {
                session_id,
                plan_id: job_id,
                executable: true,
                requires_original_retention: !create_only(&draft),
                operations: draft.operations(),
            })?;
            ctx.check_cancelled().map_err(err)?;
            session.phase = Phase::Draft {
                id: job_id,
                value: draft,
            };
            Ok(response)
        })
    })
    .await
    .map_err(err)?
}
#[tauri::command]
pub async fn compare_studio_merge_execute(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    job_id: u64,
    session_id: u64,
    plan_id: u64,
    confirmed: bool,
    retain_originals: Option<bool>,
) -> Result<String, String> {
    fileworks::license::Feature::Studio.require()?;
    primary(&window)?;
    run_reviewed_merge(
        app,
        job_id,
        session_id,
        plan_id,
        confirmed,
        retain_originals.unwrap_or(false),
        false,
    )
    .await
}
#[tauri::command]
pub async fn compare_studio_merge_execute_volumes(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    job_id: u64,
    session_id: u64,
    plan_id: u64,
    confirmed: bool,
    retain_originals: Option<bool>,
) -> Result<String, String> {
    fileworks::license::Feature::Studio.require()?;
    primary(&window)?;
    run_reviewed_merge(
        app,
        job_id,
        session_id,
        plan_id,
        confirmed,
        retain_originals.unwrap_or(false),
        true,
    )
    .await
}

async fn run_reviewed_merge(
    app: tauri::AppHandle,
    job_id: u64,
    session_id: u64,
    plan_id: u64,
    confirmed: bool,
    retain_originals: bool,
    multi_volume: bool,
) -> Result<String, String> {
    let root = root(&app)?;
    let job = Job::begin(job_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        with_session(session_id, |session| {
            check_draft(&session.phase, plan_id, confirmed, retain_originals)?;
            protect(&root, &session.paths)?;
            // Checkpoints are owned by the app, never a caller-selected path.
            // Reject linked/reparse-point ancestors before creating checkpoint storage.
            ensure_state_root(&root)?;
            let volumes = if multi_volume {
                use tauri_plugin_dialog::DialogExt;
                if cfg!(windows) && !cfg!(feature = "beta-native-validation") {
                    return Err(crate::localize(
                        "Multi-volume execution requires the Windows validation build",
                        "Birden fazla diskte uygulama için Windows doğrulama sürümü gerekir",
                    )
                    .into());
                }
                let Some(selected) = app
                    .dialog()
                    .file()
                    .set_title(crate::localize(
                        "Select private backup folder(s), one on each additional target volume",
                        "Her ek hedef birimde bir özel yedek klasörü seçin",
                    ))
                    .blocking_pick_folders()
                else {
                    return Ok("{\"cancelled\":true}".to_owned());
                };
                if selected.is_empty() || selected.len() > 31 {
                    return Err("Select 1 to 31 backup folders".into());
                }
                let paths: Vec<PathBuf> = selected
                    .into_iter()
                    .map(|file| file.into_path().map_err(err))
                    .collect::<Result<_, _>>()?;
                protect(&root, &paths)?;
                Some(paths)
            } else {
                None
            };
            fileworks::license::Feature::Studio.require()?;
            let Phase::Draft { value, .. } = std::mem::replace(&mut session.phase, Phase::Consumed)
            else {
                return Err("Missing reviewed draft".into());
            };
            let mut ctx = context(&job);
            let receipt = if let Some(volumes) = volumes {
                let checkpoint =
                    prepare_multi_volume_checkpoint(value.approve(), &root, &volumes, &mut ctx)
                        .map_err(err)?;
                let location = checkpoint.directory().to_owned();
                checkpoint
                    .execute_multi_volume_preserving_originals(&mut ctx)
                    .map_err(|e| format!("{e}; checkpoint: {location:?}"))?
            } else {
                execute_reviewed(value, &root, &mut ctx)?
            };
            let response = receipt_view(&receipt, None);
            session.phase = Phase::Receipt(receipt);
            response
        })
    })
    .await
    .map_err(err)?
}
#[tauri::command]
pub async fn compare_studio_merge_rollback(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    job_id: u64,
    session_id: u64,
    confirmed: bool,
) -> Result<String, String> {
    primary(&window)?;
    if !confirmed {
        return Err("Explicit rollback confirmation required".into());
    }
    let root = root(&app)?;
    let job = Job::begin(job_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        with_session(session_id, |session| {
            protect(&root, &session.paths)?;
            let Phase::Receipt(receipt) = &mut session.phase else {
                return Err("No execution receipt".into());
            };
            let failure = receipt.rollback(&mut context(&job)).err().map(err);
            receipt_view(receipt, failure)
        })
    })
    .await
    .map_err(err)?
}
#[tauri::command]
pub fn compare_studio_merge_close(
    window: tauri::WebviewWindow,
    job_id: u64,
    session_id: u64,
    discard_receipt: bool,
) -> Result<(), String> {
    primary(&window)?;
    let _job = Job::begin(job_id)?;
    let mut state = registry()?;
    let session = state
        .session
        .as_ref()
        .filter(|s| s.id == session_id)
        .ok_or("Unknown or stale merge session")?;
    if matches!(&session.phase, Phase::Receipt(r) if r.created_count() != 0 || !r.completed())
        && !discard_receipt
    {
        return Err("Closing loses in-memory rollback; explicit confirmation required".into());
    }
    state.session = None;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fileworks::core::storage::ScanCancellation;
    fn ctx() -> CompareContext {
        CompareContext::new(CompareOptions::default(), ScanCancellation::new())
    }
    #[test]
    fn rejects_unknown_fields_and_oversized_request() {
        assert!(
            parse::<Request>(r#"{"kind":"sync","left":"a","right":"b","unexpected":true}"#)
                .is_err()
        );
        assert!(parse::<Request>(&" ".repeat(MAX_REQUEST_BYTES + 1)).is_err());
    }
    #[test]
    fn protects_application_paths() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("app");
        assert!(protect(&root, &[root.join("private")]).is_err());
        assert!(protect(&root, &[PathBuf::from("relative")]).is_err());
        assert!(protect(&root, &[temp.path().join("other")]).is_ok());
    }
    #[test]
    fn sync_preview_requires_baseline_if_requested() {
        let request = Request::Sync {
            left: "a".into(),
            right: "b".into(),
            bidirectional: true,
            use_baseline: true,
            propagate_file_deletions: false,
        };
        assert!(Preview::build(request, None, &mut ctx()).is_err());
    }
    #[test]
    fn text_review_and_confirmation() {
        let t = tempfile::tempdir().unwrap();
        let inputs = [
            t.path().join("base"),
            t.path().join("local"),
            t.path().join("incoming"),
        ];
        for (p, s) in inputs.iter().zip(["a\n", "b\n", "a\n"]) {
            std::fs::write(p, s).unwrap();
        }
        let destination = t.path().join("out");
        let preview = Preview::build(
            Request::Text {
                inputs,
                destination: destination.clone(),
            },
            None,
            &mut ctx(),
        )
        .unwrap();
        assert!(preview.response(1).unwrap().contains("session_id"));
        let draft = preview.prepare(&[], &mut ctx()).unwrap();
        let phase = Phase::Draft {
            id: 2,
            value: draft,
        };
        assert!(check_draft(&phase, 2, false, false).is_err());
        assert!(check_draft(&phase, 1, true, false).is_err());
        assert!(check_draft(&phase, 2, true, false).is_ok());
        assert!(check_draft(&Phase::Consumed, 2, true, false).is_err());
        assert!(!destination.exists());
    }
    #[test]
    fn sync_replacement_requires_retention_approval_and_rolls_back() {
        let t = tempfile::tempdir().unwrap();
        let left = t.path().join("left");
        let right = t.path().join("right");
        std::fs::create_dir(&left).unwrap();
        std::fs::create_dir(&right).unwrap();
        std::fs::write(left.join("file"), b"new").unwrap();
        std::fs::write(right.join("file"), b"old").unwrap();
        let preview = Preview::build(
            Request::Sync {
                left,
                right,
                bidirectional: false,
                use_baseline: false,
                propagate_file_deletions: false,
            },
            None,
            &mut ctx(),
        )
        .unwrap();
        let draft = preview.prepare(&[], &mut ctx()).unwrap();
        assert!(!create_only(&draft));
        let phase = Phase::Draft {
            id: 2,
            value: draft,
        };
        assert!(check_draft(&phase, 2, true, false).is_err());
        assert!(check_draft(&phase, 2, false, true).is_err());
        assert!(check_draft(&phase, 3, true, true).is_err());
        assert!(check_draft(&phase, 2, true, true).is_ok());
        let Phase::Draft { value, .. } = phase else {
            unreachable!()
        };
        let storage = t.path().join("checkpoints");
        std::fs::create_dir(&storage).unwrap();
        let mut receipt = execute_reviewed(value, &storage, &mut ctx()).unwrap();
        assert!(receipt.completed(), "{:?}", receipt.failure());
        assert_eq!(std::fs::read(t.path().join("right/file")).unwrap(), b"new");
        receipt.rollback(&mut ctx()).unwrap();
        assert_eq!(std::fs::read(t.path().join("right/file")).unwrap(), b"old");
    }
    #[test]
    fn sync_deletion_requires_baseline_and_retains_original() {
        let t = tempfile::tempdir().unwrap();
        let left = t.path().join("left");
        let right = t.path().join("right");
        let storage = t.path().join("checkpoints");
        for path in [&left, &right, &storage] {
            std::fs::create_dir(path).unwrap();
        }
        for path in [&left, &right] {
            std::fs::write(path.join("file"), b"original").unwrap();
        }
        let baseline = capture_sync_baseline(&left, &right, &mut ctx()).unwrap();
        std::fs::remove_file(left.join("file")).unwrap();
        let request = |use_baseline| Request::Sync {
            left: left.clone(),
            right: right.clone(),
            bidirectional: true,
            use_baseline,
            propagate_file_deletions: true,
        };
        assert!(Preview::build(request(false), Some(&baseline), &mut ctx()).is_err());
        let preview = Preview::build(request(true), Some(&baseline), &mut ctx()).unwrap();
        let draft = preview.prepare(&[], &mut ctx()).unwrap();
        assert!(matches!(
            draft.operations(),
            [PlannedMergeOperation::DeleteFile { .. }]
        ));
        let mut receipt = execute_reviewed(draft, &storage, &mut ctx()).unwrap();
        assert!(receipt.completed(), "{:?}", receipt.failure());
        assert!(!right.join("file").exists());
        receipt.rollback(&mut ctx()).unwrap();
        assert_eq!(std::fs::read(right.join("file")).unwrap(), b"original");
    }
    #[test]
    fn stale_text_preview_cannot_prepare() {
        let t = tempfile::tempdir().unwrap();
        let inputs = [
            t.path().join("base"),
            t.path().join("local"),
            t.path().join("incoming"),
        ];
        for p in &inputs {
            std::fs::write(p, b"a\n").unwrap();
        }
        let destination = t.path().join("out");
        let preview = Preview::build(
            Request::Text {
                inputs: inputs.clone(),
                destination,
            },
            None,
            &mut ctx(),
        )
        .unwrap();
        std::fs::write(&inputs[1], b"new\n").unwrap();
        assert!(preview.prepare(&[], &mut ctx()).is_err());
    }
    #[test]
    fn bounded_output_rejects_overflow() {
        let mut out = Output(vec![0; MAX_RESPONSE]);
        assert!(out.write_all(b"x").is_err());
    }
}

// Persistent records are addressed by opaque, single-component names, never
// by a caller-supplied path into the application's private storage.
fn state_name(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
fn plain_directory(path: &Path) -> Result<(), String> {
    if !path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("Invalid private state directory".into());
    }
    for ancestor in path.ancestors() {
        let metadata = std::fs::symlink_metadata(ancestor).map_err(err)?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err("Private state directory must not follow links".into());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 {
                return Err("Private state directory must not follow reparse points".into());
            }
        }
    }
    Ok(())
}
fn ensure_state_root(root: &Path) -> Result<(), String> {
    // Only create the application-owned path, after validating the nearest
    // existing ancestor. Recheck the full chain before accessing state.
    if !root.is_absolute()
        || root
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("Invalid private state root".into());
    }
    let mut ancestor = root;
    loop {
        match std::fs::symlink_metadata(ancestor) {
            Ok(_) => break,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                ancestor = ancestor.parent().ok_or("No existing state ancestor")?;
            }
            Err(e) => return Err(err(e)),
        }
    }
    plain_directory(ancestor)?;
    std::fs::create_dir_all(root).map_err(err)?;
    plain_directory(root)
}
fn baseline_path(root: &Path, id: &str) -> Result<PathBuf, String> {
    if !state_name(id) {
        return Err("Invalid baseline identifier".into());
    }
    Ok(root.join(format!("fileworks-sync-{id}.baseline")))
}
fn checkpoint_path(root: &Path, id: &str) -> Result<PathBuf, String> {
    let suffix = id
        .strip_prefix("fileworks-checkpoint-")
        .ok_or("Invalid checkpoint identifier")?;
    if !state_name(suffix) {
        return Err("Invalid checkpoint identifier".into());
    }
    plain_directory(root)?;
    let path = root.join(id);
    plain_directory(&path)?;
    Ok(path)
}
fn require_idle_session() -> Result<(), String> {
    if registry()?.session.is_some() {
        return Err("Close the merge session before accessing persistent state".into());
    }
    Ok(())
}
fn save_baseline_record(
    root: &Path,
    id: &str,
    baseline: &SyncBaseline,
    ctx: &CompareContext,
) -> Result<(), String> {
    let path = baseline_path(root, id)?;
    protect(root, baseline.root_paths())?;
    ensure_state_root(root)?;
    save_sync_baseline(baseline, path, ctx).map_err(err)
}
fn load_baseline_record(
    root: &Path,
    id: &str,
    ctx: &mut CompareContext,
) -> Result<SyncBaseline, String> {
    let path = baseline_path(root, id)?;
    plain_directory(root)?;
    let baseline = load_sync_baseline(path, ctx).map_err(err)?;
    protect(root, baseline.root_paths())?;
    Ok(baseline)
}
fn inspect_record(root: &Path, id: &str, ctx: &mut CompareContext) -> Result<String, String> {
    let directory = checkpoint_path(root, id)?;
    encode(&inspect_merge_checkpoint(directory, ctx).map_err(err)?)
}
fn restore_record(
    root: &Path,
    id: &str,
    index: usize,
    destination: &Path,
    confirmed: bool,
    ctx: &mut CompareContext,
) -> Result<String, String> {
    if !confirmed {
        return Err("Explicit recovery confirmation required".into());
    }
    protect(root, &[destination.to_path_buf()])?;
    let directory = checkpoint_path(root, id)?;
    encode(&restore_retained_original(directory, index, destination, ctx).map_err(err)?)
}
// Separate explicit action: the ordinary restore still refuses an occupied target.
fn restore_preserving_record(
    root: &Path,
    id: &str,
    index: usize,
    destination: &Path,
    confirmed: bool,
    ctx: &mut CompareContext,
) -> Result<String, String> {
    if !confirmed {
        return Err("Explicit replacement recovery confirmation required".into());
    }
    protect(root, &[destination.to_path_buf()])?;
    let directory = checkpoint_path(root, id)?;
    encode(
        &restore_original_preserving_replacement(directory, index, destination, ctx)
            .map_err(err)?,
    )
}

#[tauri::command]
pub async fn compare_studio_restore_preserving_replacement(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    job_id: u64,
    checkpoint_id: String,
    operation_index: usize,
    destination: PathBuf,
    confirmed: bool,
) -> Result<String, String> {
    primary(&window)?;
    if !confirmed {
        return Err("Explicit replacement recovery confirmation required".into());
    }
    let root = root(&app)?;
    let job = Job::begin(job_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        require_idle_session()?;
        restore_preserving_record(
            &root,
            &checkpoint_id,
            operation_index,
            &destination,
            confirmed,
            &mut context(&job),
        )
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub async fn compare_studio_save_baseline(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    job_id: u64,
    baseline_id: String,
) -> Result<(), String> {
    fileworks::license::Feature::Studio.require()?;
    primary(&window)?;
    let root = root(&app)?;
    let job = Job::begin(job_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        require_idle_session()?;
        let baseline = registry()?.baseline.take().ok_or("No captured baseline")?;
        let result = save_baseline_record(&root, &baseline_id, &baseline, &context(&job));
        registry()?.baseline = Some(baseline);
        result
    })
    .await
    .map_err(err)?
}
#[tauri::command]
pub async fn compare_studio_load_baseline(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    job_id: u64,
    baseline_id: String,
) -> Result<usize, String> {
    fileworks::license::Feature::Studio.require()?;
    primary(&window)?;
    let root = root(&app)?;
    let job = Job::begin(job_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        require_idle_session()?;
        let baseline = load_baseline_record(&root, &baseline_id, &mut context(&job))?;
        let count = baseline.len();
        registry()?.baseline = Some(baseline);
        Ok(count)
    })
    .await
    .map_err(err)?
}
#[tauri::command]
pub async fn compare_studio_inspect_checkpoint(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    job_id: u64,
    checkpoint_id: String,
    multi_volume: Option<bool>,
) -> Result<String, String> {
    primary(&window)?;
    let root = root(&app)?;
    let job = Job::begin(job_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        require_idle_session()?;
        let mut ctx = context(&job);
        if multi_volume.unwrap_or(false) {
            let directory = checkpoint_path(&root, &checkpoint_id)?;
            encode(&MergeCheckpoint::inspect_multi_volume(&directory, &mut ctx).map_err(err)?)
        } else {
            inspect_record(&root, &checkpoint_id, &mut ctx)
        }
    })
    .await
    .map_err(err)?
}
#[tauri::command]
pub async fn compare_studio_recover_volume(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    job_id: u64,
    checkpoint_id: String,
    operation_index: usize,
    destination: PathBuf,
    created_output: bool,
) -> Result<String, String> {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
    primary(&window)?;
    if cfg!(windows) && !cfg!(feature = "beta-native-validation") {
        return Err("Multi-volume recovery requires the Windows validation build".into());
    }
    let root = root(&app)?;
    let job = Job::begin(job_id)?;
    tauri::async_runtime::spawn_blocking(move||{
        require_idle_session()?;
        protect(&root,std::slice::from_ref(&destination))?;
        let central=checkpoint_path(&root,&checkpoint_id)?;
        let retention=app.dialog().file().set_title(crate::localize("Select the private checkpoint directory on the destination volume", "Hedef birimdeki özel denetim noktası dizinini seçin")).blocking_pick_folder().ok_or("Recovery cancelled")?.into_path().map_err(err)?;
        let action=if created_output {crate::localize("Retain the verified newly created file or empty directory", "Doğrulanmış yeni dosya veya boş dizin saklansın mı")} else {crate::localize("Restore the original, retaining any verified replacement", "Doğrulanmış yeni sürüm korunarak aslı geri yüklensin mi")};
        if !app.dialog().message(if crate::turkish(){format!("{action}?\nDenetim noktası: {checkpoint_id}\nİşlem: {operation_index}\nHedef: {destination:?}\nDepolama: {retention:?}")}else{format!("{action}?\nCheckpoint: {checkpoint_id}\nOperation: {operation_index}\nDestination: {destination:?}\nStorage: {retention:?}")}).title(crate::localize("Confirm checkpoint recovery", "Denetim noktası kurtarmasını onaylayın")).buttons(MessageDialogButtons::OkCancel).blocking_show(){return Err("Recovery cancelled".into());}
        let _operation=crate::file_ops::OPERATION_LOCK.lock().map_err(|_|"Operation lock unavailable")?;
        let _process=crate::process_lock::acquire(&root.join("journal"))?;
        let mut ctx=context(&job);
        if created_output { encode(&MergeCheckpoint::retain_interrupted_output(&central,&retention,operation_index,&destination,&mut ctx).map_err(err)?) }
        else {encode(&MergeCheckpoint::restore_multi_volume_preserving_replacement(&central,&retention,operation_index,&destination,&mut ctx).map_err(err)?)}
    }).await.map_err(err)?
}
#[tauri::command]
pub async fn compare_studio_restore_original(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    job_id: u64,
    checkpoint_id: String,
    operation_index: usize,
    destination: PathBuf,
    confirmed: bool,
) -> Result<String, String> {
    primary(&window)?;
    if !confirmed {
        return Err("Explicit recovery confirmation required".into());
    }
    let root = root(&app)?;
    let job = Job::begin(job_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        require_idle_session()?;
        restore_record(
            &root,
            &checkpoint_id,
            operation_index,
            &destination,
            confirmed,
            &mut context(&job),
        )
    })
    .await
    .map_err(err)?
}

#[cfg(test)]
mod persistence_tests {
    use super::*;
    use fileworks::core::storage::ScanCancellation;
    fn ctx() -> CompareContext {
        CompareContext::new(CompareOptions::default(), ScanCancellation::new())
    }
    #[test]
    fn state_identifiers_reject_paths_and_oversized_values() {
        let t = tempfile::tempdir().unwrap();
        for id in ["", "..", "a/b", "a\\b", "C:stream", "a.", "a ", "ğ"] {
            assert!(baseline_path(t.path(), id).is_err(), "{id}");
        }
        assert!(baseline_path(t.path(), &"x".repeat(65)).is_err());
        assert!(baseline_path(t.path(), "generation-1").is_ok());
        assert!(checkpoint_path(t.path(), "../fileworks-checkpoint-test").is_err());
    }
    #[test]
    fn baseline_record_roundtrip_and_no_clobber() {
        let t = tempfile::tempdir().unwrap();
        let left = t.path().join("left");
        let right = t.path().join("right");
        let root = t.path().join("app");
        std::fs::create_dir(&left).unwrap();
        std::fs::create_dir(&right).unwrap();
        std::fs::write(left.join("x"), b"same").unwrap();
        std::fs::write(right.join("x"), b"same").unwrap();
        let base = capture_sync_baseline(&left, &right, &mut ctx()).unwrap();
        save_baseline_record(&root, "one", &base, &ctx()).unwrap();
        assert!(save_baseline_record(&root, "one", &base, &ctx()).is_err());
        assert_eq!(
            load_baseline_record(&root, "one", &mut ctx()).unwrap(),
            base
        );
    }
    #[test]
    fn private_baseline_roots_are_rejected() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("app");
        let left = root.join("left");
        let right = t.path().join("right");
        std::fs::create_dir_all(&left).unwrap();
        std::fs::create_dir(&right).unwrap();
        let base = capture_sync_baseline(&left, &right, &mut ctx()).unwrap();
        assert!(save_baseline_record(&root, "one", &base, &ctx()).is_err());
        assert!(!baseline_path(&root, "one").unwrap().exists());
    }
    #[test]
    fn inspect_only_named_checkpoint_child() {
        let t = tempfile::tempdir().unwrap();
        let id = "fileworks-checkpoint-test";
        let dir = t.path().join(id);
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(
            dir.join("manifest.json"),
            br#"{"schema":1,"state":"prepared_not_executed","entries":[]}"#,
        )
        .unwrap();
        assert!(
            inspect_record(t.path(), id, &mut ctx())
                .unwrap()
                .contains("PreparedOnly")
        );
        assert!(inspect_record(t.path(), "test", &mut ctx()).is_err());
        assert!(inspect_record(t.path(), "fileworks-checkpoint-missing", &mut ctx()).is_err());
    }
    #[test]
    fn restore_requires_confirmation_and_external_destination() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("app");
        std::fs::create_dir(&root).unwrap();
        let id = "fileworks-checkpoint-test";
        std::fs::create_dir(root.join(id)).unwrap();
        assert!(
            restore_record(&root, id, 0, &t.path().join("outside"), false, &mut ctx()).is_err()
        );
        assert!(restore_record(&root, id, 0, &root.join("inside"), true, &mut ctx()).is_err());
        assert!(!root.join("inside").exists());
    }
    #[test]
    fn replacement_recovery_preserves_both_files_and_requires_confirmation() {
        let t = tempfile::tempdir().unwrap();
        let base = t.path().canonicalize().unwrap();
        let root = base.join("app");
        let left = base.join("left");
        let right = base.join("right");
        for path in [&root, &left, &right] {
            std::fs::create_dir(path).unwrap();
        }
        let destination = right.join("x");
        std::fs::write(left.join("x"), b"new").unwrap();
        std::fs::write(&destination, b"old").unwrap();
        let preview =
            preview_folder_sync(&left, &right, None, SyncOptions::default(), &mut ctx()).unwrap();
        let plan = prepare_sync_plan(&preview, None, &mut ctx())
            .unwrap()
            .approve();
        let checkpoint = prepare_merge_checkpoint(plan, &root, &mut ctx()).unwrap();
        let receipt =
            execute_merge_checkpoint_preserving_originals(checkpoint, &mut ctx()).unwrap();
        assert!(receipt.completed());
        let directory = receipt.checkpoint_directory().to_path_buf();
        drop(receipt);
        let id = directory.file_name().unwrap().to_str().unwrap();
        let journal = directory.join("execution.jsonl");
        let text = std::fs::read_to_string(&journal).unwrap();
        let (before, last) = text.trim_end_matches('\n').rsplit_once('\n').unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(last).unwrap()["event"],
            "completed"
        );
        std::fs::write(&journal, format!("{before}\n")).unwrap();
        assert!(restore_preserving_record(&root, id, 0, &destination, false, &mut ctx()).is_err());
        assert!(restore_record(&root, id, 0, &destination, true, &mut ctx()).is_err());
        assert_eq!(std::fs::read(&destination).unwrap(), b"new");
        let result =
            restore_preserving_record(&root, id, 0, &destination, true, &mut ctx()).unwrap();
        assert_eq!(result, "\"Restored\"");
        assert_eq!(std::fs::read(&destination).unwrap(), b"old");
        assert_eq!(
            std::fs::read(directory.join("recovery-replacement-00000000.bin")).unwrap(),
            b"new"
        );
    }

    #[test]
    fn replacement_recovery_rejects_private_target_and_invalid_identifier() {
        let t = tempfile::tempdir().unwrap();
        let base = t.path().canonicalize().unwrap();
        let root = base.join("app");
        std::fs::create_dir(&root).unwrap();
        let target = root.join("private.txt");
        std::fs::write(&target, b"keep").unwrap();
        assert!(
            restore_preserving_record(
                &root,
                "fileworks-checkpoint-test",
                0,
                &target,
                true,
                &mut ctx()
            )
            .is_err()
        );
        assert!(
            restore_preserving_record(
                &root,
                "../outside",
                0,
                &base.join("outside"),
                true,
                &mut ctx()
            )
            .is_err()
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"keep");
    }

    #[cfg(unix)]
    #[test]
    fn refuses_linked_private_directories() {
        let t = tempfile::tempdir().unwrap();
        let external = t.path().join("external");
        std::fs::create_dir(&external).unwrap();
        let root = t.path().join("app");
        std::fs::create_dir(&root).unwrap();
        std::os::unix::fs::symlink(&external, root.join("fileworks-checkpoint-link")).unwrap();
        assert!(checkpoint_path(&root, "fileworks-checkpoint-link").is_err());
        std::os::unix::fs::symlink(&external, t.path().join("alias")).unwrap();
        assert!(ensure_state_root(&t.path().join("alias").join("new")).is_err());
        assert!(!external.join("new").exists());
    }
}
