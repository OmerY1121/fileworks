use super::error_text;
use crate::storage::validate_directory;
use fileonaut::core::journal::{Journal, JournalEntry, OperationKind, OperationOutcome};
use fileonaut::core::storage::{CLEANUP_MESSAGE, restore_cleanup_move};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tauri::Manager;

const MAX_RECOVERY_PAGE: usize = 256;

fn is_cleanup_entry(entry: &JournalEntry) -> bool {
    entry.start.kind == OperationKind::Move
        && entry.finish.as_ref().is_some_and(|finish| {
            finish.outcome == OperationOutcome::Completed
                && finish.message.as_deref() == Some(CLEANUP_MESSAGE)
        })
}

fn existing_directory(path: &Path) -> Result<Option<PathBuf>, String> {
    if !path.is_absolute() {
        return Err("Absolute recovery directory required".into());
    }

    match fs::symlink_metadata(path) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(None);
        }
        Err(error) => return Err(error_text(error)),
    }

    validate_directory(path)?;

    let canonical = fs::canonicalize(path).map_err(error_text)?;

    validate_directory(&canonical)?;

    Ok(Some(canonical))
}

fn check_candidate(
    entry: &JournalEntry,
    app_root: &Path,
    vault: Option<&Path>,
) -> Result<(), &'static str> {
    if !is_cleanup_entry(entry) {
        return Err("not-cleanup");
    }

    if entry.start.fingerprint.is_none() {
        return Err("missing-fingerprint");
    }

    let vault = vault.ok_or("recovery-missing")?;

    let destination = entry.start.destination.as_deref().ok_or("unsafe-path")?;

    let batch = destination.parent().ok_or("unsafe-path")?;

    if batch.parent() != Some(vault)
        || !batch
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("cleanup-"))
    {
        return Err("unsafe-path");
    }

    validate_directory(batch).map_err(|_| "recovery-unavailable")?;

    let canonical_batch = fs::canonicalize(batch).map_err(|_| "recovery-unavailable")?;

    if canonical_batch.parent() != Some(vault) {
        return Err("unsafe-path");
    }

    match fs::symlink_metadata(destination) {
        Ok(metadata) => {
            if !metadata.is_file() || crate::explorer::is_link(&metadata) {
                return Err("unsafe-path");
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err("recovery-missing");
        }
        Err(_) => return Err("recovery-unavailable"),
    }

    let source = &entry.start.source;

    let parent = source.parent().ok_or("unsafe-path")?;
    let name = source.file_name().ok_or("unsafe-path")?;

    validate_directory(parent).map_err(|_| "original-parent-unavailable")?;

    let canonical_parent = fs::canonicalize(parent).map_err(|_| "original-parent-unavailable")?;

    let original = canonical_parent.join(name);

    if original.starts_with(app_root) {
        return Err("protected-application-data");
    }

    match fs::symlink_metadata(source) {
        Ok(_) => Err("original-occupied"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("original-unavailable"),
    }
}

fn inventory_page(app_root: &Path, offset: usize, limit: usize) -> Result<Value, String> {
    if limit == 0 || limit > MAX_RECOVERY_PAGE {
        return Err("Invalid recovery page size".into());
    }

    let empty = || {
        json!({
            "offset": offset,
            "total": 0,
            "next_offset": null,
            "items": [],
        })
    };

    let Some(root) = existing_directory(app_root)? else {
        return Ok(empty());
    };

    let Some(journal_root) = existing_directory(&root.join("journal"))? else {
        return Ok(empty());
    };

    let vault = existing_directory(&root.join("cleanup-recovery"))?;

    let journal = Journal::open(journal_root).map_err(error_text)?;

    let mut entries = journal.entries().map_err(error_text)?;

    entries.retain(is_cleanup_entry);

    entries.sort_unstable_by(|a, b| {
        b.start
            .started_at
            .cmp(&a.start.started_at)
            .then_with(|| b.start.id.cmp(&a.start.id))
    });

    let total = entries.len();

    let items: Vec<_> = entries
        .iter()
        .skip(offset)
        .take(limit)
        .map(|entry| {
            let status = match check_candidate(entry, &root, vault.as_deref()) {
                Ok(()) => "candidate",
                Err(reason) => reason,
            };

            json!({
                "operation_id": entry.start.id,
                "original_path": entry.start.source.to_string_lossy(),
                "recovery_path": entry.start.destination.as_ref()
                    .map(|path| path.to_string_lossy()),
                "logical_bytes": entry.start.bytes.to_string(),
                "started_at": entry.start.started_at,
                "status": status,
                "integrity_verified": false,
            })
        })
        .collect();

    let end = offset.saturating_add(items.len());

    Ok(json!({
        "offset": offset,
        "total": total,
        "next_offset": (end < total).then_some(end),
        "items": items,
    }))
}

fn restore_at(app_root: &Path, operation_id: &str, confirmed: bool) -> Result<Value, String> {
    if !confirmed {
        return Err("Explicit recovery confirmation required".into());
    }

    let root = existing_directory(app_root)?.ok_or("Application data unavailable")?;

    let journal_root = existing_directory(&root.join("journal"))?.ok_or("Journal unavailable")?;

    let vault =
        existing_directory(&root.join("cleanup-recovery"))?.ok_or("Recovery vault unavailable")?;

    let journal = Journal::open(journal_root).map_err(error_text)?;

    let entry = journal.get(operation_id).map_err(error_text)?;

    check_candidate(&entry, &root, Some(&vault)).map_err(|reason| reason.to_owned())?;

    // Core owns the cross-process operation lock and
    // repeats the security checks before performing the move.
    let operation = restore_cleanup_move(&journal, operation_id, &vault).map_err(error_text)?;

    let succeeded = operation.succeeded();
    let recorded = operation.recorded();

    let operation_error = operation.result.err().map(error_text);

    let journal_error = operation.journal_error.map(error_text);

    Ok(json!({
        "completed": succeeded && recorded,
        "operation_succeeded": succeeded,
        "journal_recorded": recorded,
        "original_operation_id": operation_id,
        "operation_id": operation.operation_id,
        "error": operation_error,
        "journal_error": journal_error,
    }))
}

#[tauri::command]
pub async fn storage_cleanup_recovery_page(
    app: tauri::AppHandle,
    offset: usize,
    limit: usize,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = crate::file_ops::OPERATION_LOCK
            .try_lock()
            .map_err(|_| "Operation engine is busy".to_owned())?;

        let root = app.path().app_local_data_dir().map_err(error_text)?;

        inventory_page(&root, offset, limit)
    })
    .await
    .map_err(error_text)?
}

#[tauri::command]
pub async fn storage_restore_cleanup_move(
    app: tauri::AppHandle,
    operation_id: String,
    confirmed: bool,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _lease = crate::storage::coordination::directory(true)?;
        let _guard = crate::file_ops::OPERATION_LOCK
            .try_lock()
            .map_err(|_| "Operation engine is busy".to_owned())?;

        let root = app.path().app_local_data_dir().map_err(error_text)?;

        if !confirmed {
            return Err("Explicit recovery confirmation required".into());
        }
        let result = restore_at(&root, &operation_id, confirmed);
        crate::storage::finish_storage_mutation(result)
    })
    .await
    .map_err(error_text)?
}

#[cfg(test)]
mod tests {
    use super::super::{execute_plan, tests::fixture_plan};
    use super::*;
    use crate::storage::ScanCancellation;

    fn quarantined(root: &Path) -> (PathBuf, JournalEntry) {
        let plan = fixture_plan(root);
        let app_root = root.join("app-data");

        let response = execute_plan(&app_root, &plan, &ScanCancellation::new(), || Ok(())).unwrap();

        assert_eq!(response["status"], "completed");

        let id = response["items"][0]["operation_id"].as_str().unwrap();

        let journal = Journal::open(app_root.join("journal")).unwrap();
        let entry = journal.get(id).unwrap();

        (app_root, entry)
    }

    #[test]
    fn empty_inventory_does_not_create_directories() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("app-data");

        let page = inventory_page(&root, 0, 20).unwrap();

        assert_eq!(page["total"], 0);
        assert!(!root.exists());
    }

    #[test]
    fn ordinary_move_is_not_listed_as_cleanup() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("app-data");

        let journal = Journal::open(root.join("journal")).unwrap();

        let id = journal
            .begin(
                OperationKind::Move,
                &fixture.path().join("source"),
                Some(&fixture.path().join("target")),
                3,
            )
            .unwrap();

        journal
            .finish(&id, OperationOutcome::Completed, None, None)
            .unwrap();

        assert_eq!(inventory_page(&root, 0, 20).unwrap()["total"], 0);
    }

    #[test]
    fn recovery_inventory_is_paginated_and_advisory() {
        let fixture = tempfile::tempdir().unwrap();
        let (root, entry) = quarantined(fixture.path());

        let page = inventory_page(&root, 0, 1).unwrap();

        assert_eq!(page["total"], 1);
        assert_eq!(page["items"][0]["operation_id"], entry.start.id);
        assert_eq!(page["items"][0]["status"], "candidate");
        assert_eq!(page["items"][0]["integrity_verified"], false);
        assert!(page["next_offset"].is_null());

        let next = inventory_page(&root, 1, 1).unwrap();

        assert_eq!(next["items"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn recovery_restores_original_and_rejects_repeat() {
        let fixture = tempfile::tempdir().unwrap();
        let (root, entry) = quarantined(fixture.path());

        let original = &entry.start.source;
        let destination = entry.start.destination.as_ref().unwrap();
        let expected = fs::read(destination).unwrap();

        let response = restore_at(&root, &entry.start.id, true).unwrap();

        assert_eq!(response["completed"], true);
        assert_eq!(response["journal_recorded"], true);
        assert_eq!(fs::read(original).unwrap(), expected);
        assert!(!destination.exists());

        let journal = Journal::open(root.join("journal")).unwrap();

        let restore_id = response["operation_id"].as_str().unwrap();

        assert!(journal.get(restore_id).unwrap().finish.is_some());
        assert!(restore_at(&root, &entry.start.id, true).is_err());
    }

    #[test]
    fn recovery_never_overwrites_existing_original() {
        let fixture = tempfile::tempdir().unwrap();
        let (root, entry) = quarantined(fixture.path());

        let original = &entry.start.source;
        let destination = entry.start.destination.as_ref().unwrap();

        fs::write(original, b"new independent file").unwrap();

        assert!(restore_at(&root, &entry.start.id, true).is_err());

        assert_eq!(fs::read(original).unwrap(), b"new independent file");
        assert!(destination.is_file());

        let page = inventory_page(&root, 0, 20).unwrap();

        assert_eq!(page["items"][0]["status"], "original-occupied");
    }

    #[test]
    fn modified_recovery_payload_is_rejected() {
        let fixture = tempfile::tempdir().unwrap();
        let (root, entry) = quarantined(fixture.path());

        let destination = entry.start.destination.as_ref().unwrap();

        // Preserve the original size while changing the content.
        let size = fs::read(destination).unwrap().len();

        fs::write(destination, vec![0xa5; size]).unwrap();

        if let Ok(response) = restore_at(&root, &entry.start.id, true) {
            assert_eq!(response["completed"], false);
        }

        assert!(!entry.start.source.exists());
        assert!(destination.is_file());
    }

    #[test]
    fn missing_vault_is_reported_without_recreating_it() {
        let fixture = tempfile::tempdir().unwrap();
        let (root, entry) = quarantined(fixture.path());

        let vault = root.join("cleanup-recovery");

        fs::rename(&vault, root.join("relocated-vault")).unwrap();

        let page = inventory_page(&root, 0, 20).unwrap();

        assert_eq!(page["items"][0]["status"], "recovery-missing");
        assert!(restore_at(&root, &entry.start.id, true).is_err());
        assert!(!vault.exists());
    }

    #[test]
    fn recovery_requires_confirmation() {
        let fixture = tempfile::tempdir().unwrap();
        let (root, entry) = quarantined(fixture.path());

        assert!(restore_at(&root, &entry.start.id, false).is_err());
        assert!(!entry.start.source.exists());
        assert!(entry.start.destination.as_ref().unwrap().is_file());
    }

    #[test]
    fn unavailable_original_parent_blocks_recovery() {
        let fixture = tempfile::tempdir().unwrap();
        let (root, entry) = quarantined(fixture.path());

        fs::rename(
            entry.start.source.parent().unwrap(),
            fixture.path().join("relocated-data"),
        )
        .unwrap();

        assert!(restore_at(&root, &entry.start.id, true).is_err());
        assert!(!entry.start.source.exists());
        assert!(entry.start.destination.as_ref().unwrap().is_file());
    }

    #[test]
    fn recovery_path_outside_vault_is_rejected() {
        let fixture = tempfile::tempdir().unwrap();
        let (root, mut entry) = quarantined(fixture.path());

        let root = fs::canonicalize(root).unwrap();
        let vault = fs::canonicalize(root.join("cleanup-recovery")).unwrap();

        entry.start.destination = Some(fixture.path().join("outside.bin"));

        assert_eq!(
            check_candidate(&entry, &root, Some(&vault)),
            Err("unsafe-path")
        );
    }

    #[test]
    fn recovery_page_limits_are_enforced() {
        let fixture = tempfile::tempdir().unwrap();

        assert!(inventory_page(fixture.path(), 0, 0).is_err());

        assert!(inventory_page(fixture.path(), 0, MAX_RECOVERY_PAGE + 1,).is_err());
    }
}
