use super::{
    DirectoryReport, MAX_PAGE_SIZE, MAX_SCAN_ENTRIES, ScanCancellation, ScanLimits, session,
    validate_directory, validate_job_id,
};
use fileworks::core::storage::{
    PhotoSearchLimits, SimilarPhotoReport, find_similar_photos_with_options,
};
use serde_json::{Value, json};
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, OnceLock, Weak};

struct ActivePhotoJob {
    id: String,
    cancellation: Arc<ScanCancellation>,
}

struct StoredPhotos {
    id: String,
    directory: Weak<DirectoryReport>,
    report: Arc<SimilarPhotoReport>,
    comparison: Option<comparison::StoredComparison>,
}

#[derive(Default)]
struct PhotoState {
    used_ids: crate::storage::coordination::UsedIds,
    active: Option<ActivePhotoJob>,
    stored: Option<StoredPhotos>,
}

#[derive(Clone, Default)]
struct PhotoBackend {
    state: Arc<Mutex<PhotoState>>,
}

struct PhotoJob {
    backend: PhotoBackend,
    id: String,
    cancellation: Arc<ScanCancellation>,
}

impl PhotoBackend {
    fn invalidate(&self) -> Result<(), String> {
        let mut state = self.state.lock().map_err(|_| "Storage state unavailable")?;
        if state.active.is_some() {
            return Err("Storage scan still active".into());
        }
        state.stored = None;
        Ok(())
    }

    fn begin(&self, id: String) -> Result<PhotoJob, String> {
        validate_job_id(&id)?;

        let mut state = self.state.lock().map_err(|_| "Photo state unavailable")?;

        if state.active.is_some() {
            return Err("Another photo scan is running".into());
        }

        state.used_ids.reserve(&id)?;

        let cancellation = Arc::new(ScanCancellation::new());

        state.stored = None;

        state.active = Some(ActivePhotoJob {
            id: id.clone(),
            cancellation: Arc::clone(&cancellation),
        });

        Ok(PhotoJob {
            backend: self.clone(),
            id,
            cancellation,
        })
    }

    fn cancel(&self, id: &str) -> Result<bool, String> {
        let state = self.state.lock().map_err(|_| "Photo state unavailable")?;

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
    ) -> Result<Arc<SimilarPhotoReport>, String> {
        let state = self.state.lock().map_err(|_| "Photo state unavailable")?;

        let stored = state
            .stored
            .as_ref()
            .filter(|stored| stored.id == id)
            .ok_or("Photo report unavailable")?;

        let original = stored.directory.upgrade().ok_or("Directory scan expired")?;

        if !Arc::ptr_eq(&original, directory) {
            return Err("Photo report belongs to an older scan".into());
        }

        Ok(Arc::clone(&stored.report))
    }

    fn clear(&self, id: &str) -> Result<bool, String> {
        let mut state = self.state.lock().map_err(|_| "Photo state unavailable")?;

        if state.active.is_some() {
            return Err("Photo scan is still running".into());
        }

        if state.stored.as_ref().is_some_and(|stored| stored.id == id) {
            state.stored = None;
            return Ok(true);
        }

        Ok(false)
    }
}

impl PhotoJob {
    fn finish(
        self,
        directory: &Arc<DirectoryReport>,
        report: SimilarPhotoReport,
    ) -> Result<Value, String> {
        let mut state = self
            .backend
            .state
            .lock()
            .map_err(|_| "Photo state unavailable")?;

        let active = state.active.as_ref().ok_or("Photo job no longer active")?;

        if !Arc::ptr_eq(&active.cancellation, &self.cancellation) {
            return Err("Photo job identity changed".into());
        }

        if self.cancellation.is_cancelled() {
            return Err("Photo scan cancelled".into());
        }

        let summary = photo_summary(&self.id, &report);

        state.stored = Some(StoredPhotos {
            id: self.id.clone(),
            directory: Arc::downgrade(directory),
            report: Arc::new(report),
            comparison: None,
        });

        state.active = None;

        Ok(summary)
    }
}

impl Drop for PhotoJob {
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

fn backend() -> &'static PhotoBackend {
    static BACKEND: OnceLock<PhotoBackend> = OnceLock::new();

    BACKEND.get_or_init(PhotoBackend::default)
}

fn run_photo_scan(
    directory: &DirectoryReport,
    cancellation: &ScanCancellation,
) -> Result<SimilarPhotoReport, String> {
    validate_directory(&directory.root)?;

    let limits = ScanLimits {
        max_visited_entries: NonZeroUsize::new(MAX_SCAN_ENTRIES).unwrap(),
        ..ScanLimits::default()
    };

    find_similar_photos_with_options(
        &directory.root,
        &directory.scan_options,
        limits,
        PhotoSearchLimits::default(),
        cancellation,
    )
    .map_err(|error| error.to_string())
}

fn photo_summary(id: &str, report: &SimilarPhotoReport) -> Value {
    json!({
        "jobId": id,
        "complete": report.is_complete(),
        "scanCompletion":
            format!("{:?}", report.scan_completion),
        "scanComplete": report.scan_complete,
        "photoLimitReached": report.photo_limit_reached,
        "searchStop": format!("{:?}", report.search_stop),
        "photoCount": report.photos.len(),
        "matchCount": report.matches.len(),
        "exactDuplicatesGuaranteed": false,
        "automaticDeletionAllowed": false,
    })
}

fn validate_page(limit: usize) -> Result<(), String> {
    if limit == 0 || limit > MAX_PAGE_SIZE {
        return Err("Invalid photo page size".into());
    }

    Ok(())
}

fn photo_page(
    report: &SimilarPhotoReport,
    offset: usize,
    limit: usize,
) -> Result<Vec<Value>, String> {
    validate_page(limit)?;

    Ok(report
        .photos
        .iter()
        .enumerate()
        .skip(offset)
        .take(limit)
        .map(|(index, photo)| {
            json!({
                "photoIndex": index,
                "path": photo.path.to_str(),
                "displayPath": photo.path.to_string_lossy(),
                "width": photo.width,
                "height": photo.height,
                "logicalBytes": photo.logical_bytes.to_string(),
                "format": format!("{:?}", photo.format),
            })
        })
        .collect())
}

fn match_page(
    report: &SimilarPhotoReport,
    offset: usize,
    limit: usize,
) -> Result<Vec<Value>, String> {
    validate_page(limit)?;

    report
        .matches
        .iter()
        .enumerate()
        .skip(offset)
        .take(limit)
        .map(|(index, item)| {
            if item.first == item.second
                || item.first >= report.photos.len()
                || item.second >= report.photos.len()
                || item.distance > 63
            {
                return Err("Invalid photo match".into());
            }

            Ok(json!({
                "matchIndex": index,
                "firstPhotoIndex": item.first,
                "secondPhotoIndex": item.second,
                "distance": item.distance,
                "hashSimilarityPercent":
                    (1.0 - f64::from(item.distance) / 63.0)
                        * 100.0,
            }))
        })
        .collect()
}

fn current_report(job_id: &str, directory_job_id: &str) -> Result<Arc<SimilarPhotoReport>, String> {
    let directory = session().report(directory_job_id)?;

    backend().report(job_id, &directory)
}

#[tauri::command]
pub async fn storage_scan_similar_photos(
    job_id: String,
    directory_job_id: String,
) -> Result<Value, String> {
    let lease = crate::storage::coordination::photos(true)?;
    let directory = session().report(&directory_job_id)?;
    let job = backend().begin(job_id)?;

    tauri::async_runtime::spawn_blocking(move || {
        let (_lease, job) = (lease, job);
        let report = run_photo_scan(&directory, &job.cancellation)?;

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
pub fn storage_cancel_photo_scan(job_id: String) -> Result<bool, String> {
    backend().cancel(&job_id)
}

#[tauri::command]
pub fn storage_photo_page(
    job_id: String,
    directory_job_id: String,
    offset: usize,
    limit: usize,
) -> Result<Vec<Value>, String> {
    let _lease = crate::storage::coordination::photos(false)?;
    let report = current_report(&job_id, &directory_job_id)?;

    photo_page(&report, offset, limit)
}

#[tauri::command]
pub fn storage_photo_match_page(
    job_id: String,
    directory_job_id: String,
    offset: usize,
    limit: usize,
) -> Result<Vec<Value>, String> {
    let _lease = crate::storage::coordination::photos(false)?;
    let report = current_report(&job_id, &directory_job_id)?;

    match_page(&report, offset, limit)
}

#[tauri::command]
pub fn storage_clear_photo_scan(job_id: String) -> Result<bool, String> {
    let _lease = crate::storage::coordination::photos(true)?;
    backend().clear(&job_id)
}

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
        let backend = PhotoBackend::default();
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
        let backend = PhotoBackend::default();
        let job = backend.begin("old-id".into()).unwrap();
        job.finish(&directory, report).unwrap();
        backend.invalidate().unwrap();
        assert!(!backend.clear("old-id").unwrap());
        assert!(backend.begin("old-id".into()).is_err());
    }
    use std::fs;
    use std::path::Path;

    fn bitmap() -> Vec<u8> {
        let mut bytes = Vec::new();

        let width = 32u32;
        let height = 32u32;
        let pixel_bytes = width * height * 3;
        let file_size = 54 + pixel_bytes;

        bytes.extend_from_slice(b"BM");
        bytes.extend_from_slice(&file_size.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&54u32.to_le_bytes());

        bytes.extend_from_slice(&40u32.to_le_bytes());
        bytes.extend_from_slice(&width.to_le_bytes());
        bytes.extend_from_slice(&height.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&24u16.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&pixel_bytes.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());

        for y in 0..height {
            for x in 0..width {
                let shade = ((x * 4 + y * 3) % 256) as u8;

                bytes.extend_from_slice(&[shade, shade, shade]);
            }
        }

        bytes
    }

    pub(super) fn fixture(root: &Path) -> (Arc<DirectoryReport>, SimilarPhotoReport) {
        let bytes = bitmap();

        fs::write(root.join("first.bmp"), &bytes).unwrap();
        fs::write(root.join("second.bmp"), &bytes).unwrap();

        let cancellation = ScanCancellation::new();

        let directory = Arc::new(super::super::run_directory_scan(root, &cancellation).unwrap());

        let report = run_photo_scan(&directory, &cancellation).unwrap();

        (directory, report)
    }

    #[test]
    fn photo_summary_reports_independent_images() {
        let root = tempfile::tempdir().unwrap();
        let (_, report) = fixture(root.path());

        let summary = photo_summary("photo-job", &report);

        assert_eq!(summary["jobId"], "photo-job");
        assert_eq!(summary["photoCount"], 2);
        assert_eq!(summary["complete"], true);

        assert_eq!(summary["exactDuplicatesGuaranteed"], false,);

        assert_eq!(summary["automaticDeletionAllowed"], false,);
    }

    #[test]
    fn photo_pages_preserve_indices_and_metadata() {
        let root = tempfile::tempdir().unwrap();
        let (_, report) = fixture(root.path());

        let first = photo_page(&report, 0, 1).unwrap();
        let second = photo_page(&report, 1, 1).unwrap();

        assert_eq!(first.len(), 1);
        assert_eq!(second.len(), 1);

        assert_eq!(first[0]["photoIndex"], 0);
        assert_eq!(second[0]["photoIndex"], 1);

        assert_eq!(first[0]["width"], 32);
        assert_eq!(first[0]["height"], 32);

        assert_eq!(first[0]["logicalBytes"], bitmap().len().to_string(),);

        assert_ne!(first[0]["displayPath"], second[0]["displayPath"],);

        assert!(photo_page(&report, 2, 1).unwrap().is_empty());
    }

    #[test]
    fn photo_matches_preserve_similarity_and_indices() {
        let root = tempfile::tempdir().unwrap();
        let (_, report) = fixture(root.path());

        let rows = match_page(&report, 0, 10).unwrap();

        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["matchIndex"], 0);
        assert_eq!(rows[0]["distance"], 0);
        assert_eq!(rows[0]["hashSimilarityPercent"], 100.0);

        assert_ne!(rows[0]["firstPhotoIndex"], rows[0]["secondPhotoIndex"],);
    }

    #[test]
    fn invalid_photo_page_sizes_are_rejected() {
        let root = tempfile::tempdir().unwrap();
        let (_, report) = fixture(root.path());

        assert!(photo_page(&report, 0, 0).is_err());
        assert!(match_page(&report, 0, 0).is_err());

        assert!(photo_page(&report, 0, MAX_PAGE_SIZE + 1,).is_err());

        assert!(match_page(&report, 0, MAX_PAGE_SIZE + 1,).is_err());
    }

    #[test]
    fn concurrent_photo_jobs_are_rejected() {
        let backend = PhotoBackend::default();
        let job = backend.begin("first".into()).unwrap();

        assert!(backend.begin("second".into()).is_err());

        drop(job);

        assert!(backend.begin("second".into()).is_ok());
    }

    #[test]
    fn cancellation_prevents_photo_report_publication() {
        let root = tempfile::tempdir().unwrap();
        let (directory, report) = fixture(root.path());

        let backend = PhotoBackend::default();
        let job = backend.begin("first".into()).unwrap();

        assert!(!backend.cancel("unknown").unwrap());
        assert!(!job.cancellation.is_cancelled());

        assert!(backend.cancel("first").unwrap());
        assert!(job.cancellation.is_cancelled());

        assert!(job.finish(&directory, report).is_err());

        assert!(backend.report("first", &directory).is_err());

        assert!(backend.begin("next".into()).is_ok());
    }

    #[test]
    fn photo_reports_are_bound_to_directory_sessions() {
        let root = tempfile::tempdir().unwrap();
        let (directory, report) = fixture(root.path());

        let backend = PhotoBackend::default();
        let job = backend.begin("first".into()).unwrap();

        job.finish(&directory, report).unwrap();

        assert!(backend.report("first", &directory).is_ok());

        let other = Arc::new(
            super::super::run_directory_scan(root.path(), &ScanCancellation::new()).unwrap(),
        );

        assert!(backend.report("first", &other).is_err());

        drop(directory);

        assert!(backend.report("first", &other).is_err());
    }

    #[test]
    fn clearing_photo_reports_preserves_original_images() {
        let root = tempfile::tempdir().unwrap();
        let (directory, report) = fixture(root.path());

        let backend = PhotoBackend::default();
        let job = backend.begin("first".into()).unwrap();

        job.finish(&directory, report).unwrap();

        assert!(!backend.clear("unknown").unwrap());
        assert!(backend.clear("first").unwrap());

        assert!(backend.report("first", &directory).is_err());

        assert_eq!(fs::read(root.path().join("first.bmp")).unwrap(), bitmap(),);

        assert_eq!(fs::read(root.path().join("second.bmp")).unwrap(), bitmap(),);
    }
}

pub mod comparison;
