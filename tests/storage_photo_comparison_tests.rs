use fileworks::core::storage::{
    PhotoComparison, PhotoSearchLimits, PhotoSideChoice, ScanCancellation, ScanLimits,
    SimilarPhotoReport, compare_photo_match, find_similar_photos,
};
use image::{GrayImage, ImageFormat, Luma};
use std::fs;
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};
use tempfile::tempdir;

fn save_photo(path: &Path, width: u32, height: u32) {
    GrayImage::from_pixel(width, height, Luma([90]))
        .save(path)
        .unwrap();
}

fn analyze(root: &Path) -> SimilarPhotoReport {
    find_similar_photos(
        root,
        ScanLimits::default(),
        PhotoSearchLimits::default(),
        &ScanCancellation::new(),
    )
    .unwrap()
}

fn pair(root: &Path) -> SimilarPhotoReport {
    save_photo(&root.join("a.png"), 120, 80);
    save_photo(&root.join("b.png"), 240, 160);

    let report = analyze(root);

    assert_eq!(report.matches.len(), 1);

    report
}

fn compare(report: &SimilarPhotoReport) -> PhotoComparison {
    compare_photo_match(report, 0, &ScanCancellation::new()).unwrap()
}

#[test]
fn preview_is_bounded_and_preserves_aspect_ratio() {
    let root = tempdir().unwrap();

    save_photo(&root.path().join("a.png"), 900, 600);
    save_photo(&root.path().join("b.png"), 450, 300);

    let report = analyze(root.path());
    let comparison = compare(&report);

    let preview = &comparison.first.preview;

    assert_eq!(preview.width, 512);
    assert!(preview.height <= 512);

    assert!((f64::from(preview.width) / f64::from(preview.height) - 1.5).abs() < 0.01);

    assert_eq!(
        preview.rgba.len(),
        preview.width as usize * preview.height as usize * 4,
    );
}

#[test]
fn small_photos_are_not_upscaled() {
    let root = tempdir().unwrap();
    let report = pair(root.path());
    let comparison = compare(&report);

    assert_eq!(comparison.first.preview.width, 120);
    assert_eq!(comparison.first.preview.height, 80);
    assert_eq!(comparison.first.preview.rgba.len(), 120 * 80 * 4,);
}

#[test]
fn exposes_actual_photo_metadata() {
    let root = tempdir().unwrap();
    let report = pair(root.path());
    let comparison = compare(&report);

    let photo = &comparison.first.fingerprint;

    assert_eq!(photo.format, ImageFormat::Png);
    assert_eq!(comparison.first.resolution_pixels(), 9600);
    assert!(photo.modified.is_some());

    assert_eq!(
        photo.logical_bytes,
        fs::metadata(&photo.path).unwrap().len(),
    );
}

#[test]
fn detects_format_from_content_not_extension() {
    let root = tempdir().unwrap();

    save_photo(&root.path().join("a.png"), 120, 80);
    save_photo(&root.path().join("b.png"), 120, 80);

    fs::rename(root.path().join("b.png"), root.path().join("b.jpg")).unwrap();

    let report = analyze(root.path());
    let comparison = compare(&report);

    assert_eq!(comparison.second.fingerprint.format, ImageFormat::Png,);
}

#[test]
fn recommends_higher_resolution_photo() {
    let root = tempdir().unwrap();
    let report = pair(root.path());
    let comparison = compare(&report);

    assert_eq!(comparison.recommended_keep, Some(PhotoSideChoice::Second),);

    assert_eq!(comparison.selected_keep(), None);
}

#[test]
fn equal_resolutions_have_no_automatic_preference() {
    let root = tempdir().unwrap();

    save_photo(&root.path().join("a.png"), 120, 80);
    save_photo(&root.path().join("b.png"), 120, 80);

    let report = analyze(root.path());
    let comparison = compare(&report);

    assert_eq!(comparison.recommended_keep, None);
}

#[test]
fn different_aspect_ratios_have_no_preference() {
    let root = tempdir().unwrap();

    save_photo(&root.path().join("a.png"), 120, 80);
    save_photo(&root.path().join("b.png"), 240, 240);

    let report = analyze(root.path());
    let comparison = compare(&report);

    assert_eq!(comparison.recommended_keep, None);
}

#[test]
fn user_can_override_and_clear_recommendation() {
    let root = tempdir().unwrap();
    let report = pair(root.path());
    let mut comparison = compare(&report);

    comparison.select_keep(PhotoSideChoice::First);

    assert_eq!(comparison.selected_keep(), Some(PhotoSideChoice::First),);

    comparison.select_keep(PhotoSideChoice::Second);

    assert_eq!(comparison.selected_keep(), Some(PhotoSideChoice::Second),);

    comparison.clear_selection();

    assert_eq!(comparison.selected_keep(), None);
}

#[test]
fn rejects_unknown_match_index() {
    let root = tempdir().unwrap();
    let report = pair(root.path());

    assert!(compare_photo_match(&report, 99, &ScanCancellation::new(),).is_err());
}

#[test]
fn rejects_invalid_photo_index() {
    let root = tempdir().unwrap();
    let mut report = pair(root.path());

    report.matches[0].second = 99;

    assert!(compare_photo_match(&report, 0, &ScanCancellation::new(),).is_err());
}

#[test]
fn rejects_comparison_with_same_photo() {
    let root = tempdir().unwrap();
    let mut report = pair(root.path());

    report.matches[0].second = report.matches[0].first;

    assert!(compare_photo_match(&report, 0, &ScanCancellation::new(),).is_err());
}

#[test]
fn rejects_inconsistent_similarity_distance() {
    let root = tempdir().unwrap();
    let mut report = pair(root.path());

    report.matches[0].distance = 1;

    assert!(compare_photo_match(&report, 0, &ScanCancellation::new(),).is_err());
}

#[test]
fn removed_photo_is_rejected() {
    let root = tempdir().unwrap();
    let report = pair(root.path());

    fs::remove_file(&report.photos[0].path).unwrap();

    assert!(compare_photo_match(&report, 0, &ScanCancellation::new(),).is_err());
}

#[test]
fn changed_photo_timestamp_is_rejected() {
    let root = tempdir().unwrap();
    let report = pair(root.path());

    let file = fs::OpenOptions::new()
        .write(true)
        .open(&report.photos[0].path)
        .unwrap();

    file.set_times(
        fs::FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(1_600_000_000)),
    )
    .unwrap();

    drop(file);

    assert!(compare_photo_match(&report, 0, &ScanCancellation::new(),).is_err());
}

#[test]
fn cancelled_comparison_is_rejected() {
    let root = tempdir().unwrap();
    let report = pair(root.path());

    let cancellation = ScanCancellation::new();
    cancellation.cancel();

    assert!(compare_photo_match(&report, 0, &cancellation,).is_err());
}

#[test]
fn incomplete_status_is_preserved_and_files_remain_unchanged() {
    let root = tempdir().unwrap();
    let mut report = pair(root.path());

    report.scan_complete = false;

    let a = fs::read(&report.photos[0].path).unwrap();
    let b = fs::read(&report.photos[1].path).unwrap();

    let mut comparison = compare(&report);

    assert!(!comparison.source_report_complete);
    assert_eq!(comparison.hash_similarity(), 1.0);

    comparison.select_keep(PhotoSideChoice::First);

    assert_eq!(fs::read(&report.photos[0].path).unwrap(), a,);

    assert_eq!(fs::read(&report.photos[1].path).unwrap(), b,);
}

#[test]
fn rejects_stale_exact_content_fingerprint_even_with_same_perceptual_hash() {
    let root = tempdir().unwrap();
    let mut report = pair(root.path());
    let index = report.matches[0].first;
    report.photos[index].content_hash[0] ^= 1;
    assert!(compare_photo_match(&report, 0, &ScanCancellation::new()).is_err());
}

#[test]
fn exact_content_fingerprints_match_actual_image_bytes() {
    let root = tempdir().unwrap();
    let report = pair(root.path());
    for photo in &report.photos {
        let bytes = fs::read(&photo.path).unwrap();
        assert_eq!(&photo.content_hash, blake3::hash(&bytes).as_bytes());
    }
}
