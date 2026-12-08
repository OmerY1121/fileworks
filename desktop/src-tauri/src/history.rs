use fileworks::core::storage::CLEANUP_MESSAGE;
use fileworks::core::{
    journal::{Journal, JournalEntry, OperationKind, OperationOutcome},
    move_finalize, overwrite_undo, recovery,
    tracked::TrackedOperation,
    undo,
};
use serde::Serialize;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use tauri::Manager;

#[derive(Debug, Serialize)]
pub struct HistoryRow {
    id: String,
    kind: String,
    outcome: String,
    source: String,
    archive_inputs: Vec<String>,
    destination: Option<String>,
    backup: Option<String>,
    started_at: u64,
    message: Option<String>,
    actions: Vec<&'static str>,
}

#[derive(Debug, Serialize)]
pub struct ActionResult {
    completed: bool,
    message: String,
}

fn journal_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_local_data_dir()
        .map(|path| path.join("journal"))
        .map_err(|error| error.to_string())
}

fn existing_journal(path: &Path) -> Result<Option<Journal>, String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if !metadata.is_dir() || super::explorer::is_link(&metadata) {
                return Err("Invalid journal directory".into());
            }

            Journal::open(path)
                .map(Some)
                .map_err(|error| error.to_string())
        }

        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),

        Err(error) => Err(error.to_string()),
    }
}

fn available_actions(entry: &JournalEntry) -> Vec<&'static str> {
    let mut actions = vec!["inspect"];

    if entry.start.kind == OperationKind::Move
        && entry
            .finish
            .as_ref()
            .is_some_and(|finish| finish.message.as_deref() == Some(CLEANUP_MESSAGE))
    {
        return actions;
    }

    if entry.start.kind.is_archive() {
        if entry.unresolved() {
            actions.push("acknowledge-archive");
        }

        return actions;
    }

    if let Some(finish) = &entry.finish {
        match (entry.start.kind, &finish.outcome) {
            (OperationKind::Copy, OperationOutcome::Completed)
                if finish.result_fingerprint.is_some() =>
            {
                actions.push("undo-copy");
            }

            (OperationKind::Move, OperationOutcome::Completed)
                if entry.start.fingerprint.is_some() =>
            {
                actions.push("undo-move");
            }

            (OperationKind::Overwrite, OperationOutcome::Completed)
                if finish.result_fingerprint.is_some() =>
            {
                actions.push("undo-overwrite");
            }

            (OperationKind::Move, OperationOutcome::SourceRetained)
                if finish.result_fingerprint.is_some() =>
            {
                actions.push("finalize-move");
            }

            _ => {}
        }
    }

    actions
}

fn read_history(path: &Path) -> Result<Vec<HistoryRow>, String> {
    let Some(journal) = existing_journal(path)? else {
        return Ok(Vec::new());
    };

    journal
        .entries()
        .map_err(|error| error.to_string())
        .map(|entries| {
            entries
                .into_iter()
                .map(|entry| {
                    let actions = available_actions(&entry);

                    HistoryRow {
                        id: entry.start.id,
                        kind: format!("{:?}", entry.start.kind),
                        outcome: entry
                            .finish
                            .as_ref()
                            .map(|finish| format!("{:?}", finish.outcome))
                            .unwrap_or_else(|| "Unresolved".into()),
                        source: entry.start.source.to_string_lossy().into_owned(),
                        archive_inputs: entry
                            .start
                            .archive_inputs
                            .iter()
                            .map(|path| path.to_string_lossy().into_owned())
                            .collect(),
                        destination: entry
                            .start
                            .destination
                            .map(|path| path.to_string_lossy().into_owned()),
                        backup: entry
                            .start
                            .backup
                            .map(|path| path.to_string_lossy().into_owned()),
                        started_at: entry.start.started_at,
                        message: entry.finish.and_then(|finish| finish.message),
                        actions,
                    }
                })
                .collect()
        })
}

fn protect_history_path(root: &Path, app_root: Option<&Path>, path: &Path) -> Result<(), String> {
    crate::protected_data::protect_reserved(root, path).map_err(|error| error.to_string())?;
    if let Some(app_root) = app_root {
        crate::protected_data::protect(app_root, path).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn tracked_result<T>(operation: TrackedOperation<T>) -> ActionResult {
    let completed = operation.result.is_ok() && operation.recorded();

    let mut message = match operation.result {
        Ok(_) => "Operation completed".to_owned(),
        Err(error) => error.to_string(),
    };

    if let Some(error) = operation.journal_error {
        message.push_str(&format!(
            "\nJournal error: {error}. Inspect files before retrying."
        ));
    }

    message.push_str(&format!("\nOperation ID: {}", operation.operation_id));

    ActionResult { completed, message }
}

#[cfg(test)]
fn apply_action(
    root: &Path,
    id: &str,
    action: &str,
    target: &Path,
) -> Result<ActionResult, String> {
    apply_action_protected(root, None, id, action, target)
}

fn apply_action_protected(
    root: &Path,
    app_root: Option<&Path>,
    id: &str,
    action: &str,
    target: &Path,
) -> Result<ActionResult, String> {
    let journal = existing_journal(root)?.ok_or_else(|| "Journal not found".to_owned())?;

    let entry = journal.get(id).map_err(|error| error.to_string())?;

    if !available_actions(&entry).contains(&action) {
        return Err("Action unavailable for this operation".into());
    }

    if action == "inspect" {
        let message = if entry.unresolved() && entry.start.kind.is_archive() {
            let report = recovery::inspect_archive_unresolved(&journal, id)
                .map_err(|error| error.to_string())?;

            format!(
                "Archive operation outcome is unconfirmed.\n\
                 Path inspection does not verify content integrity.\n\
                 No files were modified.\n\n{report:#?}"
            )
        } else if entry.start.kind == OperationKind::Overwrite {
            format!(
                "{:#?}",
                overwrite_undo::inspect_overwrite(&journal, id)
                    .map_err(|error| error.to_string())?
            )
        } else if entry.unresolved()
            && matches!(
                entry.start.kind,
                OperationKind::Copy | OperationKind::Move | OperationKind::Rename
            )
        {
            format!(
                "{:#?}",
                recovery::inspect_unresolved(&journal, id).map_err(|error| error.to_string())?
            )
        } else {
            format!("{entry:#?}")
        };

        return Ok(ActionResult {
            completed: true,
            message,
        });
    }

    if action == "acknowledge-archive" {
        recovery::acknowledge_archive(&journal, id).map_err(|error| error.to_string())?;

        return Ok(ActionResult {
            completed: true,
            message: "Record acknowledged. Original operation outcome remains unconfirmed. No user files were modified.".into(),
        });
    }

    protect_history_path(root, app_root, &entry.start.source)?;

    if let Some(path) = &entry.start.destination {
        protect_history_path(root, app_root, path)?;
    }

    if let Some(path) = &entry.start.backup {
        protect_history_path(root, app_root, path)?;
    }

    if action != "undo-move" {
        protect_history_path(root, app_root, target)?;
    }

    match action {
        "undo-copy" => {
            let plan =
                undo::plan_undo_copy(&journal, id, target).map_err(|error| error.to_string())?;

            let result =
                undo::execute_undo_copy(&journal, &plan).map_err(|error| error.to_string())?;

            Ok(tracked_result(result))
        }

        "undo-move" => {
            let plan = undo::plan_undo_move(&journal, id).map_err(|error| error.to_string())?;

            let result =
                undo::execute_undo_move(&journal, &plan).map_err(|error| error.to_string())?;

            Ok(tracked_result(result))
        }

        "undo-overwrite" => {
            let plan = overwrite_undo::plan_undo_overwrite(&journal, id, target)
                .map_err(|error| error.to_string())?;

            let report = overwrite_undo::execute_undo_overwrite(&journal, &plan)
                .map_err(|error| error.to_string())?;

            Ok(ActionResult {
                completed: report.succeeded() && report.recorded(),
                message: format!("{report:#?}"),
            })
        }

        "finalize-move" => {
            let plan = move_finalize::plan_move_finalization(&journal, id, target)
                .map_err(|error| error.to_string())?;

            let result = move_finalize::execute_move_finalization(&journal, &plan)
                .map_err(|error| error.to_string())?;

            Ok(tracked_result(result))
        }

        _ => Err("Unknown recovery action".into()),
    }
}

#[tauri::command]
pub async fn list_operation_history(app: tauri::AppHandle) -> Result<Vec<HistoryRow>, String> {
    let root = journal_path(&app)?;

    tauri::async_runtime::spawn_blocking(move || read_history(&root))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn run_history_action(
    app: tauri::AppHandle,
    id: String,
    action: String,
    target: String,
) -> Result<ActionResult, String> {
    let root = journal_path(&app)?;

    tauri::async_runtime::spawn_blocking(move || {
        let _guard = super::file_ops::OPERATION_LOCK
            .try_lock()
            .map_err(|_| "Operation engine is busy. Try again later.".to_owned())?;

        let _process_guard = super::process_lock::acquire(&root)?;

        let app_root = root.parent().ok_or("Invalid application data directory")?;
        apply_action_protected(&root, Some(app_root), &id, &action, Path::new(&target))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use fileworks::core::{
        moving::{MoveDecision, plan_move},
        operations::{ConflictPolicy, plan_copy},
        tracked::{tracked_copy, tracked_move},
    };

    #[test]
    fn empty_history_does_not_create_journal() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("history");

        assert!(read_history(&root).unwrap().is_empty());
        assert!(!root.exists());
    }

    #[test]
    fn displays_completed_copy() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("history");
        let source = fixture.path().join("source.txt");
        let target = fixture.path().join("copy.txt");

        fs::write(&source, b"abc").unwrap();

        let journal = Journal::open(&root).unwrap();
        let plan = plan_copy(&source, &target).unwrap();
        let operation = tracked_copy(&journal, &plan).unwrap();

        assert!(operation.succeeded());
        assert!(operation.recorded());

        let entries = read_history(&root).unwrap();

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].outcome, "Completed");
        assert!(entries[0].actions.contains(&"undo-copy"));
    }

    #[test]
    fn inspects_unresolved_move_without_modification() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("history");
        let source = fixture.path().join("source.txt");
        let target = fixture.path().join("target.txt");

        fs::write(&source, b"abc").unwrap();

        let journal = Journal::open(&root).unwrap();

        let id = journal
            .begin(OperationKind::Move, &source, Some(&target), 3)
            .unwrap();

        let report = apply_action(&root, &id, "inspect", Path::new("")).unwrap();

        assert!(report.completed);
        assert!(report.message.contains("SourceOnly"));
        assert!(source.exists());
        assert!(!target.exists());
        assert!(journal.get(&id).unwrap().unresolved());
    }

    #[test]
    fn recovers_completed_copy() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("history");
        let source = fixture.path().join("source.txt");
        let target = fixture.path().join("copy.txt");
        let retained = fixture.path().join("retained.txt");

        fs::write(&source, b"abc").unwrap();

        let journal = Journal::open(&root).unwrap();
        let plan = plan_copy(&source, &target).unwrap();
        let operation = tracked_copy(&journal, &plan).unwrap();

        let report = apply_action(&root, &operation.operation_id, "undo-copy", &retained).unwrap();

        assert!(report.completed);
        assert!(!target.exists());
        assert_eq!(fs::read(source).unwrap(), b"abc");
        assert_eq!(fs::read(retained).unwrap(), b"abc");
    }

    #[test]
    fn restores_moved_file() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("history");
        let source = fixture.path().join("source.txt");
        let target = fixture.path().join("moved.txt");

        fs::write(&source, b"abc").unwrap();

        let journal = Journal::open(&root).unwrap();

        let MoveDecision::Planned(plan) =
            plan_move(&source, &target, ConflictPolicy::Reject).unwrap()
        else {
            panic!("Expected move plan");
        };

        let operation = tracked_move(&journal, &plan).unwrap();

        let report =
            apply_action(&root, &operation.operation_id, "undo-move", Path::new("")).unwrap();

        assert!(report.completed);
        assert_eq!(fs::read(source).unwrap(), b"abc");
        assert!(!target.exists());
    }

    #[test]
    fn refuses_recovery_target_inside_journal() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("history");
        let source = fixture.path().join("source.txt");
        let target = fixture.path().join("copy.txt");

        fs::write(&source, b"abc").unwrap();

        let journal = Journal::open(&root).unwrap();
        let plan = plan_copy(&source, &target).unwrap();
        let operation = tracked_copy(&journal, &plan).unwrap();

        assert!(
            apply_action(
                &root,
                &operation.operation_id,
                "undo-copy",
                &root.join("recovered.txt"),
            )
            .is_err()
        );

        assert!(source.exists());
        assert!(target.exists());
        assert_eq!(journal.entries().unwrap().len(), 1);
    }
}

#[cfg(test)]
mod archive_history_tests {
    use super::*;

    #[test]
    fn displays_archive_history_without_unsafe_undo_actions() {
        let fixture = tempfile::tempdir().unwrap();

        let journal = Journal::open(fixture.path()).unwrap();

        let inputs = vec![
            fixture.path().join("first.txt"),
            fixture.path().join("second.txt"),
        ];

        let destination = fixture.path().join("archive.zip");

        let id = journal
            .begin_archive(OperationKind::ArchiveCreate, &inputs, Some(&destination))
            .unwrap();

        journal
            .finish(
                &id,
                OperationOutcome::Completed,
                None,
                Some("Archive completed".into()),
            )
            .unwrap();

        let rows = read_history(fixture.path()).unwrap();

        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, "ArchiveCreate");
        assert_eq!(rows[0].outcome, "Completed");
        assert_eq!(rows[0].archive_inputs.len(), 2);
        assert_eq!(rows[0].actions, vec!["inspect"]);
    }
}

#[cfg(test)]
mod archive_recovery_tests {
    use super::*;

    #[test]
    fn exposes_safe_actions_for_unresolved_archives() {
        let fixture = tempfile::tempdir().unwrap();

        let journal = Journal::open(fixture.path()).unwrap();

        let id = journal
            .begin_archive(
                OperationKind::ArchiveCreate,
                &[fixture.path().join("source.txt")],
                Some(&fixture.path().join("archive.zip")),
            )
            .unwrap();

        let entry = journal.get(&id).unwrap();

        assert_eq!(
            available_actions(&entry),
            vec!["inspect", "acknowledge-archive"]
        );
    }

    #[test]
    fn inspects_and_acknowledges_archive_records_safely() {
        let fixture = tempfile::tempdir().unwrap();

        let root = fixture.path().join("journal");
        let source = fixture.path().join("source.txt");
        let destination = fixture.path().join("archive.zip");

        fs::write(&source, b"source").unwrap();
        fs::write(&destination, b"unverified").unwrap();

        let journal = Journal::open(&root).unwrap();

        let id = journal
            .begin_archive(
                OperationKind::ArchiveCreate,
                std::slice::from_ref(&source),
                Some(&destination),
            )
            .unwrap();

        let inspection = apply_action(&root, &id, "inspect", Path::new("")).unwrap();

        assert!(inspection.completed);
        assert!(inspection.message.contains("unconfirmed"));

        assert!(inspection.message.contains("completion_verified: false"));

        assert!(journal.get(&id).unwrap().unresolved());

        let acknowledgement =
            apply_action(&root, &id, "acknowledge-archive", Path::new("")).unwrap();

        assert!(acknowledgement.completed);

        let entry = journal.get(&id).unwrap();

        assert_eq!(available_actions(&entry), vec!["inspect"]);

        assert_eq!(entry.finish.unwrap().outcome, OperationOutcome::Unconfirmed);

        assert_eq!(fs::read(source).unwrap(), b"source");

        assert_eq!(fs::read(destination).unwrap(), b"unverified");

        assert!(apply_action(&root, &id, "acknowledge-archive", Path::new(""),).is_err());
    }

    #[test]
    fn rejects_unsafe_archive_undo_actions() {
        let fixture = tempfile::tempdir().unwrap();

        let journal = Journal::open(fixture.path()).unwrap();

        let id = journal
            .begin_archive(
                OperationKind::ArchiveExtract,
                &[fixture.path().join("archive.zip")],
                Some(&fixture.path().join("output")),
            )
            .unwrap();

        for action in ["undo-copy", "undo-move", "undo-overwrite", "finalize-move"] {
            assert!(apply_action(fixture.path(), &id, action, Path::new(""),).is_err());
        }

        assert!(journal.get(&id).unwrap().unresolved());
    }
}

#[cfg(test)]
mod cleanup_history_tests {
    use super::*;
    use fileworks::core::{
        moving::{MoveDecision, plan_move},
        operations::ConflictPolicy,
        tracked::tracked_move,
    };

    #[test]
    fn cleanup_move_cannot_use_generic_history_undo() {
        let fixture = tempfile::tempdir().unwrap();

        let root = fixture.path().join("journal");
        let source = fixture.path().join("original");
        let destination = fixture.path().join("quarantined");

        fs::write(&source, b"protected data").unwrap();

        let journal = Journal::open(&root).unwrap();

        let MoveDecision::Planned(plan) =
            plan_move(&source, &destination, ConflictPolicy::Reject).unwrap()
        else {
            panic!("Expected move plan");
        };

        let operation = tracked_move(&journal, &plan).unwrap();

        assert!(operation.succeeded());
        assert!(operation.recorded());

        let entry = journal.get(&operation.operation_id).unwrap();

        assert!(available_actions(&entry).contains(&"undo-move"));

        let mut finish = entry.finish.unwrap();

        finish.message = Some(CLEANUP_MESSAGE.into());

        fs::write(
            root.join(format!("{}.finished.json", operation.operation_id)),
            serde_json::to_vec(&finish).unwrap(),
        )
        .unwrap();

        let entry = journal.get(&operation.operation_id).unwrap();

        assert_eq!(available_actions(&entry), vec!["inspect"]);

        assert!(apply_action(&root, &operation.operation_id, "undo-move", Path::new(""),).is_err());

        assert!(!source.exists());
        assert_eq!(fs::read(destination).unwrap(), b"protected data");
    }
}

#[cfg(test)]
mod protected_data_tests {
    use super::*;
    use fileworks::core::{operations::plan_copy, tracked::tracked_copy};

    #[test]
    fn generic_history_cannot_move_copy_into_vault() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("journal");
        let source = temp.path().join("source");
        let target = temp.path().join("copy");
        let vault = temp.path().join("cleanup-recovery");
        fs::create_dir(&vault).unwrap();
        fs::write(&source, b"data").unwrap();
        let journal = Journal::open(&root).unwrap();
        let operation = tracked_copy(&journal, &plan_copy(&source, &target).unwrap()).unwrap();
        assert!(
            apply_action(
                &root,
                &operation.operation_id,
                "undo-copy",
                &vault.join("payload")
            )
            .is_err()
        );
        assert!(source.is_file());
        assert!(target.is_file());
        assert!(!vault.join("payload").exists());
    }
}
