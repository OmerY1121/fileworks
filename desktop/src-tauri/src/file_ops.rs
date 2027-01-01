mod resume;
use fileonaut::core::conflicts::{CopyConflictPolicy, CopyOperationPlan, plan_copy_operation};
use fileonaut::core::journal::Journal;
use fileonaut::core::overwrite::execute_overwrite;
use fileonaut::core::{batch, directory_move, moving, operations, tracked};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::Manager;

pub(super) static OPERATION_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Copy,
    Move,
    Rename,
}

#[derive(Debug, Serialize)]
pub struct OperationResponse {
    completed: bool,
    message: String,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

pub(super) fn resolve_future_path(path: &Path) -> io::Result<PathBuf> {
    #[cfg(windows)]
    for part in path.components() {
        if let std::path::Component::Normal(name) = part {
            let name = name.to_string_lossy();
            // Do not let Win32 reinterpret an alternate data stream or an
            // ambiguous trailing dot/space as a different destination.
            if name.contains(':') || name.ends_with('.') || name.ends_with(' ') {
                return Err(invalid("Ambiguous Windows path component"));
            }
        }
    }
    for ancestor in path.ancestors() {
        match fs::canonicalize(ancestor) {
            Ok(resolved) => {
                let suffix = path.strip_prefix(ancestor).map_err(io::Error::other)?;

                if suffix
                    .components()
                    .any(|part| !matches!(part, std::path::Component::Normal(_)))
                {
                    return Err(invalid("Invalid path"));
                }

                return Ok(resolved.join(suffix));
            }

            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                match fs::symlink_metadata(ancestor) {
                    Ok(_) => return Err(error),
                    Err(missing) if missing.kind() == io::ErrorKind::NotFound => {}
                    Err(other) => return Err(other),
                }
            }

            Err(error) => return Err(error),
        }
    }

    Err(invalid("Could not resolve path"))
}

fn tracked_response<T>(
    operation: tracked::TrackedOperation<T>,
    fully_completed: bool,
) -> OperationResponse {
    let mut completed = fully_completed;

    let mut message = match operation.result {
        Ok(_) if fully_completed => "Operation completed".to_owned(),

        Ok(_) => "Verified copy created; source retained. Finalization required.".to_owned(),

        Err(error) => {
            completed = false;
            error.to_string()
        }
    };

    if let Some(error) = operation.journal_error {
        completed = false;
        message.push_str(&format!(
            "\nJournal error: {error}. Inspect files before retrying."
        ));
    }

    message.push_str(&format!("\nOperation ID: {}", operation.operation_id));

    OperationResponse { completed, message }
}

fn perform_with_policy(
    journal_path: &Path,
    action: Action,
    source: &Path,
    destination: &Path,
    control: &super::progress::Control,
    policy: &CopyConflictPolicy,
) -> io::Result<OperationResponse> {
    if control.cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(io::Error::other("Operation cancelled"));
    }

    if !source.is_absolute() || !destination.is_absolute() {
        return Err(invalid("Absolute paths are required"));
    }

    let metadata = fs::symlink_metadata(source)?;

    if super::explorer::is_link(&metadata) || (!metadata.is_file() && !metadata.is_dir()) {
        return Err(invalid("Unsupported source type"));
    }

    if (!matches!(action, Action::Copy) || metadata.is_dir())
        && !matches!(policy, CopyConflictPolicy::Reject)
    {
        return Err(invalid("Advanced conflict policies require a file copy"));
    }

    let source = fs::canonicalize(source)?;

    if source.file_name().is_none() {
        return Err(invalid("Cannot operate on a filesystem root"));
    }

    let destination_name = destination
        .file_name()
        .ok_or_else(|| invalid("Missing destination name"))?;

    let destination_parent = destination
        .parent()
        .ok_or_else(|| invalid("Missing destination parent"))?;

    let destination_parent = fs::canonicalize(destination_parent)?;

    let destination = destination_parent.join(destination_name);

    if !matches!(action, Action::Copy) || metadata.is_dir() {
        match fs::symlink_metadata(&destination) {
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "Destination already exists",
                ));
            }

            Err(error) if error.kind() == io::ErrorKind::NotFound => {}

            Err(error) => return Err(error),
        }
    }

    if matches!(action, Action::Rename) && source.parent() != Some(destination_parent.as_path()) {
        return Err(invalid("Rename must remain in the same directory"));
    }

    let journal_root = resolve_future_path(journal_path)?;

    crate::protected_data::protect_reserved(&journal_root, &source)?;
    crate::protected_data::protect_reserved(&journal_root, &destination)?;

    let policy = match policy {
        CopyConflictPolicy::Overwrite { backup } => {
            if !backup.is_absolute() {
                return Err(invalid("Absolute backup path required"));
            }

            let name = backup
                .file_name()
                .ok_or_else(|| invalid("Missing backup name"))?;

            let parent = backup
                .parent()
                .ok_or_else(|| invalid("Missing backup parent"))?;

            let backup = fs::canonicalize(parent)?.join(name);

            crate::protected_data::protect_reserved(&journal_root, &backup)?;

            CopyConflictPolicy::Overwrite { backup }
        }

        other => other.clone(),
    };

    let journal = Journal::open(&journal_root)?;

    match (action, metadata.is_dir()) {
        (Action::Copy, false) => match plan_copy_operation(&source, &destination, &policy)? {
            CopyOperationPlan::Copy(plan) => {
                let actual_destination = plan.destination.clone();

                let result = tracked::tracked_copy_with_progress(
                    &journal,
                    &plan,
                    &control.cancel,
                    |event| {
                        control.copy_progress(event, &source, 0, 0, u128::from(plan.bytes), 1);
                    },
                )?;

                let mut response = tracked_response(result, true);

                response
                    .message
                    .push_str(&format!("\nDestination: {}", actual_destination.display()));

                Ok(response)
            }

            CopyOperationPlan::Overwrite(plan) => {
                let report = execute_overwrite(&journal, &plan)?;

                Ok(OperationResponse {
                    completed: report.succeeded() && report.recorded(),
                    message: format!("{report:#?}"),
                })
            }

            CopyOperationPlan::Skipped { destination, .. } => Ok(OperationResponse {
                completed: true,
                message: format!("Skipped existing destination: {}", destination.display()),
            }),
        },

        (Action::Copy, true) => {
            let plan = batch::plan_directory_copy(&source, &destination)?;

            let mut base = 0u128;
            let mut completed = 0usize;

            let report = batch::execute_tracked_batch_copy(
                &journal,
                &plan,
                &control.cancel,
                |path, event| {
                    let finished = event.phase == operations::CopyPhase::Completed;
                    let bytes = event.bytes_copied;

                    control.copy_progress(
                        event,
                        path,
                        base,
                        completed,
                        plan.total_bytes(),
                        plan.file_count(),
                    );

                    if finished {
                        base += u128::from(bytes);
                        completed += 1;
                    }
                },
            );

            Ok(OperationResponse {
                completed: report.completed(),
                message: format!(
                    "Copied files: {}\nCreated directories: {}\nStatus: {:?}",
                    report.successful_files(),
                    report.created_directories.len(),
                    report.stop,
                ),
            })
        }

        (Action::Move | Action::Rename, false) => {
            let decision =
                moving::plan_move(&source, &destination, operations::ConflictPolicy::Reject)?;

            let moving::MoveDecision::Planned(plan) = decision else {
                return Err(invalid("Move was skipped"));
            };

            let result = tracked::tracked_move(&journal, &plan)?;

            let completed = matches!(&result.result, Ok(moving::MoveOutcome::Moved(_)));

            Ok(tracked_response(result, completed))
        }

        (Action::Move | Action::Rename, true) => {
            let plan = directory_move::plan_directory_move(&source, &destination)?;

            let result = directory_move::execute_directory_move(&journal, &plan)?;

            Ok(tracked_response(result, true))
        }
    }
}

fn parse_copy_policy(value: &str, backup: Option<&str>) -> Result<CopyConflictPolicy, String> {
    match (value, backup) {
        ("reject", None) => Ok(CopyConflictPolicy::Reject),
        ("skip", None) => Ok(CopyConflictPolicy::Skip),
        ("rename", None) => Ok(CopyConflictPolicy::Rename),

        ("overwrite", Some(path)) if !path.trim().is_empty() => Ok(CopyConflictPolicy::Overwrite {
            backup: PathBuf::from(path),
        }),

        _ => Err("Invalid copy conflict policy or backup path".into()),
    }
}

fn source_identity(path: &Path) -> io::Result<String> {
    if !path.is_absolute() {
        return Err(invalid("Absolute source path required"));
    }

    let metadata = fs::symlink_metadata(path)?;

    if super::explorer::is_link(&metadata) {
        return Err(invalid("Unsupported source link"));
    }

    let identity = if metadata.is_file() {
        fileonaut::core::identity::file_identity(path)?
    } else if metadata.is_dir() {
        directory_move::directory_identity(path)?
    } else {
        return Err(invalid("Unsupported source type"));
    };

    Ok(format!("{identity:?}"))
}

fn verify_source(path: &Path, expected: &str) -> io::Result<()> {
    if source_identity(path)? != expected {
        return Err(invalid("Source changed after queueing. Select it again."));
    }

    Ok(())
}

#[tauri::command]
pub async fn capture_source_identity(source: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        source_identity(Path::new(&source)).map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationRequest {
    job_id: String,
    action: Action,
    source: String,
    expected_identity: String,
    destination: String,
    policy: String,
    backup: Option<String>,
    #[serde(default)]
    resumable: bool,
}

#[tauri::command]
pub async fn execute_file_operation(
    app: tauri::AppHandle,
    request: OperationRequest,
) -> Result<OperationResponse, String> {
    let OperationRequest {
        job_id,
        action,
        source,
        expected_identity,
        destination,
        policy,
        backup,
        resumable,
    } = request;

    let app_root = app
        .path()
        .app_local_data_dir()
        .map_err(|error| error.to_string())?;
    let journal_path = app_root.join("journal");

    let policy = parse_copy_policy(&policy, backup.as_deref())?;

    let job = super::progress::register(
        job_id,
        matches!(action, Action::Copy)
            && (resumable || !matches!(&policy, CopyConflictPolicy::Overwrite { .. })),
    )?;

    tauri::async_runtime::spawn_blocking(move || {
        let _guard = OPERATION_LOCK
            .lock()
            .map_err(|_| "Operation lock unavailable".to_owned())?;

        for path in [Path::new(&source), Path::new(&destination)] {
            crate::protected_data::protect(&app_root, path).map_err(|error| error.to_string())?;
        }
        if let CopyConflictPolicy::Overwrite { backup } = &policy {
            crate::protected_data::protect(&app_root, backup).map_err(|error| error.to_string())?;
        }
        let _process_guard = super::process_lock::acquire(&journal_path)?;

        verify_source(Path::new(&source), &expected_identity).map_err(|error| error.to_string())?;

        if resumable
            && matches!(action, Action::Copy)
            && matches!(
                &policy,
                CopyConflictPolicy::Reject | CopyConflictPolicy::Overwrite { .. }
            )
        {
            return resume::transfer(
                &app_root,
                Path::new(&source),
                Path::new(&destination),
                &job.control,
                match &policy {
                    CopyConflictPolicy::Overwrite { backup } => Some(backup.as_path()),
                    _ => None,
                },
            )
            .map_err(|e| match e.kind() {
                io::ErrorKind::StorageFull => "Disk full. Free space and resume.".to_owned(),
                io::ErrorKind::PermissionDenied | io::ErrorKind::WouldBlock => {
                    format!("File unavailable: {e}")
                }
                _ => e.to_string(),
            });
        }
        perform_with_policy(
            &journal_path,
            action,
            Path::new(&source),
            Path::new(&destination),
            &job.control,
            &policy,
        )
        .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(test)]
fn perform_controlled(
    journal_path: &Path,
    action: Action,
    source: &Path,
    destination: &Path,
    control: &super::progress::Control,
) -> io::Result<OperationResponse> {
    perform_with_policy(
        journal_path,
        action,
        source,
        destination,
        control,
        &CopyConflictPolicy::Reject,
    )
}

#[cfg(test)]
fn perform(
    journal_path: &Path,
    action: Action,
    source: &Path,
    destination: &Path,
) -> io::Result<OperationResponse> {
    let control = super::progress::Control::new("test".into(), matches!(action, Action::Copy));

    perform_controlled(journal_path, action, source, destination, &control)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn rejects_alternate_data_stream_paths() {
        let temp = tempfile::tempdir().unwrap();
        assert!(resolve_future_path(&temp.path().join("file.txt:stream")).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn rejects_ambiguous_windows_suffixes() {
        let temp = tempfile::tempdir().unwrap();
        for name in ["future.", "future "] {
            assert!(resolve_future_path(&temp.path().join(name)).is_err());
        }
        assert!(resolve_future_path(&temp.path().join("future.txt")).is_ok());
    }

    #[test]
    fn copies_file_and_records_operation() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("source.txt");
        let target = fixture.path().join("target.txt");
        let history = fixture.path().join("history");

        fs::write(&source, b"abc").unwrap();

        let result = perform(&history, Action::Copy, &source, &target).unwrap();

        assert!(result.completed);
        assert_eq!(fs::read(target).unwrap(), b"abc");
        assert!(source.exists());

        assert_eq!(Journal::open(history).unwrap().entries().unwrap().len(), 1);
    }

    #[test]
    fn moves_file() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("source.txt");
        let target = fixture.path().join("target.txt");

        fs::write(&source, b"abc").unwrap();

        let result = perform(
            &fixture.path().join("history"),
            Action::Move,
            &source,
            &target,
        )
        .unwrap();

        assert!(result.completed);
        assert!(!source.exists());
        assert_eq!(fs::read(target).unwrap(), b"abc");
    }

    #[test]
    fn renames_file() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("old.txt");
        let target = fixture.path().join("new.txt");

        fs::write(&source, b"abc").unwrap();

        let result = perform(
            &fixture.path().join("history"),
            Action::Rename,
            &source,
            &target,
        )
        .unwrap();

        assert!(result.completed);
        assert!(!source.exists());
        assert_eq!(fs::read(target).unwrap(), b"abc");
    }

    #[test]
    fn rejects_existing_destination() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("source.txt");
        let target = fixture.path().join("target.txt");

        fs::write(&source, b"new").unwrap();
        fs::write(&target, b"old").unwrap();

        assert!(
            perform(
                &fixture.path().join("history"),
                Action::Copy,
                &source,
                &target,
            )
            .is_err()
        );

        assert_eq!(fs::read(target).unwrap(), b"old");
        assert_eq!(fs::read(source).unwrap(), b"new");
    }

    #[test]
    fn copies_directory_tree() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("source");
        let target = fixture.path().join("target");

        fs::create_dir_all(source.join("nested")).unwrap();
        fs::write(source.join("nested/a.txt"), b"abc").unwrap();

        let result = perform(
            &fixture.path().join("history"),
            Action::Copy,
            &source,
            &target,
        )
        .unwrap();

        assert!(result.completed);

        assert_eq!(fs::read(target.join("nested/a.txt")).unwrap(), b"abc");
    }

    #[test]
    fn moves_directory_tree() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("source");
        let target = fixture.path().join("target");

        fs::create_dir(&source).unwrap();
        fs::write(source.join("a.txt"), b"abc").unwrap();

        let result = perform(
            &fixture.path().join("history"),
            Action::Move,
            &source,
            &target,
        )
        .unwrap();

        assert!(result.completed);
        assert!(!source.exists());

        assert_eq!(fs::read(target.join("a.txt")).unwrap(), b"abc");
    }

    #[test]
    fn protects_journal_directory() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("source");
        let target = fixture.path().join("target");
        let history = source.join("history");

        fs::create_dir(&source).unwrap();

        assert!(perform(&history, Action::Move, &source, &target,).is_err());

        assert!(source.exists());
        assert!(!target.exists());
        assert!(!history.exists());
    }

    #[test]
    fn rename_cannot_change_parent_directory() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("source.txt");
        let folder = fixture.path().join("other");

        fs::create_dir(&folder).unwrap();
        fs::write(&source, b"abc").unwrap();

        assert!(
            perform(
                &fixture.path().join("history"),
                Action::Rename,
                &source,
                &folder.join("renamed.txt"),
            )
            .is_err()
        );

        assert!(source.exists());
    }

    #[test]
    fn reports_completed_copy_progress() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("source.txt");
        let target = fixture.path().join("target.txt");

        fs::write(&source, b"hello").unwrap();

        let control = super::super::progress::Control::new("copy-progress".into(), true);

        let result = perform_controlled(
            &fixture.path().join("history"),
            Action::Copy,
            &source,
            &target,
            &control,
        )
        .unwrap();

        assert!(result.completed);

        let progress = control.snapshot().unwrap();

        assert_eq!(progress.percentage, 100.0);
        assert_eq!(progress.transferred_bytes, 5.0);
        assert_eq!(progress.completed_files, 1);
        assert_eq!(progress.total_files, 1);
    }

    #[test]
    fn cancelled_operation_preserves_source() {
        use std::sync::atomic::Ordering;

        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("source.txt");
        let target = fixture.path().join("target.txt");
        let history = fixture.path().join("history");

        fs::write(&source, b"abc").unwrap();

        let control = super::super::progress::Control::new("cancel-copy".into(), true);

        control.cancel.store(true, Ordering::Relaxed);

        assert!(perform_controlled(&history, Action::Copy, &source, &target, &control,).is_err());

        assert_eq!(fs::read(source).unwrap(), b"abc");
        assert!(!target.exists());
        assert!(!history.exists());
    }

    #[test]
    fn reports_aggregate_directory_copy_progress() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("source");
        let target = fixture.path().join("target");

        fs::create_dir(&source).unwrap();
        fs::write(source.join("a.txt"), b"abc").unwrap();
        fs::write(source.join("b.txt"), b"hello").unwrap();

        let control = super::super::progress::Control::new("directory-progress".into(), true);

        let result = perform_controlled(
            &fixture.path().join("history"),
            Action::Copy,
            &source,
            &target,
            &control,
        )
        .unwrap();

        assert!(result.completed);

        let progress = control.snapshot().unwrap();

        assert_eq!(progress.transferred_bytes, 8.0);
        assert_eq!(progress.total_bytes, 8.0);
        assert_eq!(progress.completed_files, 2);
        assert_eq!(progress.percentage, 100.0);
    }

    fn run_policy_test(
        root: &Path,
        source: &Path,
        target: &Path,
        policy: CopyConflictPolicy,
    ) -> io::Result<OperationResponse> {
        let control = super::super::progress::Control::new("policy-test".into(), true);

        perform_with_policy(root, Action::Copy, source, target, &control, &policy)
    }

    #[test]
    fn skips_existing_destination() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("source.txt");
        let target = fixture.path().join("target.txt");

        fs::write(&source, b"new").unwrap();
        fs::write(&target, b"old").unwrap();

        let result = run_policy_test(
            &fixture.path().join("history"),
            &source,
            &target,
            CopyConflictPolicy::Skip,
        )
        .unwrap();

        assert!(result.completed);
        assert!(result.message.contains("Skipped"));
        assert_eq!(fs::read(source).unwrap(), b"new");
        assert_eq!(fs::read(target).unwrap(), b"old");
    }

    #[test]
    fn renames_conflicting_copy() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("source.txt");
        let target = fixture.path().join("target.txt");

        fs::write(&source, b"new").unwrap();
        fs::write(&target, b"old").unwrap();

        let result = run_policy_test(
            &fixture.path().join("history"),
            &source,
            &target,
            CopyConflictPolicy::Rename,
        )
        .unwrap();

        assert!(result.completed);
        assert_eq!(fs::read(target).unwrap(), b"old");

        assert_eq!(
            fs::read(fixture.path().join("target (1).txt")).unwrap(),
            b"new"
        );
    }

    #[test]
    fn overwrite_retains_original_backup() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("source.txt");
        let target = fixture.path().join("target.txt");
        let backup = fixture.path().join("backup.txt");

        fs::write(&source, b"new").unwrap();
        fs::write(&target, b"old").unwrap();

        let result = run_policy_test(
            &fixture.path().join("history"),
            &source,
            &target,
            CopyConflictPolicy::Overwrite {
                backup: backup.clone(),
            },
        )
        .unwrap();

        assert!(result.completed);
        assert_eq!(fs::read(source).unwrap(), b"new");
        assert_eq!(fs::read(target).unwrap(), b"new");
        assert_eq!(fs::read(backup).unwrap(), b"old");
    }

    #[test]
    fn rejects_backup_inside_journal() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("history");
        let source = fixture.path().join("source.txt");
        let target = fixture.path().join("target.txt");

        fs::create_dir(&root).unwrap();
        fs::write(&source, b"new").unwrap();
        fs::write(&target, b"old").unwrap();

        let result = run_policy_test(
            &root,
            &source,
            &target,
            CopyConflictPolicy::Overwrite {
                backup: root.join("backup.txt"),
            },
        );

        assert!(result.is_err());
        assert_eq!(fs::read(target).unwrap(), b"old");
    }

    #[test]
    fn rejects_advanced_policy_for_directory_copy() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("source");
        let target = fixture.path().join("target");

        fs::create_dir(&source).unwrap();

        assert!(
            run_policy_test(
                &fixture.path().join("history"),
                &source,
                &target,
                CopyConflictPolicy::Rename,
            )
            .is_err()
        );

        assert!(!target.exists());
    }

    #[test]
    fn validates_copy_policy_arguments() {
        assert!(parse_copy_policy("unknown", None).is_err());
        assert!(parse_copy_policy("overwrite", None).is_err());
        assert!(parse_copy_policy("overwrite", Some("")).is_err());
        assert!(parse_copy_policy("reject", Some("backup")).is_err());

        assert_eq!(
            parse_copy_policy("reject", None).unwrap(),
            CopyConflictPolicy::Reject
        );
    }
}

#[cfg(test)]
mod queue_identity_tests {
    use super::*;

    #[test]
    fn accepts_unchanged_source() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("source.txt");

        fs::write(&source, b"abc").unwrap();

        let identity = source_identity(&source).unwrap();

        assert!(verify_source(&source, &identity).is_ok());
    }

    #[test]
    fn rejects_replaced_file() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("source.txt");
        let original = fixture.path().join("original.txt");

        fs::write(&source, b"abc").unwrap();

        let identity = source_identity(&source).unwrap();

        fs::rename(&source, &original).unwrap();
        fs::write(&source, b"xyz").unwrap();

        assert!(verify_source(&source, &identity).is_err());
        assert_eq!(fs::read(&source).unwrap(), b"xyz");
    }

    #[test]
    fn rejects_replaced_directory() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("source");
        let original = fixture.path().join("original");

        fs::create_dir(&source).unwrap();

        let identity = source_identity(&source).unwrap();

        fs::rename(&source, &original).unwrap();
        fs::create_dir(&source).unwrap();

        assert!(verify_source(&source, &identity).is_err());
        assert!(original.exists());
    }
}

#[cfg(test)]
mod protected_data_tests {
    use super::*;

    #[test]
    fn ordinary_move_cannot_remove_quarantined_file() {
        let temp = tempfile::tempdir().unwrap();
        let journal = temp.path().join("journal");
        let vault = temp.path().join("cleanup-recovery");
        fs::create_dir(&vault).unwrap();
        let source = vault.join("payload");
        fs::write(&source, b"kept").unwrap();
        let target = temp.path().join("target");
        assert!(perform(&journal, Action::Move, &source, &target).is_err());
        assert_eq!(fs::read(&source).unwrap(), b"kept");
        assert!(!target.exists());
    }

    #[test]
    fn ordinary_copy_cannot_write_into_vault() {
        let temp = tempfile::tempdir().unwrap();
        let journal = temp.path().join("journal");
        let vault = temp.path().join("cleanup-recovery");
        fs::create_dir(&vault).unwrap();
        let source = temp.path().join("source");
        fs::write(&source, b"data").unwrap();
        assert!(perform(&journal, Action::Copy, &source, &vault.join("payload")).is_err());
        assert!(!vault.join("payload").exists());
    }

    #[test]
    fn overwrite_backup_cannot_target_passport_sidecar() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        let target = temp.path().join("target");
        let backup = temp.path().join("storage-passports.sqlite3-wal");
        fs::write(&source, b"new").unwrap();
        fs::write(&target, b"old").unwrap();
        let control = crate::progress::Control::new("protected-backup".into(), true);
        assert!(
            perform_with_policy(
                &temp.path().join("journal"),
                Action::Copy,
                &source,
                &target,
                &control,
                &CopyConflictPolicy::Overwrite {
                    backup: backup.clone()
                }
            )
            .is_err()
        );
        assert_eq!(fs::read(&target).unwrap(), b"old");
        assert!(!backup.exists());
    }
}
