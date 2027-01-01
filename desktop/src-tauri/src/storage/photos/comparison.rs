use super::{PhotoBackend, ScanCancellation, SimilarPhotoReport, backend, current_report};
use fileonaut::core::storage::{
    PhotoComparison, PhotoComparisonSide, PhotoSideChoice, compare_photo_match,
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

static NEXT_COMPARISON_ID: AtomicU64 = AtomicU64::new(1);

static COMPARISON_GATE: crate::storage::work::Slot = crate::storage::work::Slot::new();

pub(super) struct StoredComparison {
    id: String,
    match_index: usize,
    data: PhotoComparison,
}

fn next_id() -> Result<String, String> {
    let mut current = NEXT_COMPARISON_ID.load(Ordering::Relaxed);

    loop {
        let next = current.checked_add(1).ok_or("Comparison ID exhausted")?;

        match NEXT_COMPARISON_ID.compare_exchange_weak(
            current,
            next,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => return Ok(current.to_string()),
            Err(actual) => current = actual,
        }
    }
}

fn side_name(side: PhotoSideChoice) -> &'static str {
    match side {
        PhotoSideChoice::First => "First",
        PhotoSideChoice::Second => "Second",
    }
}

fn parse_side(side: &str) -> Result<PhotoSideChoice, String> {
    match side {
        "First" => Ok(PhotoSideChoice::First),
        "Second" => Ok(PhotoSideChoice::Second),
        _ => Err("Invalid photo side".into()),
    }
}

fn side_response(side: &PhotoComparisonSide) -> Value {
    let photo = &side.fingerprint;

    json!({
        "displayPath": photo.path.to_string_lossy(),
        "width": photo.width,
        "height": photo.height,
        "logicalBytes": photo.logical_bytes.to_string(),
        "resolutionPixels":
            side.resolution_pixels().to_string(),
        "format": format!("{:?}", photo.format),
        "preview": {
            "width": side.preview.width,
            "height": side.preview.height,
            "byteLength": side.preview.rgba.len(),
            "format": "RGBA8",
        }
    })
}

fn comparison_response(stored: &StoredComparison) -> Value {
    let comparison = &stored.data;

    json!({
        "comparisonId": stored.id,
        "matchIndex": stored.match_index,
        "first": side_response(&comparison.first),
        "second": side_response(&comparison.second),
        "distance": comparison.distance,
        "hashSimilarityPercent":
            comparison.hash_similarity() * 100.0,
        "sourceReportComplete":
            comparison.source_report_complete,
        "recommendedKeep":
            comparison.recommended_keep.map(side_name),
        "selectedKeep":
            comparison.selected_keep().map(side_name),
        "recommendationBasis": "ResolutionOnly",
        "originalityGuaranteed": false,
        "automaticDeletionAllowed": false,
    })
}

impl PhotoBackend {
    fn publish_comparison(
        &self,
        report: &Arc<SimilarPhotoReport>,
        match_index: usize,
        comparison: PhotoComparison,
    ) -> Result<Value, String> {
        let mut state = self.state.lock().map_err(|_| "Photo state unavailable")?;

        let stored = state
            .stored
            .as_mut()
            .filter(|stored| Arc::ptr_eq(&stored.report, report))
            .ok_or("Photo report changed")?;

        let comparison = StoredComparison {
            id: next_id()?,
            match_index,
            data: comparison,
        };

        let response = comparison_response(&comparison);

        stored.comparison = Some(comparison);

        Ok(response)
    }

    fn with_comparison<T>(
        &self,
        report: &Arc<SimilarPhotoReport>,
        comparison_id: &str,
        operation: impl FnOnce(&mut StoredComparison) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut state = self.state.lock().map_err(|_| "Photo state unavailable")?;

        let stored = state
            .stored
            .as_mut()
            .filter(|stored| Arc::ptr_eq(&stored.report, report))
            .ok_or("Photo report changed")?;

        let comparison = stored
            .comparison
            .as_mut()
            .filter(|comparison| comparison.id == comparison_id)
            .ok_or("Photo comparison expired")?;

        operation(comparison)
    }

    fn preview_bytes(
        &self,
        report: &Arc<SimilarPhotoReport>,
        comparison_id: &str,
        side: PhotoSideChoice,
    ) -> Result<Vec<u8>, String> {
        self.with_comparison(report, comparison_id, |comparison| {
            let preview = match side {
                PhotoSideChoice::First => &comparison.data.first.preview,
                PhotoSideChoice::Second => &comparison.data.second.preview,
            };

            Ok(preview.rgba.clone())
        })
    }

    fn select_photo(
        &self,
        report: &Arc<SimilarPhotoReport>,
        comparison_id: &str,
        side: Option<PhotoSideChoice>,
    ) -> Result<Value, String> {
        self.with_comparison(report, comparison_id, |comparison| {
            match side {
                Some(side) => comparison.data.select_keep(side),
                None => comparison.data.clear_selection(),
            }

            Ok(json!({
                "comparisonId": comparison.id,
                "selectedKeep": comparison.data
                    .selected_keep().map(side_name),
                "automaticDeletionAllowed": false,
            }))
        })
    }

    fn close_comparison(
        &self,
        report: &Arc<SimilarPhotoReport>,
        comparison_id: &str,
    ) -> Result<bool, String> {
        let mut state = self.state.lock().map_err(|_| "Photo state unavailable")?;

        let stored = state
            .stored
            .as_mut()
            .filter(|stored| Arc::ptr_eq(&stored.report, report))
            .ok_or("Photo report changed")?;

        if stored
            .comparison
            .as_ref()
            .is_some_and(|comparison| comparison.id == comparison_id)
        {
            stored.comparison = None;
            return Ok(true);
        }

        Ok(false)
    }
}

#[tauri::command]
pub async fn storage_open_photo_comparison(
    job_id: String,
    directory_job_id: String,
    match_index: usize,
) -> Result<Value, String> {
    let permit = COMPARISON_GATE.enter()?;
    let lease = crate::storage::coordination::photos(false)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (_permit, _lease) = (permit, lease);

        let report = current_report(&job_id, &directory_job_id)?;

        let comparison = compare_photo_match(&report, match_index, &ScanCancellation::new())
            .map_err(|error| error.to_string())?;

        let current = current_report(&job_id, &directory_job_id)?;

        if !Arc::ptr_eq(&current, &report) {
            return Err("Photo report changed".into());
        }

        backend().publish_comparison(&report, match_index, comparison)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn storage_photo_preview(
    job_id: String,
    directory_job_id: String,
    comparison_id: String,
    side: String,
) -> Result<tauri::ipc::Response, String> {
    let _lease = crate::storage::coordination::photos(false)?;
    let side = parse_side(&side)?;

    let report = current_report(&job_id, &directory_job_id)?;

    let bytes = backend().preview_bytes(&report, &comparison_id, side)?;

    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
pub fn storage_select_photo(
    job_id: String,
    directory_job_id: String,
    comparison_id: String,
    side: Option<String>,
) -> Result<Value, String> {
    let _lease = crate::storage::coordination::photos(false)?;
    let side = side.as_deref().map(parse_side).transpose()?;

    let report = current_report(&job_id, &directory_job_id)?;

    backend().select_photo(&report, &comparison_id, side)
}

#[tauri::command]
pub fn storage_close_photo_comparison(
    job_id: String,
    directory_job_id: String,
    comparison_id: String,
) -> Result<bool, String> {
    let _lease = crate::storage::coordination::photos(false)?;
    let report = current_report(&job_id, &directory_job_id)?;

    backend().close_comparison(&report, &comparison_id)
}

#[cfg(test)]
mod tests {
    use super::super::DirectoryReport;
    use super::*;

    fn setup() -> (
        tempfile::TempDir,
        PhotoBackend,
        Arc<DirectoryReport>,
        Arc<SimilarPhotoReport>,
    ) {
        let root = tempfile::tempdir().unwrap();

        let (directory, report) = super::super::tests::fixture(root.path());

        let backend = PhotoBackend::default();

        backend
            .begin("photos".into())
            .unwrap()
            .finish(&directory, report)
            .unwrap();

        let report = backend.report("photos", &directory).unwrap();

        (root, backend, directory, report)
    }

    fn open(backend: &PhotoBackend, report: &Arc<SimilarPhotoReport>) -> Value {
        let comparison = compare_photo_match(report, 0, &ScanCancellation::new()).unwrap();

        backend.publish_comparison(report, 0, comparison).unwrap()
    }

    #[test]
    fn comparison_metadata_preserves_resolution() {
        let (_root, backend, _directory, report) = setup();

        let response = open(&backend, &report);

        assert_eq!(response["matchIndex"], 0);
        assert_eq!(response["distance"], 0);
        assert_eq!(response["hashSimilarityPercent"], 100.0);
        assert_eq!(response["first"]["width"], 32);
        assert_eq!(response["first"]["height"], 32);

        assert_eq!(response["first"]["resolutionPixels"], "1024",);

        assert_eq!(response["first"]["preview"]["format"], "RGBA8",);

        assert!(response["recommendedKeep"].is_null());
        assert!(response["selectedKeep"].is_null());

        assert_eq!(response["automaticDeletionAllowed"], false,);
    }

    #[test]
    fn previews_preserve_exact_rgba_bytes() {
        let (_root, backend, _directory, report) = setup();

        let response = open(&backend, &report);

        let id = response["comparisonId"].as_str().unwrap();

        let first = backend
            .preview_bytes(&report, id, PhotoSideChoice::First)
            .unwrap();

        let second = backend
            .preview_bytes(&report, id, PhotoSideChoice::Second)
            .unwrap();

        assert_eq!(first.len(), 32 * 32 * 4);
        assert_eq!(first, second);

        assert_eq!(response["first"]["preview"]["byteLength"], first.len(),);

        assert!(first.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255));
    }

    #[test]
    fn explicit_selection_can_be_changed_and_cleared() {
        let (_root, backend, _directory, report) = setup();

        let response = open(&backend, &report);
        let id = response["comparisonId"].as_str().unwrap();

        let first = backend
            .select_photo(&report, id, Some(PhotoSideChoice::First))
            .unwrap();

        assert_eq!(first["selectedKeep"], "First");

        let second = backend
            .select_photo(&report, id, Some(PhotoSideChoice::Second))
            .unwrap();

        assert_eq!(second["selectedKeep"], "Second");

        let cleared = backend.select_photo(&report, id, None).unwrap();

        assert!(cleared["selectedKeep"].is_null());

        assert_eq!(cleared["automaticDeletionAllowed"], false,);
    }

    #[test]
    fn invalid_photo_sides_are_rejected() {
        assert_eq!(parse_side("First").unwrap(), PhotoSideChoice::First,);

        assert_eq!(parse_side("Second").unwrap(), PhotoSideChoice::Second,);

        for value in ["", "first", "Third", "../file"] {
            assert!(parse_side(value).is_err());
        }
    }

    #[test]
    fn invalid_matches_cannot_be_opened() {
        let (_root, _backend, _directory, report) = setup();

        assert!(compare_photo_match(&report, usize::MAX, &ScanCancellation::new(),).is_err());
    }

    #[test]
    fn unavailable_photos_cannot_be_compared() {
        let (_root, _backend, _directory, report) = setup();

        std::fs::remove_file(&report.photos[0].path).unwrap();

        assert!(compare_photo_match(&report, 0, &ScanCancellation::new(),).is_err());
    }

    #[test]
    fn replaced_comparison_ids_are_rejected() {
        let (_root, backend, _directory, report) = setup();

        let first = open(&backend, &report);
        let second = open(&backend, &report);

        let old = first["comparisonId"].as_str().unwrap();
        let current = second["comparisonId"].as_str().unwrap();

        assert_ne!(old, current);

        assert!(
            backend
                .preview_bytes(&report, old, PhotoSideChoice::First,)
                .is_err()
        );

        assert!(
            backend
                .select_photo(&report, old, Some(PhotoSideChoice::First),)
                .is_err()
        );

        assert!(!backend.close_comparison(&report, old).unwrap());

        assert!(
            backend
                .preview_bytes(&report, current, PhotoSideChoice::First,)
                .is_ok()
        );
    }

    #[test]
    fn closing_and_clearing_release_comparison_data() {
        let (root, backend, _directory, report) = setup();

        let original = std::fs::read(root.path().join("first.bmp")).unwrap();

        let response = open(&backend, &report);
        let id = response["comparisonId"].as_str().unwrap();

        assert!(backend.close_comparison(&report, id).unwrap());

        assert!(
            backend
                .preview_bytes(&report, id, PhotoSideChoice::First,)
                .is_err()
        );

        let response = open(&backend, &report);
        let id = response["comparisonId"].as_str().unwrap();

        let pending = compare_photo_match(&report, 0, &ScanCancellation::new()).unwrap();

        assert!(backend.clear("photos").unwrap());

        assert!(
            backend
                .preview_bytes(&report, id, PhotoSideChoice::First,)
                .is_err()
        );

        assert!(backend.publish_comparison(&report, 0, pending,).is_err());

        assert_eq!(
            std::fs::read(root.path().join("first.bmp"),).unwrap(),
            original,
        );

        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 2,);
    }
}
