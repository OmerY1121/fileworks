use fileonaut::core::storage::{
    PhotoSearchLimits, PhotoSearchStop, ScanCancellation, ScanLimits, SimilarPhotoReport,
    find_similar_photos,
};
use image::{GrayImage, Luma};
use std::fs;
use std::num::NonZeroUsize;
use std::path::Path;
use tempfile::tempdir;

fn fixture(size: u32) -> GrayImage {
    GrayImage::from_fn(size, size, |x, y| {
        let x = (f64::from(x) + 0.5) / f64::from(size);
        let y = (f64::from(y) + 0.5) / f64::from(size);

        let mut value = 128.0;

        for v in 0..8 {
            for u in 0..8 {
                let index = v * 8 + u;

                if index == 0 {
                    continue;
                }

                let amplitude = if index & 1 == 1 && index != 63 {
                    2.5
                } else {
                    -1.0
                };

                value += amplitude
                    * (std::f64::consts::PI * f64::from(u) * x).cos()
                    * (std::f64::consts::PI * f64::from(v) * y).cos();
            }
        }

        Luma([value.round().clamp(0.0, 255.0) as u8])
    })
}

fn save_photo(root: &Path, name: &str) {
    fixture(64).save(root.join(name)).unwrap();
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

#[test]
fn supports_all_four_image_formats() {
    let root = tempdir().unwrap();

    let rgb = image::DynamicImage::ImageLuma8(fixture(64)).to_rgb8();

    for name in ["a.jpg", "b.png", "c.bmp", "d.webp"] {
        rgb.save(root.path().join(name)).unwrap();
    }

    let report = analyze(root.path());

    assert!(report.is_complete());
    assert_eq!(report.photos.len(), 4);
    assert_eq!(report.decode_errors, 0);

    for photo in &report.photos {
        assert_eq!(photo.width, 64);
        assert_eq!(photo.height, 64);
    }
}

#[test]
fn detects_resized_and_recompressed_images() {
    let root = tempdir().unwrap();

    fixture(128).save(root.path().join("original.png")).unwrap();

    let jpeg = fs::File::create(root.path().join("compressed.jpg")).unwrap();

    let image = image::DynamicImage::ImageLuma8(fixture(256));

    image::codecs::jpeg::JpegEncoder::new_with_quality(jpeg, 80)
        .encode_image(&image)
        .unwrap();

    let report = analyze(root.path());

    assert_eq!(report.photos.len(), 2);
    assert_eq!(report.matches.len(), 1);
    assert!(report.matches[0].distance <= 7);
}

#[test]
fn distinguishes_different_visual_patterns() {
    let root = tempdir().unwrap();

    let original = fixture(128);

    let inverted = GrayImage::from_fn(128, 128, |x, y| Luma([255 - original.get_pixel(x, y).0[0]]));

    original.save(root.path().join("a.png")).unwrap();
    inverted.save(root.path().join("b.png")).unwrap();

    let report = analyze(root.path());

    assert_eq!(report.photos.len(), 2);
    assert!(report.matches.is_empty());
}

#[test]
fn corrupted_images_do_not_abort_other_results() {
    let root = tempdir().unwrap();

    save_photo(root.path(), "a.png");
    save_photo(root.path(), "b.png");

    fs::write(root.path().join("broken.jpg"), b"invalid image content").unwrap();

    let report = analyze(root.path());

    assert_eq!(report.photos.len(), 2);
    assert_eq!(report.matches.len(), 1);
    assert_eq!(report.decode_errors, 1);
    assert_eq!(report.issues.len(), 1);
    assert!(!report.is_complete());
}

#[test]
fn oversized_image_files_are_rejected() {
    let root = tempdir().unwrap();

    let file = fs::File::create(root.path().join("large.png")).unwrap();

    file.set_len(64 * 1024 * 1024 + 1).unwrap();

    let report = analyze(root.path());

    assert!(report.photos.is_empty());
    assert_eq!(report.decode_errors, 1);
    assert!(!report.is_complete());
}

#[test]
fn excessive_image_dimensions_are_rejected() {
    let root = tempdir().unwrap();

    GrayImage::new(8193, 1)
        .save(root.path().join("wide.png"))
        .unwrap();

    let report = analyze(root.path());

    assert!(report.photos.is_empty());
    assert_eq!(report.decode_errors, 1);
}

#[test]
fn unrelated_file_types_are_not_decoded() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("a.txt"), b"document").unwrap();
    fs::write(root.path().join("b.pdf"), b"document").unwrap();

    save_photo(root.path(), "photo.png");

    let report = analyze(root.path());

    assert!(report.is_complete());
    assert_eq!(report.attempted_photos, 1);
    assert_eq!(report.photos.len(), 1);
}

#[test]
fn hard_links_are_not_separate_photo_copies() {
    let root = tempdir().unwrap();

    save_photo(root.path(), "a.png");

    fs::hard_link(root.path().join("a.png"), root.path().join("alias.png")).unwrap();

    save_photo(root.path(), "b.png");

    let report = analyze(root.path());

    assert_eq!(report.photos.len(), 2);
    assert_eq!(report.skipped_aliases, 1);
    assert_eq!(report.matches.len(), 1);
}

#[test]
fn photo_limit_marks_report_incomplete() {
    let root = tempdir().unwrap();

    for name in ["a.png", "b.png", "c.png"] {
        save_photo(root.path(), name);
    }

    let report = find_similar_photos(
        root.path(),
        ScanLimits::default(),
        PhotoSearchLimits {
            max_photos: 2,
            ..Default::default()
        },
        &ScanCancellation::new(),
    )
    .unwrap();

    assert_eq!(report.photos.len(), 2);
    assert!(report.photo_limit_reached);
    assert!(!report.is_complete());
}

#[test]
fn cancelled_photo_analysis_returns_no_matches() {
    let root = tempdir().unwrap();

    save_photo(root.path(), "a.png");
    save_photo(root.path(), "b.png");

    let cancellation = ScanCancellation::new();
    cancellation.cancel();

    let report = find_similar_photos(
        root.path(),
        ScanLimits::default(),
        PhotoSearchLimits::default(),
        &cancellation,
    )
    .unwrap();

    assert!(report.matches.is_empty());
    assert_eq!(report.search_stop, PhotoSearchStop::Cancelled);
    assert!(!report.is_complete());
}

#[test]
fn incomplete_scan_status_is_preserved() {
    let root = tempdir().unwrap();

    save_photo(root.path(), "a.png");
    save_photo(root.path(), "b.png");

    let report = find_similar_photos(
        root.path(),
        ScanLimits {
            max_visited_entries: NonZeroUsize::new(1).unwrap(),
            ..Default::default()
        },
        PhotoSearchLimits::default(),
        &ScanCancellation::new(),
    )
    .unwrap();

    assert!(!report.scan_complete);
    assert!(!report.is_complete());
    assert_eq!(report.photos.len(), 1);
}

#[test]
fn results_are_deterministic_and_read_only() {
    let root = tempdir().unwrap();

    save_photo(root.path(), "a.png");
    save_photo(root.path(), "b.png");

    let before = fs::read(root.path().join("a.png")).unwrap();

    let first = analyze(root.path());
    let second = analyze(root.path());

    assert_eq!(first.photos, second.photos);
    assert_eq!(first.matches, second.matches);
    assert_eq!(first.matches.len(), 1);
    assert_eq!(first.matches[0].distance, 0);

    assert_eq!(fs::read(root.path().join("a.png")).unwrap(), before,);
}

#[test]
fn malformed_image_burst_respects_issue_and_attempt_limits() {
    let root = tempdir().unwrap();
    for index in 0..32 {
        fs::write(
            root.path().join(format!("bad-{index}.png")),
            b"\x89PNG\r\n\x1a\n",
        )
        .unwrap();
    }
    let report = find_similar_photos(
        root.path(),
        ScanLimits {
            max_recorded_issues: NonZeroUsize::new(3).unwrap(),
            ..ScanLimits::default()
        },
        PhotoSearchLimits {
            max_photos: 12,
            ..PhotoSearchLimits::default()
        },
        &ScanCancellation::new(),
    )
    .unwrap();
    assert_eq!(report.attempted_photos, 12);
    assert_eq!(report.decode_errors, 12);
    assert_eq!(report.issues.len(), 3);
    assert!(report.photo_limit_reached);
    assert!(!report.is_complete());
    assert!(report.photos.is_empty());
    assert!(report.matches.is_empty());
}
