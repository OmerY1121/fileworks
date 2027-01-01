use fileonaut::core::compare_merge::{
    CompareContext, CompareError, CompareLimits, CompareMode, CompareOptions, ImageCompareOptions,
    ImageComparison, compare_images,
};
use fileonaut::core::storage::ScanCancellation;
use image::{ImageBuffer, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use std::fs;
use std::path::Path;
use tempfile::TempDir;

fn context() -> CompareContext {
    CompareContext::new(CompareOptions::default(), ScanCancellation::new())
}
fn paths() -> (TempDir, std::path::PathBuf, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    (dir, root.join("a.png"), root.join("b.png"))
}
fn solid(path: &Path, width: u32, height: u32, color: [u8; 4]) {
    RgbaImage::from_pixel(width, height, Rgba(color))
        .save(path)
        .unwrap();
}
fn compare(a: &Path, b: &Path) -> ImageComparison {
    compare_images(a, b, ImageCompareOptions::default(), &mut context()).unwrap()
}
#[test]
fn identical_pixels_and_zero_map() {
    let (_dir, a, b) = paths();
    solid(&a, 3, 2, [1, 2, 3, 255]);
    fs::copy(&a, &b).unwrap();
    let r = compare(&a, &b);
    assert!(r.pixel_equivalent());
    let p = r.pixels.unwrap();
    assert_eq!(p.total_pixels, 6);
    assert_eq!(p.different_fraction(), 0.0);
    assert_eq!(p.max_channel_delta, 0);
    assert!(
        p.map
            .unwrap()
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [0, 0, 0, 255])
    );
}
#[test]
fn one_pixel_changed_and_exact_map_coordinates() {
    let (_dir, a, b) = paths();
    solid(&a, 3, 2, [0, 0, 0, 255]);
    let mut img = RgbaImage::from_pixel(3, 2, Rgba([0, 0, 0, 255]));
    img.put_pixel(2, 1, Rgba([0, 255, 0, 255]));
    img.save(&b).unwrap();
    let p = compare(&a, &b).pixels.unwrap();
    assert_eq!(p.different_pixels, 1);
    assert_eq!(p.different_fraction(), 1.0 / 6.0);
    assert_eq!(p.max_channel_delta, 65535);
    let map = p.map.unwrap();
    assert_eq!((map.width, map.height), (3, 2));
    assert_eq!(&map.rgba[20..24], &[255, 0, 0, 255]);
    assert_eq!(&map.rgba[0..4], &[0, 0, 0, 255]);
}
#[test]
fn alpha_channel_is_compared() {
    let (_dir, a, b) = paths();
    solid(&a, 1, 1, [1, 2, 3, 255]);
    solid(&b, 1, 1, [1, 2, 3, 254]);
    let p = compare(&a, &b).pixels.unwrap();
    assert_eq!(p.different_pixels, 1);
    assert_eq!(p.max_channel_delta, 257);
    assert_eq!(p.map.unwrap().rgba[0], 1);
}
#[test]
fn transparent_rgb_is_compared_as_stored() {
    let (_dir, a, b) = paths();
    solid(&a, 1, 1, [1, 2, 3, 0]);
    solid(&b, 1, 1, [2, 2, 3, 0]);
    assert!(!compare(&a, &b).pixel_equivalent());
}
#[test]
fn unequal_resolution_has_no_pixel_result() {
    let (_dir, a, b) = paths();
    solid(&a, 2, 3, [1, 2, 3, 255]);
    solid(&b, 3, 2, [1, 2, 3, 255]);
    let r = compare(&a, &b);
    assert!(r.metadata_changes.resolution);
    assert!(r.pixels.is_none());
    assert!(!r.pixel_equivalent());
}
#[test]
fn image_format_from_content_and_format_independent_pixels() {
    let (_dir, a, b) = paths();
    let rgb = RgbImage::from_pixel(4, 3, Rgb([30, 50, 70]));
    rgb.save(&a).unwrap();
    rgb.save_with_format(&b, ImageFormat::Bmp).unwrap();
    let r = compare(&a, &b);
    assert_eq!(r.left.format, ImageFormat::Png);
    assert_eq!(r.right.format, ImageFormat::Bmp);
    assert!(r.metadata_changes.format);
    assert!(r.pixel_equivalent());
}
#[test]
fn metadata_reports_size_and_modified_time() {
    let (_dir, a, b) = paths();
    solid(&a, 2, 2, [0, 0, 0, 255]);
    solid(&b, 4, 4, [0, 0, 0, 255]);
    let r = compare(&a, &b);
    assert_eq!(r.left.file_bytes, fs::metadata(&a).unwrap().len());
    assert_eq!(
        r.right.modified,
        fs::metadata(&b).unwrap().modified().unwrap()
    );
    assert_eq!(
        r.metadata_changes.file_bytes,
        r.left.file_bytes != r.right.file_bytes
    );
    assert_eq!(
        r.metadata_changes.modified,
        r.left.modified != r.right.modified
    );
}
#[test]
fn rgb_and_rgba_opaque_pixels_equivalent() {
    let (_dir, a, b) = paths();
    RgbImage::from_pixel(2, 2, Rgb([1, 2, 3])).save(&a).unwrap();
    solid(&b, 2, 2, [1, 2, 3, 255]);
    let r = compare(&a, &b);
    assert!(r.metadata_changes.color);
    assert!(r.pixel_equivalent());
}
#[test]
fn sixteen_bit_precision_is_preserved() {
    let (_dir, a, b) = paths();
    ImageBuffer::from_pixel(1, 1, Rgba([1000u16, 0, 0, 65535]))
        .save(&a)
        .unwrap();
    ImageBuffer::from_pixel(1, 1, Rgba([1001u16, 0, 0, 65535]))
        .save(&b)
        .unwrap();
    let p = compare(&a, &b).pixels.unwrap();
    assert_eq!(p.max_channel_delta, 1);
    assert_eq!(p.different_pixels, 1);
    assert_eq!(p.map.unwrap().rgba[0], 1);
}
#[test]
fn mixed_bit_depth_normalization() {
    let (_dir, a, b) = paths();
    solid(&a, 1, 1, [1, 2, 3, 255]);
    ImageBuffer::from_pixel(1, 1, Rgba([257u16, 514, 771, 65535]))
        .save(&b)
        .unwrap();
    assert!(compare(&a, &b).pixel_equivalent());
}
#[test]
fn bounded_map_preserves_isolated_difference() {
    let (_dir, a, b) = paths();
    solid(&a, 1024, 4, [0, 0, 0, 255]);
    let mut img = RgbaImage::from_pixel(1024, 4, Rgba([0, 0, 0, 255]));
    img.put_pixel(1023, 3, Rgba([255, 0, 0, 255]));
    img.save(&b).unwrap();
    let p = compare(&a, &b).pixels.unwrap();
    assert_eq!(p.different_pixels, 1);
    let m = p.map.unwrap();
    assert_eq!((m.width, m.height), (512, 2));
    assert_eq!(m.rgba[(512 * 2 - 1) * 4], 255);
}
#[test]
fn map_can_be_disabled() {
    let (_dir, a, b) = paths();
    solid(&a, 1, 1, [0, 0, 0, 255]);
    solid(&b, 1, 1, [255, 0, 0, 255]);
    let r = compare_images(
        &a,
        &b,
        ImageCompareOptions {
            difference_map: false,
        },
        &mut context(),
    )
    .unwrap();
    let p = r.pixels.unwrap();
    assert_eq!(p.different_pixels, 1);
    assert!(p.map.is_none());
}
#[test]
fn all_pixels_changed_counted_without_per_pixel_records() {
    let (_dir, a, b) = paths();
    solid(&a, 10, 10, [0, 0, 0, 255]);
    solid(&b, 10, 10, [255, 255, 255, 255]);
    let mut c = CompareContext::new(
        CompareOptions {
            mode: CompareMode::Content,
            limits: CompareLimits::new(2, 1, 1024 * 1024).unwrap(),
        },
        ScanCancellation::new(),
    );
    let p = compare_images(&a, &b, ImageCompareOptions::default(), &mut c)
        .unwrap()
        .pixels
        .unwrap();
    assert_eq!(p.different_pixels, 100);
    assert_eq!(c.progress().differences_recorded, 1);
}
#[test]
fn unsupported_or_corrupt_image_rejected() {
    let (_dir, a, b) = paths();
    solid(&b, 1, 1, [0, 0, 0, 255]);
    for bytes in [
        &b"not an image"[..],
        &b"\x89PNG\r\n\x1a\n"[..],
        &b"GIF89a"[..],
    ] {
        fs::write(&a, bytes).unwrap();
        assert!(matches!(
            compare_images(&a, &b, ImageCompareOptions::default(), &mut context()),
            Err(CompareError::InvalidInput(_))
        ));
    }
}
#[test]
fn compressed_size_limit_before_reads() {
    let (_dir, a, b) = paths();
    fs::File::create(&a)
        .unwrap()
        .set_len(64 * 1024 * 1024 + 1)
        .unwrap();
    solid(&b, 1, 1, [0, 0, 0, 255]);
    let mut c = context();
    assert!(matches!(
        compare_images(&a, &b, ImageCompareOptions::default(), &mut c),
        Err(CompareError::LimitExceeded(_))
    ));
    assert_eq!(c.progress().bytes_read, 0);
}
#[test]
fn read_budget_preflight_and_accounting() {
    let (_dir, a, b) = paths();
    solid(&a, 1, 1, [0, 0, 0, 255]);
    fs::copy(&a, &b).unwrap();
    let total = fs::metadata(&a).unwrap().len() * 2;
    let mut c = CompareContext::new(
        CompareOptions {
            mode: CompareMode::Content,
            limits: CompareLimits::new(2, 1, total - 1).unwrap(),
        },
        ScanCancellation::new(),
    );
    assert!(matches!(
        compare_images(&a, &b, ImageCompareOptions::default(), &mut c),
        Err(CompareError::LimitExceeded(_))
    ));
    assert_eq!(c.progress().bytes_read, 0);
    let mut c = context();
    compare_images(&a, &b, ImageCompareOptions::default(), &mut c).unwrap();
    assert_eq!(c.progress().bytes_read, total);
}
#[test]
fn pre_cancelled_image_comparison() {
    let cancel = ScanCancellation::new();
    cancel.cancel();
    let mut c = CompareContext::new(CompareOptions::default(), cancel);
    assert!(matches!(
        compare_images("missing", "missing", ImageCompareOptions::default(), &mut c),
        Err(CompareError::Cancelled)
    ));
    assert_eq!(c.progress().entries_seen, 0);
}
#[test]
fn metadata_mode_not_misrepresented_as_pixel_equality() {
    let mut c = CompareContext::new(
        CompareOptions {
            mode: CompareMode::Metadata,
            limits: CompareLimits::default(),
        },
        ScanCancellation::new(),
    );
    assert!(matches!(
        compare_images("a", "b", ImageCompareOptions::default(), &mut c),
        Err(CompareError::InvalidInput(_))
    ));
}
#[test]
fn comparison_does_not_modify_inputs() {
    let (_dir, a, b) = paths();
    solid(&a, 2, 2, [1, 2, 3, 255]);
    solid(&b, 2, 2, [2, 2, 3, 255]);
    let before = (fs::read(&a).unwrap(), fs::read(&b).unwrap());
    compare(&a, &b);
    assert_eq!(before, (fs::read(&a).unwrap(), fs::read(&b).unwrap()));
}
#[test]
fn oversized_pixel_count_rejected_before_full_decode() {
    // Rewrite the IHDR of a small valid grayscale PNG; the image data remains small.
    // Correct CRC ensures the decoder can read dimensions without decoding the pixel payload.
    let (_dir, a, b) = paths();
    image::GrayImage::new(1, 1).save(&a).unwrap();
    fs::copy(&a, &b).unwrap();
    let mut bytes = fs::read(&a).unwrap();
    bytes[16..20].copy_from_slice(&4001u32.to_be_bytes());
    bytes[20..24].copy_from_slice(&4000u32.to_be_bytes());
    let mut crc = 0xffff_ffffu32;
    for byte in &bytes[12..29] {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    bytes[29..33].copy_from_slice(&(!crc).to_be_bytes());
    fs::write(&a, bytes).unwrap();
    assert!(matches!(
        compare_images(&a, &b, ImageCompareOptions::default(), &mut context()),
        Err(CompareError::LimitExceeded(_))
    ));
}
