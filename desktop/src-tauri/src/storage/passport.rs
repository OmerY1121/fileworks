use super::work::Slot;
use super::{MAX_PAGE_SIZE, ScanCancellation, session, validate_directory};
use fileworks::core::storage::{
    FileFamilyReport, GuardianCandidate, GuardianContent, PassportEvent, PassportRecord,
    PassportStore, assess_last_copy, build_file_family,
};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use tauri::Manager;

const MAX_FAMILY_RECORDS: u32 = 4096;
const MAX_GUARDIAN_FILES: usize = 256;
const MAX_EXPORT_BYTES: usize = 16 * 1024 * 1024;

static PASSPORT_GATE: Slot = Slot::new();

fn error_text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn validate_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err("Invalid file record ID".into());
    }

    Ok(())
}

fn validate_page(limit: u32) -> Result<(), String> {
    if limit == 0 || limit as usize > MAX_PAGE_SIZE {
        return Err("Invalid file record page size".into());
    }

    Ok(())
}

fn open_store(root: &Path) -> Result<PassportStore, String> {
    let mut ancestor = root;

    loop {
        match fs::symlink_metadata(ancestor) {
            Ok(_) => break,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                ancestor = ancestor
                    .parent()
                    .ok_or("Invalid file record storage directory")?;
            }
            Err(error) => return Err(error.to_string()),
        }
    }

    validate_directory(ancestor)?;

    fs::create_dir_all(root).map_err(error_text)?;

    validate_directory(root)?;

    for name in [
        "storage-passports.sqlite3",
        "storage-passports.sqlite3-journal",
        "storage-passports.sqlite3-wal",
        "storage-passports.sqlite3-shm",
    ] {
        match fs::symlink_metadata(root.join(name)) {
            Ok(metadata) => {
                if !metadata.is_file() || super::super::explorer::is_link(&metadata) {
                    return Err("Unsafe file record database path".into());
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
    }

    PassportStore::open(root.join("storage-passports.sqlite3")).map_err(error_text)
}

async fn with_store<T: Send + 'static>(
    app: tauri::AppHandle,
    operation: impl FnOnce(&mut PassportStore) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let permit = PASSPORT_GATE.enter()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _permit = permit;

        let root = app.path().app_local_data_dir().map_err(error_text)?;

        let mut store = open_store(&root)?;

        operation(&mut store)
    })
    .await
    .map_err(error_text)?
}

fn scanned_path(directory_job_id: &str, file_index: usize) -> Result<PathBuf, String> {
    let report = session().report(directory_job_id)?;

    let path = report
        .files
        .get(file_index)
        .ok_or("Invalid scanned file index")?
        .path
        .clone();

    let parent = path.parent().ok_or("Invalid file parent")?;

    validate_directory(parent)?;

    Ok(path)
}

fn event_response(event: &PassportEvent) -> Value {
    let observation = &event.observation;
    let metadata = &observation.metadata;

    json!({
        "sequence": event.sequence,
        "observedAt": event.observed_at.to_string(),
        "initial": event.initial,
        "pathChanged": event.path_changed,
        "contentChanged": event.content_changed,
        "metadataChanged": event.metadata_changed,
        "observation": {
            "displayPath": observation.path_display,
            "blake3": observation.blake3,
            "logicalBytes": metadata.logical_bytes.to_string(),
            "allocatedBytes": metadata.allocated_bytes
                .map(|bytes| bytes.to_string()),
            "category": format!("{:?}", metadata.category),
            "hidden": metadata.hidden,
            "readonly": metadata.readonly,
        }
    })
}

fn record_response(record: &PassportRecord) -> Value {
    json!({
        "id": record.id,
        "associatedSource": record.associated_source,
        "latest": event_response(&record.latest),
        "historicalObservation": true,
    })
}

#[tauri::command]
pub async fn storage_passport_track(
    app: tauri::AppHandle,
    directory_job_id: String,
    file_index: usize,
) -> Result<Value, String> {
    with_store(app, move |store| {
        let _lease = crate::storage::coordination::directory(false)?;
        let path = scanned_path(&directory_job_id, file_index)?;

        let record = store
            .track(path, &ScanCancellation::new())
            .map_err(error_text)?;

        Ok(record_response(&record))
    })
    .await
}

#[tauri::command]
pub async fn storage_passport_get(
    app: tauri::AppHandle,
    passport_id: String,
) -> Result<Value, String> {
    validate_id(&passport_id)?;

    with_store(app, move |store| {
        let record = store.get(&passport_id).map_err(error_text)?;

        Ok(record_response(&record))
    })
    .await
}

#[tauri::command]
pub async fn storage_passport_page(
    app: tauri::AppHandle,
    offset: u32,
    limit: u32,
) -> Result<Vec<Value>, String> {
    validate_page(limit)?;

    with_store(app, move |store| {
        let records = store.list_records(offset, limit).map_err(error_text)?;

        Ok(records.iter().map(record_response).collect())
    })
    .await
}

#[tauri::command]
pub async fn storage_passport_refresh(
    app: tauri::AppHandle,
    passport_id: String,
    directory_job_id: String,
    file_index: usize,
) -> Result<Value, String> {
    validate_id(&passport_id)?;

    with_store(app, move |store| {
        let _lease = crate::storage::coordination::directory(false)?;
        let path = scanned_path(&directory_job_id, file_index)?;

        let record = store
            .refresh(&passport_id, path, &ScanCancellation::new())
            .map_err(error_text)?;

        Ok(record_response(&record))
    })
    .await
}

#[tauri::command]
pub async fn storage_passport_associate(
    app: tauri::AppHandle,
    source_id: String,
    directory_job_id: String,
    file_index: usize,
) -> Result<Value, String> {
    validate_id(&source_id)?;

    with_store(app, move |store| {
        let _lease = crate::storage::coordination::directory(false)?;
        let path = scanned_path(&directory_job_id, file_index)?;

        let record = store
            .associate_copy(&source_id, path, &ScanCancellation::new())
            .map_err(error_text)?;

        Ok(record_response(&record))
    })
    .await
}

#[tauri::command]
pub async fn storage_passport_history(
    app: tauri::AppHandle,
    passport_id: String,
    offset: u32,
    limit: u32,
) -> Result<Vec<Value>, String> {
    validate_id(&passport_id)?;
    validate_page(limit)?;

    with_store(app, move |store| {
        let events = store
            .history(&passport_id, offset, limit)
            .map_err(error_text)?;

        Ok(events.iter().map(event_response).collect())
    })
    .await
}

#[tauri::command]
pub async fn storage_passport_export(
    app: tauri::AppHandle,
    passport_id: String,
) -> Result<String, String> {
    validate_id(&passport_id)?;

    with_store(app, move |store| {
        let output = store.export_json(&passport_id).map_err(error_text)?;

        if output.len() > MAX_EXPORT_BYTES {
            return Err("File record export exceeds IPC limit".into());
        }

        Ok(output)
    })
    .await
}

#[tauri::command]
pub async fn storage_passport_delete(
    app: tauri::AppHandle,
    passport_id: String,
    confirmed: bool,
) -> Result<bool, String> {
    validate_id(&passport_id)?;

    require_confirmation(confirmed)?;

    with_store(app, move |store| {
        store.delete(&passport_id).map_err(error_text)
    })
    .await
}

#[tauri::command]
pub async fn storage_passport_clear_all(
    app: tauri::AppHandle,
    confirmed: bool,
) -> Result<(), String> {
    require_confirmation(confirmed)?;

    with_store(app, move |store| store.clear_all().map_err(error_text)).await
}

fn require_confirmation(confirmed: bool) -> Result<(), String> {
    if !confirmed {
        return Err("File record removal requires confirmation".into());
    }

    Ok(())
}

fn family_response(family: &FileFamilyReport, offset: u32, limit: u32) -> Result<Value, String> {
    validate_page(limit)?;

    let offset = offset as usize;
    let limit = limit as usize;

    let members: Vec<Value> = family
        .members
        .iter()
        .skip(offset)
        .take(limit)
        .map(record_response)
        .collect();

    let associations: Vec<Value> = family
        .associations
        .iter()
        .skip(offset)
        .take(limit)
        .map(|association| {
            json!({
                "sourceId": association.source_id,
                "copyId": association.copy_id,
                "recordedContentMatches":
                    association.recorded_content_matches,
            })
        })
        .collect();

    let groups: Vec<Value> = family
        .content_groups
        .iter()
        .skip(offset)
        .take(limit)
        .map(|group| {
            json!({
                "blake3": group.blake3,
                "logicalBytes": group.logical_bytes.to_string(),
                "passportCount": group.passport_ids.len(),
            })
        })
        .collect();

    Ok(json!({
        "focusId": family.focus_id,
        "memberCount": family.members.len(),
        "associationCount": family.associations.len(),
        "contentGroupCount": family.content_groups.len(),
        "historyCount": family.focus_history.len(),
        "contentVersionSequences":
            family.content_version_sequences,
        "offset": offset,
        "members": members,
        "associations": associations,
        "contentGroups": groups,
        "historicalObservation": true,
        "ancestryGuaranteed": false,
    }))
}

#[tauri::command]
pub async fn storage_file_family(
    app: tauri::AppHandle,
    passport_id: String,
    offset: u32,
    limit: u32,
) -> Result<Value, String> {
    validate_id(&passport_id)?;
    validate_page(limit)?;

    with_store(app, move |store| {
        let family =
            build_file_family(store, &passport_id, MAX_FAMILY_RECORDS).map_err(error_text)?;

        family_response(&family, offset, limit)
    })
    .await
}

fn guardian_response(family: &FileFamilyReport, selected_ids: &[String]) -> Result<Value, String> {
    if selected_ids.len() > MAX_GUARDIAN_FILES {
        return Err("Too many files selected for the last copy check".into());
    }

    let focus = family.focus().ok_or("Missing selected file record")?;

    let content = GuardianContent::from_passport(focus).map_err(error_text)?;

    let candidates = family.guardian_candidates().map_err(error_text)?;

    if candidates.len() > MAX_GUARDIAN_FILES {
        return Err("Too many files for the last copy check".into());
    }

    let mut seen = HashSet::new();
    let mut selected_paths = Vec::new();

    for id in selected_ids {
        validate_id(id)?;

        if !seen.insert(id.as_str()) {
            return Err("The same file was selected twice for the last copy check".into());
        }

        let record = family
            .members
            .iter()
            .find(|record| &record.id == id)
            .ok_or("Unknown file record for the last copy check")?;

        let observation = &record.latest.observation;
        let expected = &focus.latest.observation;

        if observation.blake3 != expected.blake3
            || observation.metadata.logical_bytes != expected.metadata.logical_bytes
        {
            return Err("File record content does not match".into());
        }

        let candidate = GuardianCandidate::from_passport(record).map_err(error_text)?;

        selected_paths.push(candidate.path);
    }

    let assessment = assess_last_copy(
        &content,
        &candidates,
        &selected_paths,
        &ScanCancellation::new(),
    )
    .map_err(error_text)?;

    let findings: Vec<Value> = assessment
        .findings
        .iter()
        .map(|finding| {
            json!({
                "displayPath": finding.path.to_string_lossy(),
                "selected": finding.selected,
                "state": format!("{:?}", finding.state),
                "detail": finding.detail,
            })
        })
        .collect();

    Ok(json!({
        "focusId": family.focus_id,
        "status": format!("{:?}", assessment.status),
        "selectedPaths": assessment.selected_paths,
        "verifiedSelectedIdentities":
            assessment.verified_selected_identities,
        "verifiedRemainingIdentities":
            assessment.verified_remaining_identities,
        "unverifiedSelectedPaths":
            assessment.unverified_selected_paths,
        "verifiedRetainedCopy":
            assessment.has_verified_retained_copy(),
        "findings": findings,
        "advisoryOnly": true,
        "deletionAuthorized": false,
    }))
}

#[tauri::command]
pub async fn storage_guardian_assess(
    app: tauri::AppHandle,
    passport_id: String,
    selected_ids: Vec<String>,
) -> Result<Value, String> {
    validate_id(&passport_id)?;

    if selected_ids.len() > MAX_GUARDIAN_FILES {
        return Err("Too many files selected for the last copy check".into());
    }

    with_store(app, move |store| {
        let _lease = crate::storage::coordination::directory(false)?;
        let family =
            build_file_family(store, &passport_id, MAX_FAMILY_RECORDS).map_err(error_text)?;

        guardian_response(&family, &selected_ids)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (
        tempfile::TempDir,
        PassportStore,
        PassportRecord,
        PassportRecord,
    ) {
        let root = tempfile::tempdir().unwrap();

        let mut store = open_store(&root.path().join("database")).unwrap();

        let first = root.path().join("first.txt");
        let second = root.path().join("second.txt");

        fs::write(&first, b"hello").unwrap();
        fs::write(&second, b"hello").unwrap();

        let cancellation = ScanCancellation::new();

        let source = store.track(first, &cancellation).unwrap();

        let copy = store
            .associate_copy(&source.id, second, &cancellation)
            .unwrap();

        (root, store, source, copy)
    }

    #[test]
    fn passport_database_persists_across_reopening() {
        let (root, store, source, _) = fixture();

        drop(store);

        let store = open_store(&root.path().join("database")).unwrap();

        assert_eq!(store.get(&source.id).unwrap(), source,);
    }

    #[test]
    fn unsafe_database_paths_are_rejected() {
        let root = tempfile::tempdir().unwrap();

        fs::create_dir(root.path().join("storage-passports.sqlite3")).unwrap();

        assert!(open_store(root.path()).is_err());
    }

    #[test]
    fn passport_identifiers_and_page_limits_are_validated() {
        assert!(validate_id("").is_err());
        assert!(validate_id("../file").is_err());
        assert!(validate_id(&"a".repeat(129)).is_err());
        assert!(validate_id("valid-123").is_ok());

        assert!(validate_page(0).is_err());
        assert!(validate_page(257).is_err());
        assert!(validate_page(256).is_ok());
    }

    #[test]
    fn passport_response_preserves_metadata_and_byte_precision() {
        let (_root, _store, mut source, _) = fixture();

        source.latest.observation.metadata.logical_bytes = u64::MAX;

        let response = record_response(&source);

        assert_eq!(response["id"], source.id);
        assert_eq!(response["historicalObservation"], true);

        assert_eq!(
            response["latest"]["observation"]["logicalBytes"],
            "18446744073709551615",
        );

        assert!(response["latest"]["observation"]["pathBytes"].is_null());
    }

    #[test]
    fn family_members_support_bounded_pages() {
        let (_root, mut store, source, _) = fixture();

        let family = build_file_family(&mut store, &source.id, MAX_FAMILY_RECORDS).unwrap();

        let first = family_response(&family, 0, 1).unwrap();
        let second = family_response(&family, 1, 1).unwrap();

        assert_eq!(first["memberCount"], 2);
        assert_eq!(first["members"].as_array().unwrap().len(), 1);
        assert_eq!(second["members"].as_array().unwrap().len(), 1);

        assert_ne!(first["members"][0]["id"], second["members"][0]["id"],);

        assert!(family_response(&family, 0, 0).is_err());
    }

    #[test]
    fn family_associations_preserve_recorded_relationships() {
        let (_root, mut store, source, copy) = fixture();

        let family = build_file_family(&mut store, &source.id, MAX_FAMILY_RECORDS).unwrap();

        let response = family_response(&family, 0, 10).unwrap();

        assert_eq!(response["associationCount"], 1);
        assert_eq!(response["contentGroupCount"], 1);
        assert_eq!(response["associations"][0]["sourceId"], source.id);
        assert_eq!(response["associations"][0]["copyId"], copy.id);

        assert_eq!(response["associations"][0]["recordedContentMatches"], true,);

        assert_eq!(response["ancestryGuaranteed"], false);
    }

    #[test]
    fn guardian_verifies_independent_retained_copy() {
        let (_root, mut store, source, _) = fixture();

        let family = build_file_family(&mut store, &source.id, MAX_FAMILY_RECORDS).unwrap();

        let response = guardian_response(&family, std::slice::from_ref(&source.id)).unwrap();

        assert_eq!(response["status"], "RetainedCopyVerified");
        assert_eq!(response["verifiedRemainingIdentities"], 1);
        assert_eq!(response["verifiedRetainedCopy"], true);
        assert_eq!(response["deletionAuthorized"], false);
    }

    #[test]
    fn guardian_rejects_unknown_and_duplicate_selections() {
        let (_root, mut store, source, _) = fixture();

        let family = build_file_family(&mut store, &source.id, MAX_FAMILY_RECORDS).unwrap();

        assert!(guardian_response(&family, &["unknown".into()],).is_err());

        assert!(guardian_response(&family, &[source.id.clone(), source.id.clone()],).is_err());
    }

    #[test]
    fn guardian_blocks_when_retained_content_has_changed() {
        let (root, mut store, source, _) = fixture();

        fs::write(root.path().join("second.txt"), b"other").unwrap();

        let family = build_file_family(&mut store, &source.id, MAX_FAMILY_RECORDS).unwrap();

        let response = guardian_response(&family, std::slice::from_ref(&source.id)).unwrap();

        assert_eq!(response["status"], "BlockedNoVerifiedCopy");
        assert_eq!(response["verifiedRetainedCopy"], false);
        assert_eq!(response["deletionAuthorized"], false);
    }

    #[test]
    fn passport_removal_requires_confirmation_and_preserves_files() {
        let (root, mut store, _source, _) = fixture();

        assert!(require_confirmation(false).is_err());

        require_confirmation(true).unwrap();

        store.clear_all().unwrap();

        assert!(store.list_records(0, 10).unwrap().is_empty());

        assert_eq!(fs::read(root.path().join("first.txt")).unwrap(), b"hello",);

        assert_eq!(fs::read(root.path().join("second.txt")).unwrap(), b"hello",);
    }
}
