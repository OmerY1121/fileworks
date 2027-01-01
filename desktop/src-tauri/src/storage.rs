mod work;

use fileonaut::core::scanner::ScanOptions;
use fileonaut::core::storage::{
    DirectoryReport, ScanCancellation, ScanLimits, analyze_directory_with_options,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::fs;
use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

mod coordination;

fn invalidate_children() -> Result<(), String> {
    duplicates::invalidate()?;
    photos::invalidate()?;
    duplicates::cleanup::review::invalidate_pending()
}

fn finish_storage_mutation(mut result: Result<Value, String>) -> Result<Value, String> {
    // Called while holding the exclusive directory lease, even on partial failure.
    let reset = session().invalidate().and_then(|()| invalidate_children());
    match &mut result {
        Ok(response) => {
            response["rescan_required"] = json!(true);
            if let Err(error) = reset {
                response["session_reset_error"] = json!(error);
            }
        }
        Err(message) => {
            message.push_str("; rescan required");
            if let Err(error) = reset {
                message.push_str(&format!("; session reset failed: {error}"));
            }
        }
    }
    result
}

static TREEMAP_SLOT: work::Slot = work::Slot::new();
static VOLUME_SLOT: work::Slot = work::Slot::new();

const MAX_SCAN_ENTRIES: usize = 100_000;
const MAX_PAGE_SIZE: usize = 256;

struct ActiveScan {
    id: String,
    cancellation: Arc<ScanCancellation>,
}

struct StoredScan {
    id: String,
    report: Arc<DirectoryReport>,
}

#[derive(Default)]
struct SessionState {
    used_ids: crate::storage::coordination::UsedIds,
    active: Option<ActiveScan>,
    stored: Option<StoredScan>,
}

#[derive(Clone, Default)]
struct StorageSession {
    state: Arc<Mutex<SessionState>>,
}

struct ScanJob {
    session: StorageSession,
    id: String,
    cancellation: Arc<ScanCancellation>,
}

fn validate_job_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > 80
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err("Invalid storage job ID".into());
    }

    Ok(())
}

// Bound input before queuing work, allowing long native paths.
const MAX_PATH_INPUT_BYTES: usize = 128 * 1024;

fn validate_path_input(path: &str) -> Result<(), String> {
    if path.is_empty() || path.len() > MAX_PATH_INPUT_BYTES || path.contains('\0') {
        return Err("Invalid storage path input".into());
    }
    Ok(())
}

fn validate_volume_request(root: &str, mount_id: Option<&str>) -> Result<(), String> {
    validate_path_input(root)?;
    if mount_id.is_some_and(|id| {
        id.is_empty()
            || id.len() > 20
            || !id.bytes().all(|byte| byte.is_ascii_digit())
            || id.parse::<u64>().is_err()
    }) {
        return Err("Invalid volume mount ID".into());
    }
    Ok(())
}

fn validate_directory(path: &Path) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("Absolute directory path required".into());
    }

    for ancestor in path.ancestors() {
        if !ancestor.has_root() {
            continue;
        }

        let metadata = fs::symlink_metadata(ancestor).map_err(|error| error.to_string())?;

        if !metadata.is_dir() || super::explorer::is_link(&metadata) {
            return Err("Unsafe storage directory".into());
        }
    }

    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScanPreferences {
    include_hidden: bool,
    excluded_directory_names: Vec<String>,
}

impl From<ScanPreferences> for ScanOptions {
    fn from(value: ScanPreferences) -> Self {
        Self {
            include_hidden: value.include_hidden,
            excluded_directory_names: value.excluded_directory_names,
            ..Self::default()
        }
    }
}

#[cfg(test)]
fn run_directory_scan(
    root: &Path,
    cancellation: &ScanCancellation,
) -> Result<DirectoryReport, String> {
    run_directory_scan_with_options(root, &ScanOptions::default(), cancellation)
}

fn run_directory_scan_with_options(
    root: &Path,
    options: &ScanOptions,
    cancellation: &ScanCancellation,
) -> Result<DirectoryReport, String> {
    validate_directory(root)?;

    // Dependent duplicate scans use canonical roots. Keep the directory
    // inventory in the same representation, including Windows verbatim paths.
    let root = fs::canonicalize(root).map_err(|error| error.to_string())?;
    validate_directory(&root)?;

    let limits = ScanLimits {
        max_visited_entries: NonZeroUsize::new(MAX_SCAN_ENTRIES).unwrap(),
        ..ScanLimits::default()
    };

    analyze_directory_with_options(root, options, limits, cancellation)
        .map_err(|error| error.to_string())
}

impl StorageSession {
    fn invalidate(&self) -> Result<(), String> {
        let mut state = self.state.lock().map_err(|_| "Storage state unavailable")?;
        if state.active.is_some() {
            return Err("Storage scan still active".into());
        }
        state.stored = None;
        Ok(())
    }

    fn begin(&self, id: String) -> Result<ScanJob, String> {
        validate_job_id(&id)?;

        let mut state = self.state.lock().map_err(|_| "Storage state unavailable")?;

        if state.active.is_some() {
            return Err("Another storage scan is running".into());
        }

        state.used_ids.reserve(&id)?;

        let cancellation = Arc::new(ScanCancellation::new());

        state.stored = None;

        state.active = Some(ActiveScan {
            id: id.clone(),
            cancellation: Arc::clone(&cancellation),
        });

        Ok(ScanJob {
            session: self.clone(),
            id,
            cancellation,
        })
    }

    fn cancel(&self, id: &str) -> Result<bool, String> {
        let state = self.state.lock().map_err(|_| "Storage state unavailable")?;

        let Some(active) = &state.active else {
            return Ok(false);
        };

        if active.id != id {
            return Ok(false);
        }

        active.cancellation.cancel();

        Ok(true)
    }

    fn report(&self, id: &str) -> Result<Arc<DirectoryReport>, String> {
        let state = self.state.lock().map_err(|_| "Storage state unavailable")?;

        let stored = state
            .stored
            .as_ref()
            .filter(|stored| stored.id == id)
            .ok_or("Storage scan results unavailable")?;

        Ok(Arc::clone(&stored.report))
    }

    fn clear(&self, id: &str) -> Result<bool, String> {
        let mut state = self.state.lock().map_err(|_| "Storage state unavailable")?;

        if state.active.is_some() {
            return Err("Storage scan is still running".into());
        }

        if state.stored.as_ref().is_some_and(|stored| stored.id == id) {
            state.stored = None;

            return Ok(true);
        }

        Ok(false)
    }
}

impl ScanJob {
    fn finish(self, report: DirectoryReport) -> Result<Value, String> {
        let mut state = self
            .session
            .state
            .lock()
            .map_err(|_| "Storage state unavailable")?;

        let active = state
            .active
            .as_ref()
            .ok_or("Storage scan no longer active")?;

        if !Arc::ptr_eq(&active.cancellation, &self.cancellation) {
            return Err("Storage scan identity changed".into());
        }

        if self.cancellation.is_cancelled() {
            return Err("Storage scan cancelled".into());
        }

        let summary = scan_summary(&self.id, &report);

        state.stored = Some(StoredScan {
            id: self.id.clone(),
            report: Arc::new(report),
        });

        state.active = None;

        Ok(summary)
    }
}

impl Drop for ScanJob {
    fn drop(&mut self) {
        if let Ok(mut state) = self.session.state.lock()
            && state
                .active
                .as_ref()
                .is_some_and(|active| Arc::ptr_eq(&active.cancellation, &self.cancellation))
        {
            state.active = None;
        }
    }
}

fn scan_summary(id: &str, report: &DirectoryReport) -> Value {
    let logical_bytes: u128 = report.files.iter().map(|file| u128::from(file.size)).sum();

    json!({
        "jobId": id,
        "root": report.root.to_str(),
        "complete": report.complete,
        "completion": format!("{:?}", report.completion),
        "fileCount": report.files.len(),
        "directoryCount": report.directories.len(),
        "emptyDirectoryCount": report.empty_directories.len(),
        "logicalBytes": logical_bytes.to_string(),
        "entryLimit": MAX_SCAN_ENTRIES,
        "filteredEntries": report.filtered_entries,
    })
}

fn page(
    report: &DirectoryReport,
    directories: bool,
    offset: usize,
    limit: usize,
) -> Result<Vec<Value>, String> {
    if limit == 0 || limit > MAX_PAGE_SIZE {
        return Err("Invalid storage page size".into());
    }

    if directories {
        Ok(report
            .directories
            .iter()
            .skip(offset)
            .take(limit)
            .map(|directory| {
                json!({
                    "path": directory.path.to_str(),
                    "displayPath":
                        directory.path.to_string_lossy(),
                    "logicalBytes":
                        directory.logical_bytes.to_string(),
                    "fileCount":
                        directory.file_count.to_string(),
                    "directFileCount":
                        directory.direct_file_count.to_string(),
                })
            })
            .collect())
    } else {
        Ok(report
            .files
            .iter()
            .skip(offset)
            .take(limit)
            .map(|file| {
                json!({
                    "path": file.path.to_str(),
                    "displayPath":
                        file.path.to_string_lossy(),
                    "logicalBytes": file.size.to_string(),
                    "extension": file.extension.as_ref()
                        .and_then(|value| value.to_str()),
                })
            })
            .collect())
    }
}

fn session() -> &'static StorageSession {
    static SESSION: OnceLock<StorageSession> = OnceLock::new();

    SESSION.get_or_init(StorageSession::default)
}

#[tauri::command]
pub async fn storage_scan_directory(
    job_id: String,
    root: String,
    preferences: Option<ScanPreferences>,
) -> Result<Value, String> {
    validate_path_input(&root)?;
    let lease = coordination::directory(true)?;
    let job = session().begin(job_id)?;
    invalidate_children()?;

    tauri::async_runtime::spawn_blocking(move || {
        let (_lease, job) = (lease, job);
        let options = preferences.map(ScanOptions::from).unwrap_or_default();
        let report =
            run_directory_scan_with_options(Path::new(&root), &options, &job.cancellation)?;

        job.finish(report)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn storage_cancel_scan(job_id: String) -> Result<bool, String> {
    session().cancel(&job_id)
}

#[tauri::command]
pub fn storage_directory_page(
    job_id: String,
    offset: usize,
    limit: usize,
) -> Result<Vec<Value>, String> {
    let _lease = crate::storage::coordination::directory(false)?;
    let report = session().report(&job_id)?;

    page(&report, true, offset, limit)
}

#[tauri::command]
pub fn storage_file_page(
    job_id: String,
    offset: usize,
    limit: usize,
) -> Result<Vec<Value>, String> {
    let _lease = crate::storage::coordination::directory(false)?;
    let report = session().report(&job_id)?;

    page(&report, false, offset, limit)
}

#[tauri::command]
pub fn storage_clear_scan(job_id: String) -> Result<bool, String> {
    let _lease = coordination::directory(true)?;
    let cleared = session().clear(&job_id)?;
    if cleared {
        invalidate_children()?;
    }
    Ok(cleared)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_identifiers_cannot_be_reused_after_clear_or_cancel() {
        let root = tempfile::tempdir().unwrap();
        let backend = StorageSession::default();
        let job = backend.begin("completed-id".into()).unwrap();
        job.finish(fixture_report(root.path())).unwrap();
        assert!(backend.clear("completed-id").unwrap());
        assert!(backend.begin("completed-id".into()).is_err());
        let job = backend.begin("cancelled-id".into()).unwrap();
        assert!(backend.cancel("cancelled-id").unwrap());
        drop(job);
        assert!(backend.begin("cancelled-id".into()).is_err());
        assert!(backend.begin("fresh-id".into()).is_ok());
    }

    #[test]
    fn invalidating_results_releases_report_without_recycling_identifier() {
        let root = tempfile::tempdir().unwrap();
        let backend = StorageSession::default();
        let job = backend.begin("old-id".into()).unwrap();
        job.finish(fixture_report(root.path())).unwrap();
        backend.invalidate().unwrap();
        assert!(!backend.clear("old-id").unwrap());
        assert!(backend.begin("old-id".into()).is_err());
    }

    fn fixture_report(root: &Path) -> DirectoryReport {
        fs::write(root.join("a.txt"), b"hello").unwrap();
        fs::write(root.join("b.txt"), b"world").unwrap();

        run_directory_scan(root, &ScanCancellation::new()).unwrap()
    }

    #[test]
    fn directory_scan_returns_correct_summary() {
        let root = tempfile::tempdir().unwrap();
        let report = fixture_report(root.path());

        let summary = scan_summary("job-1", &report);

        assert_eq!(summary["jobId"], "job-1");
        assert_eq!(summary["complete"], true);
        assert_eq!(summary["fileCount"], 2);
        assert_eq!(summary["logicalBytes"], "10");

        assert_eq!(fs::read(root.path().join("a.txt")).unwrap(), b"hello",);
    }

    #[test]
    fn file_results_support_pagination() {
        let root = tempfile::tempdir().unwrap();
        let report = fixture_report(root.path());

        let first = page(&report, false, 0, 1).unwrap();
        let second = page(&report, false, 1, 1).unwrap();

        assert_eq!(first.len(), 1);
        assert_eq!(second.len(), 1);
        assert_ne!(first[0]["path"], second[0]["path"]);
        assert_eq!(first[0]["logicalBytes"], "5");

        assert!(page(&report, false, 2, 1).unwrap().is_empty());
    }

    #[test]
    fn directory_results_include_logical_bytes() {
        let root = tempfile::tempdir().unwrap();
        let report = fixture_report(root.path());

        let rows = page(&report, true, 0, 10).unwrap();

        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["logicalBytes"], "10");
        assert_eq!(rows[0]["fileCount"], "2");
    }

    #[test]
    fn invalid_page_sizes_are_rejected() {
        let root = tempfile::tempdir().unwrap();
        let report = fixture_report(root.path());

        assert!(page(&report, false, 0, 0).is_err());

        assert!(page(&report, true, 0, MAX_PAGE_SIZE + 1,).is_err());
    }

    #[test]
    fn relative_paths_are_rejected() {
        assert!(run_directory_scan(Path::new("relative"), &ScanCancellation::new(),).is_err());
    }

    #[test]
    fn invalid_job_identifiers_are_rejected() {
        let session = StorageSession::default();

        for id in ["", "../job", "invalid job"] {
            assert!(session.begin(id.into()).is_err());
        }

        assert!(session.begin("a".repeat(81)).is_err());
    }

    #[test]
    fn concurrent_storage_scans_are_blocked() {
        let session = StorageSession::default();

        let active = session.begin("first".into()).unwrap();

        assert!(session.begin("second".into()).is_err());

        drop(active);

        assert!(session.begin("second".into()).is_ok());
    }

    #[test]
    fn cancellation_is_scoped_to_active_job() {
        let session = StorageSession::default();
        let job = session.begin("active".into()).unwrap();

        assert!(!session.cancel("other").unwrap());
        assert!(!job.cancellation.is_cancelled());

        assert!(session.cancel("active").unwrap());
        assert!(job.cancellation.is_cancelled());
    }

    #[test]
    fn cancelled_scan_does_not_publish_results() {
        let root = tempfile::tempdir().unwrap();
        let session = StorageSession::default();

        let job = session.begin("cancelled".into()).unwrap();
        let report = fixture_report(root.path());

        session.cancel("cancelled").unwrap();

        assert!(job.finish(report).is_err());
        assert!(session.report("cancelled").is_err());

        assert!(session.begin("next".into()).is_ok());
    }

    #[test]
    fn results_are_scoped_and_can_be_cleared() {
        let root = tempfile::tempdir().unwrap();
        let session = StorageSession::default();

        let job = session.begin("completed".into()).unwrap();

        job.finish(fixture_report(root.path())).unwrap();

        assert!(session.report("completed").is_ok());
        assert!(session.report("other").is_err());

        assert!(!session.clear("other").unwrap());
        assert!(session.clear("completed").unwrap());

        assert!(session.report("completed").is_err());
    }
}

fn scoped_directory(report: &DirectoryReport, scope: Option<usize>) -> Result<&Path, String> {
    match scope {
        None => Ok(&report.root),
        Some(index) => report
            .directories
            .get(index)
            .map(|directory| directory.path.as_path())
            .ok_or_else(|| "Invalid directory index".into()),
    }
}

fn scoped_summary(report: &DirectoryReport, scope: Option<usize>) -> Result<Value, String> {
    let path = scoped_directory(report, scope)?;

    let directory = report
        .directories
        .iter()
        .find(|entry| entry.path.as_path() == path)
        .ok_or("Directory summary unavailable")?;

    let parent_index = if path == report.root {
        None
    } else {
        path.parent().and_then(|parent| {
            report
                .directories
                .iter()
                .position(|entry| entry.path == parent)
        })
    };

    let child_directories = report
        .directories
        .iter()
        .filter(|entry| entry.path.parent() == Some(path))
        .count();

    Ok(json!({
        "directoryIndex": scope,
        "parentIndex": parent_index,
        "displayPath": path.to_string_lossy(),
        "path": path.to_str(),
        "logicalBytes": directory.logical_bytes.to_string(),
        "fileCount": directory.file_count.to_string(),
        "directFileCount":
            directory.direct_file_count.to_string(),
        "childDirectoryCount": child_directories,
        "complete": report.complete,
    }))
}

fn scoped_page(
    report: &DirectoryReport,
    scope: Option<usize>,
    directories: bool,
    offset: usize,
    limit: usize,
) -> Result<Vec<Value>, String> {
    if limit == 0 || limit > MAX_PAGE_SIZE {
        return Err("Invalid storage page size".into());
    }

    let path = scoped_directory(report, scope)?;

    if directories {
        Ok(report
            .directories
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.path.parent() == Some(path))
            .skip(offset)
            .take(limit)
            .map(|(index, entry)| {
                json!({
                    "directoryIndex": index,
                    "name": entry.path.file_name()
                        .map(|name| name.to_string_lossy()),
                    "displayPath": entry.path.to_string_lossy(),
                    "logicalBytes": entry.logical_bytes.to_string(),
                    "fileCount": entry.file_count.to_string(),
                })
            })
            .collect())
    } else {
        Ok(report
            .files
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.path.parent() == Some(path))
            .skip(offset)
            .take(limit)
            .map(|(index, entry)| {
                json!({
                    "fileIndex": index,
                    "name": entry.path.file_name()
                        .map(|name| name.to_string_lossy()),
                    "displayPath": entry.path.to_string_lossy(),
                    "logicalBytes": entry.size.to_string(),
                })
            })
            .collect())
    }
}

#[tauri::command]
pub fn storage_scope_summary(job_id: String, scope: Option<usize>) -> Result<Value, String> {
    let _lease = crate::storage::coordination::directory(false)?;
    let report = session().report(&job_id)?;

    scoped_summary(&report, scope)
}

#[tauri::command]
pub fn storage_scope_page(
    job_id: String,
    scope: Option<usize>,
    directories: bool,
    offset: usize,
    limit: usize,
) -> Result<Vec<Value>, String> {
    let _lease = crate::storage::coordination::directory(false)?;
    let report = session().report(&job_id)?;

    scoped_page(&report, scope, directories, offset, limit)
}

#[cfg(test)]
mod navigation_tests {
    use super::*;

    fn fixture(root: &Path) -> DirectoryReport {
        fs::create_dir(root.join("Documents")).unwrap();

        fs::create_dir(root.join("Documents/Archive")).unwrap();

        fs::write(root.join("root.txt"), b"abc").unwrap();

        fs::write(root.join("Documents/report.txt"), b"hello").unwrap();

        fs::write(root.join("Documents/Archive/old.txt"), b"world").unwrap();

        run_directory_scan(root, &ScanCancellation::new()).unwrap()
    }

    fn documents_index(report: &DirectoryReport) -> usize {
        report
            .directories
            .iter()
            .position(|entry| entry.path == report.root.join("Documents"))
            .unwrap()
    }

    #[test]
    fn root_summary_includes_descendant_sizes() {
        let root = tempfile::tempdir().unwrap();
        let report = fixture(root.path());

        let summary = scoped_summary(&report, None).unwrap();

        assert_eq!(summary["logicalBytes"], "13");
        assert_eq!(summary["fileCount"], "3");
        assert_eq!(summary["directFileCount"], "1");
        assert_eq!(summary["childDirectoryCount"], 1);
        assert!(summary["parentIndex"].is_null());
    }

    #[test]
    fn child_directory_summary_is_scoped() {
        let root = tempfile::tempdir().unwrap();
        let report = fixture(root.path());

        let index = documents_index(&report);

        let summary = scoped_summary(&report, Some(index)).unwrap();

        assert_eq!(summary["logicalBytes"], "10");
        assert_eq!(summary["fileCount"], "2");
        assert_eq!(summary["directFileCount"], "1");
        assert_eq!(summary["childDirectoryCount"], 1);
    }

    #[test]
    fn directory_page_contains_direct_children_only() {
        let root = tempfile::tempdir().unwrap();
        let report = fixture(root.path());

        let rows = scoped_page(&report, None, true, 0, 10).unwrap();

        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["name"], "Documents");
        assert_eq!(rows[0]["directoryIndex"], documents_index(&report),);
    }

    #[test]
    fn file_page_excludes_descendant_files() {
        let root = tempfile::tempdir().unwrap();
        let report = fixture(root.path());

        let rows = scoped_page(&report, None, false, 0, 10).unwrap();

        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["name"], "root.txt");

        let rows = scoped_page(&report, Some(documents_index(&report)), false, 0, 10).unwrap();

        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["name"], "report.txt");
    }

    #[test]
    fn invalid_directory_indices_are_rejected() {
        let root = tempfile::tempdir().unwrap();
        let report = fixture(root.path());

        assert!(scoped_summary(&report, Some(usize::MAX),).is_err());

        assert!(scoped_page(&report, Some(usize::MAX), false, 0, 10,).is_err());
    }

    #[test]
    fn scoped_pagination_enforces_limits() {
        let root = tempfile::tempdir().unwrap();
        let report = fixture(root.path());

        assert!(scoped_page(&report, None, false, 0, 0,).is_err());

        assert!(scoped_page(&report, None, true, 0, MAX_PAGE_SIZE + 1,).is_err());

        assert!(
            scoped_page(&report, None, false, 100, 1,)
                .unwrap()
                .is_empty()
        );
    }
}

fn treemap_response(
    report: &DirectoryReport,
    scope: Option<usize>,
    max_tiles: usize,
) -> Result<Value, String> {
    use fileonaut::core::storage::{TreemapKind, build_treemap};
    use std::collections::HashMap;

    let path = scoped_directory(report, scope)?;

    let map = build_treemap(report, path, max_tiles).map_err(|error| error.to_string())?;

    let directories: HashMap<&Path, usize> = report
        .directories
        .iter()
        .enumerate()
        .map(|(index, entry)| (entry.path.as_path(), index))
        .collect();

    let files: HashMap<&Path, usize> = report
        .files
        .iter()
        .enumerate()
        .map(|(index, entry)| (entry.path.as_path(), index))
        .collect();

    let categories: Vec<Value> = map
        .categories
        .iter()
        .map(|category| {
            json!({
                "category": format!("{:?}", category.category),
                "fileCount": category.file_count.to_string(),
                "logicalBytes": category.logical_bytes.to_string(),
            })
        })
        .collect();

    let mut tiles = Vec::with_capacity(map.tiles.len());

    for tile in &map.tiles {
        let item = &tile.item;
        let path = item.path.as_deref();

        let directory_index = match &item.kind {
            TreemapKind::Directory => Some(
                path.and_then(|path| directories.get(path))
                    .copied()
                    .ok_or("Unknown treemap directory")?,
            ),
            _ => None,
        };

        let file_index = match &item.kind {
            TreemapKind::File => Some(
                path.and_then(|path| files.get(path))
                    .copied()
                    .ok_or("Unknown treemap file")?,
            ),
            _ => None,
        };

        tiles.push(json!({
            "kind": format!("{:?}", item.kind),
            "directoryIndex": directory_index,
            "fileIndex": file_index,
            "name": path.and_then(Path::file_name)
                .map(|name| name.to_string_lossy()),
            "displayPath": path
                .map(|path| path.to_string_lossy()),
            "category": item.category.as_ref()
                .map(|category| format!("{category:?}")),
            "logicalBytes": item.logical_bytes.to_string(),
            "entryCount": item.entry_count,
            "rect": {
                "x": tile.rect.x,
                "y": tile.rect.y,
                "width": tile.rect.width,
                "height": tile.rect.height,
            }
        }));
    }

    Ok(json!({
        "directoryIndex": scope,
        "displayRoot": map.root.to_string_lossy(),
        "complete": map.complete,
        "logicalBytes": map.logical_bytes.to_string(),
        "totalEntries": map.total_entries,
        "zeroSizeEntries": map.zero_size_entries,
        "groupedEntries": map.grouped_entries,
        "categories": categories,
        "tiles": tiles,
    }))
}

#[tauri::command]
pub async fn storage_treemap(
    job_id: String,
    scope: Option<usize>,
    max_tiles: usize,
) -> Result<Value, String> {
    let permit = TREEMAP_SLOT.enter()?;
    let lease = coordination::directory(false)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (_permit, _lease) = (permit, lease);
        let report = session().report(&job_id)?;
        treemap_response(&report, scope, max_tiles)
    })
    .await
    .map_err(|error| error.to_string())?
}

fn volume_descriptor_response(volume: &fileonaut::core::storage::VolumeDescriptor) -> Value {
    use fileonaut::core::storage::VolumeKind;

    let probe_supported = !matches!(volume.kind, VolumeKind::Network | VolumeKind::Optical)
        && volume.root.to_str().is_some();

    json!({
        "root": volume.root.to_str(),
        "displayRoot": volume.root.to_string_lossy(),
        "kind": format!("{:?}", volume.kind),
        "filesystem": volume.filesystem,
        "mountId": volume.mount_id.map(|id| id.to_string()),
        "probeSupported": probe_supported,
    })
}

fn volume_page(
    volumes: &[fileonaut::core::storage::VolumeDescriptor],
    offset: usize,
    limit: usize,
) -> Result<Value, String> {
    if limit == 0 || limit > MAX_PAGE_SIZE {
        return Err("Invalid volume page size".into());
    }

    let rows: Vec<Value> = volumes
        .iter()
        .skip(offset)
        .take(limit)
        .map(volume_descriptor_response)
        .collect();

    Ok(json!({
        "total": volumes.len(),
        "offset": offset,
        "volumes": rows,
    }))
}

fn select_volume<'a>(
    volumes: &'a [fileonaut::core::storage::VolumeDescriptor],
    root: &str,
    mount_id: Option<&str>,
) -> Result<&'a fileonaut::core::storage::VolumeDescriptor, String> {
    use fileonaut::core::storage::VolumeKind;

    let mut matches = volumes
        .iter()
        .filter(|volume| volume.root.to_str() == Some(root));

    let volume = matches.next().ok_or("Volume no longer available")?;

    if matches.next().is_some() {
        return Err("Ambiguous volume root".into());
    }

    let current_mount_id = volume.mount_id.map(|id| id.to_string());

    if current_mount_id.as_deref() != mount_id {
        return Err("Volume mount identity changed".into());
    }

    if matches!(volume.kind, VolumeKind::Network | VolumeKind::Optical) {
        return Err("Volume probing is disabled".into());
    }

    Ok(volume)
}

fn volume_space_response(space: &fileonaut::core::storage::VolumeSpace) -> Value {
    json!({
        "totalBytes": space.total_bytes.to_string(),
        "freeBytes": space.free_bytes.to_string(),
        "availableBytes": space.available_bytes.to_string(),
        "usedBytes": space.used_bytes()
            .map(|bytes| bytes.to_string()),
        "usedPercent": space.used_percent(),
        "scope": format!("{:?}", space.scope),
    })
}

#[tauri::command]
pub async fn storage_volume_page(offset: usize, limit: usize) -> Result<Value, String> {
    if limit == 0 || limit > MAX_PAGE_SIZE {
        return Err("Invalid volume page size".into());
    }
    let permit = VOLUME_SLOT.enter()?;
    tauri::async_runtime::spawn_blocking(move || {
        use fileonaut::core::storage::list_volumes;
        let _permit = permit;

        let mut volumes = list_volumes().map_err(|error| error.to_string())?;

        volumes.sort_by(|first, second| {
            first
                .root
                .cmp(&second.root)
                .then(first.mount_id.cmp(&second.mount_id))
        });

        volume_page(&volumes, offset, limit)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn storage_probe_volume(root: String, mount_id: Option<String>) -> Result<Value, String> {
    validate_volume_request(&root, mount_id.as_deref())?;
    let permit = VOLUME_SLOT.enter()?;
    tauri::async_runtime::spawn_blocking(move || {
        use fileonaut::core::storage::{list_volumes, probe_volume};
        let _permit = permit;

        let volumes = list_volumes().map_err(|error| error.to_string())?;

        let volume = select_volume(&volumes, &root, mount_id.as_deref())?;

        let info = probe_volume(volume).map_err(|error| error.to_string())?;

        Ok(json!({
            "volume": volume_descriptor_response(
                &info.descriptor,
            ),
            "label": info.label.as_ref()
                .map(|label| label.to_string_lossy()),
            "filesystem": info.filesystem,
            "space": volume_space_response(&info.space),
        }))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod visualization_tests {
    use super::*;
    use fileonaut::core::storage::{SpaceScope, VolumeDescriptor, VolumeKind, VolumeSpace};
    use std::path::PathBuf;

    fn scan(root: &Path) -> DirectoryReport {
        run_directory_scan(root, &ScanCancellation::new()).unwrap()
    }

    fn volume(root: &str, kind: VolumeKind, mount_id: Option<u64>) -> VolumeDescriptor {
        VolumeDescriptor {
            root: PathBuf::from(root),
            source: None,
            filesystem: Some("testfs".into()),
            kind,
            mount_id,
        }
    }

    #[test]
    fn treemap_preserves_totals_categories_and_indices() {
        let root = tempfile::tempdir().unwrap();

        fs::create_dir(root.path().join("sub")).unwrap();

        fs::write(root.path().join("a.txt"), b"hello").unwrap();

        fs::write(root.path().join("sub/b.txt"), b"world").unwrap();

        let report = scan(root.path());

        let response = treemap_response(&report, None, 10).unwrap();

        assert_eq!(response["logicalBytes"], "10");
        assert_eq!(response["complete"], true);

        let categories = response["categories"].as_array().unwrap();

        let category_bytes: u128 = categories
            .iter()
            .map(|category| {
                category["logicalBytes"]
                    .as_str()
                    .unwrap()
                    .parse::<u128>()
                    .unwrap()
            })
            .sum();

        assert_eq!(category_bytes, 10);

        let tiles = response["tiles"].as_array().unwrap();

        assert_eq!(tiles.len(), 2);

        let mut area = 0.0;

        for tile in tiles {
            let rect = &tile["rect"];

            let x = rect["x"].as_f64().unwrap();
            let y = rect["y"].as_f64().unwrap();
            let width = rect["width"].as_f64().unwrap();
            let height = rect["height"].as_f64().unwrap();

            assert!(x >= 0.0 && y >= 0.0);
            assert!(width > 0.0 && height > 0.0);
            assert!(x + width <= 1.0 + 1e-9);
            assert!(y + height <= 1.0 + 1e-9);

            area += width * height;

            match tile["kind"].as_str().unwrap() {
                "Directory" => {
                    let index = tile["directoryIndex"].as_u64().unwrap() as usize;

                    assert_eq!(report.directories[index].path, report.root.join("sub"),);

                    assert!(tile["fileIndex"].is_null());
                }
                "File" => {
                    let index = tile["fileIndex"].as_u64().unwrap() as usize;

                    assert_eq!(report.files[index].path, report.root.join("a.txt"),);

                    assert!(tile["directoryIndex"].is_null());
                }
                kind => panic!("Unexpected tile: {kind}"),
            }
        }

        assert!((area - 1.0).abs() < 1e-9);
    }

    #[test]
    fn treemap_respects_selected_directory_scope() {
        let root = tempfile::tempdir().unwrap();

        fs::create_dir(root.path().join("sub")).unwrap();
        fs::write(root.path().join("a.txt"), b"abc").unwrap();

        fs::write(root.path().join("sub/b.txt"), b"hello").unwrap();

        let report = scan(root.path());

        let index = report
            .directories
            .iter()
            .position(|entry| entry.path == report.root.join("sub"))
            .unwrap();

        let response = treemap_response(&report, Some(index), 10).unwrap();

        assert_eq!(response["logicalBytes"], "5");
        assert_eq!(response["directoryIndex"], index);

        let tiles = response["tiles"].as_array().unwrap();

        assert_eq!(tiles.len(), 1);
        assert_eq!(tiles[0]["name"], "b.txt");
    }

    #[test]
    fn grouped_tiles_do_not_reference_real_files() {
        let root = tempfile::tempdir().unwrap();

        for name in ["a", "b", "c", "d"] {
            fs::write(root.path().join(name), b"hello").unwrap();
        }

        let report = scan(root.path());

        let response = treemap_response(&report, None, 2).unwrap();

        let tiles = response["tiles"].as_array().unwrap();

        assert!(tiles.len() <= 2);

        let grouped = tiles.iter().find(|tile| tile["kind"] == "Other").unwrap();

        assert!(grouped["directoryIndex"].is_null());
        assert!(grouped["fileIndex"].is_null());

        assert!(response["groupedEntries"].as_u64().unwrap() > 0);

        assert_eq!(response["logicalBytes"], "20");
    }

    #[test]
    fn invalid_treemap_requests_are_rejected() {
        let root = tempfile::tempdir().unwrap();

        fs::write(root.path().join("a"), b"hello").unwrap();

        let report = scan(root.path());

        assert!(treemap_response(&report, None, 0,).is_err());

        assert!(treemap_response(&report, None, usize::MAX,).is_err());

        assert!(treemap_response(&report, Some(usize::MAX), 10,).is_err());
    }

    #[test]
    fn zero_size_files_and_incomplete_scan_remain_visible() {
        let root = tempfile::tempdir().unwrap();

        fs::write(root.path().join("empty"), b"").unwrap();
        fs::write(root.path().join("a"), b"hello").unwrap();

        let mut report = scan(root.path());

        report.complete = false;

        let response = treemap_response(&report, None, 10).unwrap();

        assert_eq!(response["complete"], false);
        assert_eq!(response["logicalBytes"], "5");
        assert_eq!(response["zeroSizeEntries"], 1);
    }

    #[test]
    fn volume_listing_supports_bounded_pagination() {
        let volumes = [
            volume("/first", VolumeKind::Local, Some(7)),
            volume("/second", VolumeKind::Removable, Some(8)),
        ];

        let response = volume_page(&volumes, 1, 1).unwrap();

        assert_eq!(response["total"], 2);
        assert_eq!(response["offset"], 1);

        let rows = response["volumes"].as_array().unwrap();

        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["root"], "/second");
        assert_eq!(rows[0]["mountId"], "8");

        assert!(volume_page(&volumes, 0, 0).is_err());

        assert!(volume_page(&volumes, 0, MAX_PAGE_SIZE + 1,).is_err());
    }

    #[test]
    fn volume_selection_rejects_missing_and_stale_mounts() {
        let volumes = [volume("/first", VolumeKind::Local, Some(7))];

        assert!(select_volume(&volumes, "/missing", Some("7"),).is_err());

        assert!(select_volume(&volumes, "/first", Some("8"),).is_err());

        assert!(select_volume(&volumes, "/first", None,).is_err());

        assert_eq!(
            select_volume(&volumes, "/first", Some("7"),).unwrap(),
            &volumes[0],
        );
    }

    #[test]
    fn ambiguous_volume_roots_are_rejected() {
        let volumes = [
            volume("/same", VolumeKind::Local, Some(7)),
            volume("/same", VolumeKind::Local, Some(8)),
        ];

        assert!(select_volume(&volumes, "/same", Some("7"),).is_err());
    }

    #[test]
    fn network_and_optical_volumes_cannot_be_probed() {
        for kind in [VolumeKind::Network, VolumeKind::Optical] {
            let volumes = [volume("/restricted", kind, None)];

            let response = volume_descriptor_response(&volumes[0]);

            assert_eq!(response["probeSupported"], false);

            assert!(select_volume(&volumes, "/restricted", None,).is_err());
        }
    }

    #[test]
    fn capacity_serialization_preserves_precision_and_scope() {
        let space = VolumeSpace {
            total_bytes: u64::MAX,
            free_bytes: u64::MAX,
            available_bytes: u64::MAX,
            scope: SpaceScope::Filesystem,
        };

        let response = volume_space_response(&space);

        assert_eq!(response["totalBytes"], "18446744073709551615",);

        assert_eq!(response["usedBytes"], "0");

        let quota = VolumeSpace {
            total_bytes: 1000,
            free_bytes: 500,
            available_bytes: 100,
            scope: SpaceScope::CallerMayBeQuotaLimited,
        };

        let response = volume_space_response(&quota);

        assert!(response["usedBytes"].is_null());
        assert_eq!(response["availableBytes"], "100");

        assert_eq!(response["scope"], "CallerMayBeQuotaLimited",);
    }
}

pub mod duplicates;

pub mod photos;

pub mod passport;

pub(crate) mod health;

#[cfg(test)]
mod input_limit_tests {
    use super::*;

    #[test]
    fn path_input_rejects_empty_nul_and_oversized_values() {
        assert!(validate_path_input("").is_err());
        assert!(validate_path_input("a\0b").is_err());
        assert!(validate_path_input(&"a".repeat(MAX_PATH_INPUT_BYTES + 1)).is_err());
        assert!(validate_path_input(&"a".repeat(MAX_PATH_INPUT_BYTES)).is_ok());
    }

    #[test]
    fn mount_input_rejects_invalid_or_overflowing_identifiers() {
        for id in ["", "-1", "abc", "18446744073709551616"] {
            assert!(validate_volume_request("/", Some(id)).is_err());
        }
        assert!(validate_volume_request("/", Some("18446744073709551615")).is_ok());
        assert!(validate_volume_request("/", None).is_ok());
    }
}
