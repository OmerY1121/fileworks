use super::similar_photos::reload_photo;
use super::{
    MAX_PHOTO_DISTANCE, PhotoFingerprint, ScanCancellation, SimilarPhotoReport,
    photo_hamming_distance,
};
use std::io;

pub const MAX_PREVIEW_DIMENSION: u32 = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhotoSideChoice {
    First,
    Second,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PhotoPreview {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhotoComparisonSide {
    pub fingerprint: PhotoFingerprint,
    pub preview: PhotoPreview,
}

impl PhotoComparisonSide {
    pub fn resolution_pixels(&self) -> u64 {
        u64::from(self.fingerprint.width) * u64::from(self.fingerprint.height)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhotoComparison {
    pub first: PhotoComparisonSide,
    pub second: PhotoComparisonSide,
    pub distance: u32,
    pub source_report_complete: bool,
    pub recommended_keep: Option<PhotoSideChoice>,
    selected_keep: Option<PhotoSideChoice>,
}

impl PhotoComparison {
    pub fn hash_similarity(&self) -> f64 {
        1.0 - f64::from(self.distance) / 63.0
    }

    /// Record an explicit user preference.
    /// Does not authorize removal of the other photo.
    pub fn select_keep(&mut self, side: PhotoSideChoice) {
        self.selected_keep = Some(side);
    }

    pub fn clear_selection(&mut self) {
        self.selected_keep = None;
    }

    pub fn selected_keep(&self) -> Option<PhotoSideChoice> {
        self.selected_keep
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn check_cancel(cancellation: &ScanCancellation) -> io::Result<()> {
    if cancellation.is_cancelled() {
        return Err(io::Error::other("Photo comparison cancelled"));
    }

    Ok(())
}

fn build_side(
    fingerprint: &PhotoFingerprint,
    cancellation: &ScanCancellation,
) -> io::Result<PhotoComparisonSide> {
    check_cancel(cancellation)?;

    let image = reload_photo(fingerprint, cancellation)?;

    let image = if image.width() > MAX_PREVIEW_DIMENSION || image.height() > MAX_PREVIEW_DIMENSION {
        image.thumbnail(MAX_PREVIEW_DIMENSION, MAX_PREVIEW_DIMENSION)
    } else {
        image
    };

    let rgba = image.into_rgba8();

    let width = rgba.width();
    let height = rgba.height();

    check_cancel(cancellation)?;

    Ok(PhotoComparisonSide {
        fingerprint: fingerprint.clone(),
        preview: PhotoPreview {
            width,
            height,
            rgba: rgba.into_raw(),
        },
    })
}

/// Resolution-based suggestion, not an originality
/// or visual quality guarantee.
fn resolution_preference(
    first: &PhotoFingerprint,
    second: &PhotoFingerprint,
) -> Option<PhotoSideChoice> {
    let left = u128::from(first.width) * u128::from(second.height);

    let right = u128::from(second.width) * u128::from(first.height);

    // Avoid recommending a cropped or differently
    // proportioned photo solely because it is larger.
    if left.abs_diff(right) * 100 > left.max(right) * 2 {
        return None;
    }

    if first.width >= second.width
        && first.height >= second.height
        && (first.width > second.width || first.height > second.height)
    {
        Some(PhotoSideChoice::First)
    } else if second.width >= first.width
        && second.height >= first.height
        && (second.width > first.width || second.height > first.height)
    {
        Some(PhotoSideChoice::Second)
    } else {
        None
    }
}

/// Load a selected match from an existing report.
/// Both photos are checked again before comparison.
/// No files are modified.
pub fn compare_photo_match(
    report: &SimilarPhotoReport,
    match_index: usize,
    cancellation: &ScanCancellation,
) -> io::Result<PhotoComparison> {
    check_cancel(cancellation)?;

    let matched = report
        .matches
        .get(match_index)
        .ok_or_else(|| invalid("Unknown photo match"))?;

    let first = report
        .photos
        .get(matched.first)
        .ok_or_else(|| invalid("Invalid first photo index"))?;

    let second = report
        .photos
        .get(matched.second)
        .ok_or_else(|| invalid("Invalid second photo index"))?;

    if matched.first >= matched.second || first.identity == second.identity {
        return Err(invalid("Comparison requires independent photos"));
    }

    let distance = photo_hamming_distance(first.hash, second.hash);

    if distance != matched.distance || distance > MAX_PHOTO_DISTANCE {
        return Err(invalid("Inconsistent similarity match"));
    }

    // Decode the photos sequentially so two full-resolution
    // decoded images are not retained simultaneously.
    let first_side = build_side(first, cancellation)?;
    let second_side = build_side(second, cancellation)?;

    check_cancel(cancellation)?;

    Ok(PhotoComparison {
        first: first_side,
        second: second_side,
        distance,
        source_report_complete: report.is_complete(),
        recommended_keep: resolution_preference(first, second),
        selected_keep: None,
    })
}
