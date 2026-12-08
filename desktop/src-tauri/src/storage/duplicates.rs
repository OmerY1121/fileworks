use super::{
    DirectoryReport, MAX_PAGE_SIZE, MAX_SCAN_ENTRIES, ScanCancellation, ScanLimits, session,
    validate_directory, validate_job_id,
};
use fileworks::core::hashing::HashAlgorithm;
use fileworks::core::scanner::ScanOptions;
use fileworks::core::storage::{AdvancedDuplicateReport, find_advanced_duplicates};
use serde_json::{Value, json};
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, OnceLock, Weak};

struct ActiveJob {
    id: String,
    cancellation: Arc<ScanCancellation>,
}

struct StoredReport {
    id: String,
    directory: Weak<DirectoryReport>,
    report: Arc<AdvancedDuplicateReport>,
}

#[derive(Default)]
struct State {
    used_ids: crate::storage::coordination::UsedIds,
    active: Option<ActiveJob>,
    stored: Option<StoredReport>,
}

#[derive(Clone, Default)]
struct DuplicateBackend {
    state: Arc<Mutex<State>>,
}

struct DuplicateJob {
    backend: DuplicateBackend,
    id: String,
    cancellation: Arc<ScanCancellation>,
}

impl DuplicateBackend {
    fn invalidate(&self) -> Result<(), String> {
        let mut state = self.state.lock().map_err(|_| "Storage state unavailable")?;
        if state.active.is_some() {
            return Err("Storage scan still active".into());
        }
        state.stored = None;
        Ok(())
    }

    fn begin(&self, id: String) -> Result<DuplicateJob, String> {
        validate_job_id(&id)?;

        let mut state = self
            .state
            .lock()
            .map_err(|_| "Duplicate state unavailable")?;

        if state.active.is_some() {
            return Err("Another duplicate scan is running".into());
        }

        state.used_ids.reserve(&id)?;

        let cancellation = Arc::new(ScanCancellation::new());

        state.stored = None;

        state.active = Some(ActiveJob {
            id: id.clone(),
            cancellation: Arc::clone(&cancellation),
        });

        Ok(DuplicateJob {
            backend: self.clone(),
            id,
            cancellation,
        })
    }

    fn cancel(&self, id: &str) -> Result<bool, String> {
        let state = self
            .state
            .lock()
            .map_err(|_| "Duplicate state unavailable")?;

        if let Some(active) = &state.active
            && active.id == id
        {
            active.cancellation.cancel();
            return Ok(true);
        }

        Ok(false)
    }

    fn report(
        &self,
        id: &str,
        directory: &Arc<DirectoryReport>,
    ) -> Result<Arc<AdvancedDuplicateReport>, String> {
        let state = self
            .state
            .lock()
            .map_err(|_| "Duplicate state unavailable")?;

        let stored = state
            .stored
            .as_ref()
            .filter(|stored| stored.id == id)
            .ok_or("Duplicate report unavailable")?;

        let original = stored.directory.upgrade().ok_or("Directory scan expired")?;

        if !Arc::ptr_eq(&original, directory) {
            return Err("Duplicate report belongs to an older scan".into());
        }

        Ok(Arc::clone(&stored.report))
    }

    fn clear(&self, id: &str) -> Result<bool, String> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| "Duplicate state unavailable")?;

        if state.active.is_some() {
            return Err("Duplicate scan is still running".into());
        }

        if state.stored.as_ref().is_some_and(|stored| stored.id == id) {
            state.stored = None;
            return Ok(true);
        }

        Ok(false)
    }
}

impl DuplicateJob {
    fn finish(
        self,
        directory: &Arc<DirectoryReport>,
        report: AdvancedDuplicateReport,
    ) -> Result<Value, String> {
        let mut state = self
            .backend
            .state
            .lock()
            .map_err(|_| "Duplicate state unavailable")?;

        let active = state
            .active
            .as_ref()
            .ok_or("Duplicate job no longer active")?;

        if !Arc::ptr_eq(&active.cancellation, &self.cancellation) {
            return Err("Duplicate job identity changed".into());
        }

        if self.cancellation.is_cancelled() {
            return Err("Duplicate scan cancelled".into());
        }

        let summary = duplicate_summary(&self.id, &report);

        state.stored = Some(StoredReport {
            id: self.id.clone(),
            directory: Arc::downgrade(directory),
            report: Arc::new(report),
        });

        state.active = None;

        Ok(summary)
    }
}

impl Drop for DuplicateJob {
    fn drop(&mut self) {
        if let Ok(mut state) = self.backend.state.lock()
            && state
                .active
                .as_ref()
                .is_some_and(|active| Arc::ptr_eq(&active.cancellation, &self.cancellation))
        {
            state.active = None;
        }
    }
}

fn backend() -> &'static DuplicateBackend {
    static BACKEND: OnceLock<DuplicateBackend> = OnceLock::new();

    BACKEND.get_or_init(DuplicateBackend::default)
}

pub(super) fn run_duplicate_scan(
    directory: &DirectoryReport,
    cancellation: &ScanCancellation,
) -> Result<AdvancedDuplicateReport, String> {
    validate_directory(&directory.root)?;

    let limits = ScanLimits {
        max_visited_entries: NonZeroUsize::new(MAX_SCAN_ENTRIES).unwrap(),
        ..ScanLimits::default()
    };

    find_advanced_duplicates(
        std::slice::from_ref(&directory.root),
        &ScanOptions::default(),
        limits,
        HashAlgorithm::Blake3,
        cancellation,
    )
    .map_err(|error| error.to_string())
}

fn duplicate_summary(id: &str, report: &AdvancedDuplicateReport) -> Value {
    let independent_copies: usize = report.groups.iter().map(|group| group.copies.len()).sum();

    json!({
        "jobId": id,
        "complete": report.complete,
        "completion": format!("{:?}", report.completion),
        "hashAlgorithm": "BLAKE3",
        "groupCount": report.groups.len(),
        "independentCopies": independent_copies,
        "scannedFiles": report.scanned_files,
        "redundantLogicalBytes":
            report.redundant_logical_bytes().to_string(),
        "physicalSavingsGuaranteed": false,
    })
}

fn validate_page(limit: usize) -> Result<(), String> {
    if limit == 0 || limit > MAX_PAGE_SIZE {
        return Err("Invalid duplicate page size".into());
    }

    Ok(())
}

fn group_page(
    report: &AdvancedDuplicateReport,
    offset: usize,
    limit: usize,
) -> Result<Vec<Value>, String> {
    validate_page(limit)?;

    Ok(report
        .groups
        .iter()
        .enumerate()
        .skip(offset)
        .take(limit)
        .map(|(index, group)| {
            json!({
                "groupIndex": index,
                "logicalBytes": group.size.to_string(),
                "contentHash": group.hash,
                "independentCopies": group.copies.len(),
                "redundantLogicalBytes":
                    group.redundant_logical_bytes().to_string(),
            })
        })
        .collect())
}

fn copy_page(
    report: &AdvancedDuplicateReport,
    group_index: usize,
    offset: usize,
    limit: usize,
) -> Result<Vec<Value>, String> {
    validate_page(limit)?;

    let group = report
        .groups
        .get(group_index)
        .ok_or("Invalid duplicate group index")?;

    Ok(group
        .copies
        .iter()
        .enumerate()
        .skip(offset)
        .take(limit)
        .map(|(index, copy)| {
            json!({
                "copyIndex": index,
                "pathCount": copy.paths.len(),
                "firstDisplayPath": copy.paths.first()
                    .map(|path| path.to_string_lossy()),
                "logicalBytes": group.size.to_string(),
            })
        })
        .collect())
}

fn path_page(
    report: &AdvancedDuplicateReport,
    group_index: usize,
    copy_index: usize,
    offset: usize,
    limit: usize,
) -> Result<Vec<Value>, String> {
    validate_page(limit)?;

    let copy = report
        .groups
        .get(group_index)
        .and_then(|group| group.copies.get(copy_index))
        .ok_or("Invalid duplicate copy index")?;

    Ok(copy
        .paths
        .iter()
        .enumerate()
        .skip(offset)
        .take(limit)
        .map(|(index, path)| {
            json!({
                "pathIndex": index,
                "path": path.to_str(),
                "displayPath": path.to_string_lossy(),
            })
        })
        .collect())
}

pub(super) fn current_report(
    job_id: &str,
    directory_job_id: &str,
) -> Result<Arc<AdvancedDuplicateReport>, String> {
    let directory = session().report(directory_job_id)?;

    backend().report(job_id, &directory)
}

#[tauri::command]
pub async fn storage_scan_duplicates(
    job_id: String,
    directory_job_id: String,
) -> Result<Value, String> {
    let lease = crate::storage::coordination::duplicates(true)?;
    let directory = session().report(&directory_job_id)?;
    let job = backend().begin(job_id)?;
    cleanup::review::invalidate_pending()?;

    tauri::async_runtime::spawn_blocking(move || {
        let (_lease, job) = (lease, job);
        let report = run_duplicate_scan(&directory, &job.cancellation)?;

        let current = session().report(&directory_job_id)?;

        if !Arc::ptr_eq(&current, &directory) {
            return Err("Directory scan changed".into());
        }

        job.finish(&directory, report)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn storage_cancel_duplicates(job_id: String) -> Result<bool, String> {
    backend().cancel(&job_id)
}

#[tauri::command]
pub fn storage_duplicate_group_page(
    job_id: String,
    directory_job_id: String,
    offset: usize,
    limit: usize,
) -> Result<Vec<Value>, String> {
    let _lease = crate::storage::coordination::duplicates(false)?;
    let report = current_report(&job_id, &directory_job_id)?;

    group_page(&report, offset, limit)
}

#[tauri::command]
pub fn storage_duplicate_copy_page(
    job_id: String,
    directory_job_id: String,
    group_index: usize,
    offset: usize,
    limit: usize,
) -> Result<Vec<Value>, String> {
    let _lease = crate::storage::coordination::duplicates(false)?;
    let report = current_report(&job_id, &directory_job_id)?;

    copy_page(&report, group_index, offset, limit)
}

#[tauri::command]
pub fn storage_duplicate_path_page(
    job_id: String,
    directory_job_id: String,
    group_index: usize,
    copy_index: usize,
    offset: usize,
    limit: usize,
) -> Result<Vec<Value>, String> {
    let _lease = crate::storage::coordination::duplicates(false)?;
    let report = current_report(&job_id, &directory_job_id)?;

    path_page(&report, group_index, copy_index, offset, limit)
}

#[tauri::command]
pub fn storage_clear_duplicates(job_id: String) -> Result<bool, String> {
    let _lease = crate::storage::coordination::duplicates(true)?;
    let cleared = backend().clear(&job_id)?;
    if cleared {
        cleanup::review::invalidate_pending()?;
    }
    Ok(cleared)
}

pub(crate) mod cleanup;

pub(super) fn invalidate() -> Result<(), String> {
    backend().invalidate()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_identifiers_cannot_be_reused_after_clear_or_cancel() {
        let root = tempfile::tempdir().unwrap();
        let (directory, report) = fixture(root.path());
        let backend = DuplicateBackend::default();
        let job = backend.begin("completed-id".into()).unwrap();
        job.finish(&directory, report).unwrap();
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
        let (directory, report) = fixture(root.path());
        let backend = DuplicateBackend::default();
        let job = backend.begin("old-id".into()).unwrap();
        job.finish(&directory, report).unwrap();
        backend.invalidate().unwrap();
        assert!(!backend.clear("old-id").unwrap());
        assert!(backend.begin("old-id".into()).is_err());
    }
    use std::fs;
    use std::path::Path;

    fn fixture(root: &Path) -> (Arc<DirectoryReport>, AdvancedDuplicateReport) {
        for (name, bytes) in [
            ("a", &b"hello"[..]),
            ("b", &b"hello"[..]),
            ("c", &b"world"[..]),
            ("d", &b"world"[..]),
        ] {
            fs::write(root.join(name), bytes).unwrap();
        }

        let cancellation = ScanCancellation::new();

        let directory = Arc::new(super::super::run_directory_scan(root, &cancellation).unwrap());

        let duplicates = run_duplicate_scan(&directory, &cancellation).unwrap();

        (directory, duplicates)
    }

    #[test]
    fn duplicate_summary_preserves_totals() {
        let root = tempfile::tempdir().unwrap();
        let (_, report) = fixture(root.path());

        let summary = duplicate_summary("duplicate-job", &report);

        assert_eq!(summary["jobId"], "duplicate-job");
        assert_eq!(summary["complete"], true);
        assert_eq!(summary["groupCount"], 2);
        assert_eq!(summary["independentCopies"], 4);
        assert_eq!(summary["scannedFiles"], 4);
        assert_eq!(summary["redundantLogicalBytes"], "10");
        assert_eq!(summary["hashAlgorithm"], "BLAKE3");
        assert_eq!(summary["physicalSavingsGuaranteed"], false);
    }

    #[test]
    fn duplicate_groups_support_pagination() {
        let root = tempfile::tempdir().unwrap();
        let (_, report) = fixture(root.path());

        let first = group_page(&report, 0, 1).unwrap();
        let second = group_page(&report, 1, 1).unwrap();

        assert_eq!(first.len(), 1);
        assert_eq!(second.len(), 1);
        assert_eq!(first[0]["groupIndex"], 0);
        assert_eq!(second[0]["groupIndex"], 1);

        assert!(group_page(&report, 2, 1).unwrap().is_empty());
    }

    #[test]
    fn independent_copies_and_paths_are_paginated() {
        let root = tempfile::tempdir().unwrap();
        let (_, report) = fixture(root.path());

        let copies = copy_page(&report, 0, 0, 10).unwrap();

        assert_eq!(copies.len(), 2);

        let paths = path_page(&report, 0, 0, 0, 10).unwrap();

        assert_eq!(paths.len(), 1);
        assert_eq!(paths[0]["pathIndex"], 0);

        assert_eq!(paths[0]["displayPath"], copies[0]["firstDisplayPath"],);
    }

    #[test]
    fn hard_links_are_not_independent_copies() {
        let root = tempfile::tempdir().unwrap();

        let a = root.path().join("a");
        let alias = root.path().join("alias");

        fs::write(&a, b"hello").unwrap();
        fs::hard_link(&a, &alias).unwrap();

        fs::write(root.path().join("b"), b"hello").unwrap();

        let cancellation = ScanCancellation::new();

        let directory = super::super::run_directory_scan(root.path(), &cancellation).unwrap();

        let report = run_duplicate_scan(&directory, &cancellation).unwrap();

        let copies = copy_page(&report, 0, 0, 10).unwrap();

        assert_eq!(copies.len(), 2);

        let index = copies
            .iter()
            .position(|copy| copy["pathCount"] == 2)
            .unwrap();

        let paths = path_page(&report, 0, index, 0, 10).unwrap();

        assert_eq!(paths.len(), 2);

        assert_eq!(
            duplicate_summary("job", &report)["redundantLogicalBytes"],
            "5",
        );
    }

    #[test]
    fn invalid_indices_and_page_sizes_are_rejected() {
        let root = tempfile::tempdir().unwrap();
        let (_, report) = fixture(root.path());

        assert!(group_page(&report, 0, 0).is_err());

        assert!(group_page(&report, 0, MAX_PAGE_SIZE + 1).is_err());

        assert!(copy_page(&report, usize::MAX, 0, 10).is_err());

        assert!(path_page(&report, 0, usize::MAX, 0, 10).is_err());

        assert!(path_page(&report, 0, 0, 0, 0).is_err());
    }

    #[test]
    fn concurrent_duplicate_jobs_are_rejected() {
        let backend = DuplicateBackend::default();

        let first = backend.begin("first".into()).unwrap();

        assert!(backend.begin("second".into()).is_err());

        drop(first);

        assert!(backend.begin("second".into()).is_ok());
    }

    #[test]
    fn cancellation_is_scoped_to_the_correct_job() {
        let backend = DuplicateBackend::default();
        let job = backend.begin("first".into()).unwrap();

        assert!(!backend.cancel("other").unwrap());
        assert!(!job.cancellation.is_cancelled());

        assert!(backend.cancel("first").unwrap());
        assert!(job.cancellation.is_cancelled());
    }

    #[test]
    fn cancelled_reports_are_not_published() {
        let root = tempfile::tempdir().unwrap();
        let (directory, report) = fixture(root.path());

        let backend = DuplicateBackend::default();
        let job = backend.begin("job".into()).unwrap();

        backend.cancel("job").unwrap();

        assert!(job.finish(&directory, report).is_err());

        assert!(backend.report("job", &directory).is_err());

        assert!(backend.begin("next".into()).is_ok());
    }

    #[test]
    fn duplicate_reports_cannot_cross_directory_sessions() {
        let root = tempfile::tempdir().unwrap();
        let (directory, report) = fixture(root.path());

        let backend = DuplicateBackend::default();
        let job = backend.begin("job".into()).unwrap();

        job.finish(&directory, report).unwrap();

        assert!(backend.report("job", &directory).is_ok());

        let other = Arc::new(
            super::super::run_directory_scan(root.path(), &ScanCancellation::new()).unwrap(),
        );

        assert!(backend.report("job", &other).is_err());

        drop(directory);

        assert!(backend.report("job", &other).is_err());
    }

    #[test]
    fn clearing_reports_preserves_original_files() {
        let root = tempfile::tempdir().unwrap();
        let (directory, report) = fixture(root.path());

        let backend = DuplicateBackend::default();
        let job = backend.begin("job".into()).unwrap();

        job.finish(&directory, report).unwrap();

        assert!(!backend.clear("unknown").unwrap());
        assert!(backend.clear("job").unwrap());

        assert!(backend.report("job", &directory).is_err());

        assert_eq!(fs::read(root.path().join("a")).unwrap(), b"hello",);

        assert_eq!(fs::read(root.path().join("c")).unwrap(), b"world",);

        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 4,);
    }
}
