use super::{ScanCancellation, ScanCompletion, ScanLimits, scan_with_control};
use crate::core::hashing::{open_checked, verify_checked};
use crate::core::identity::{FileIdentity, file_identity, identity_from_handle};
use crate::core::scanner::{FileEntry, ScanOptions};
use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, ImageReader, Limits};
use std::collections::{HashMap, HashSet};
use std::io::{self, Cursor, Read};
use std::path::{Path, PathBuf};

const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_DIMENSION: u32 = 8192;
const MAX_PIXELS: u64 = 24_000_000;
const MAX_DECODER_MEMORY: u64 = 256 * 1024 * 1024;

pub const MAX_PHOTO_DISTANCE: u32 = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhotoSearchLimits {
    pub max_distance: u32,
    pub max_photos: usize,
    pub max_candidate_visits: usize,
    pub max_matches: usize,
}

impl Default for PhotoSearchLimits {
    fn default() -> Self {
        Self {
            max_distance: 7,
            max_photos: 20_000,
            max_candidate_visits: 2_000_000,
            max_matches: 20_000,
        }
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

impl PhotoSearchLimits {
    fn validate(&self) -> io::Result<()> {
        if self.max_distance > MAX_PHOTO_DISTANCE
            || !(1..=20_000).contains(&self.max_photos)
            || !(1..=2_000_000).contains(&self.max_candidate_visits)
            || !(1..=20_000).contains(&self.max_matches)
        {
            return Err(invalid("Invalid photo search limits"));
        }

        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhotoFingerprint {
    pub path: PathBuf,
    pub identity: FileIdentity,
    pub width: u32,
    pub height: u32,
    pub logical_bytes: u64,
    pub hash: u64,
    /// Exact content fingerprint; perceptual similarity alone cannot detect edits.
    pub content_hash: [u8; 32],
    pub format: ImageFormat,
    pub created: Option<std::time::SystemTime>,
    pub modified: Option<std::time::SystemTime>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhotoMatch {
    pub first: usize,
    pub second: usize,
    pub distance: u32,
}

impl PhotoMatch {
    pub fn hash_similarity(&self) -> f64 {
        1.0 - f64::from(self.distance) / 63.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhotoSearchStop {
    Finished,
    Cancelled,
    CandidateLimit,
    MatchLimit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhotoIssue {
    pub path: PathBuf,
    pub message: String,
}

#[derive(Debug)]
pub struct SimilarPhotoReport {
    pub photos: Vec<PhotoFingerprint>,
    pub matches: Vec<PhotoMatch>,
    pub scan_completion: ScanCompletion,
    pub scan_complete: bool,
    pub photo_limit_reached: bool,
    pub search_stop: PhotoSearchStop,
    pub attempted_photos: usize,
    pub skipped_aliases: usize,
    pub decode_errors: usize,
    pub candidate_visits: usize,
    pub issues: Vec<PhotoIssue>,
}

impl SimilarPhotoReport {
    pub fn is_complete(&self) -> bool {
        self.scan_complete
            && !self.photo_limit_reached
            && self.decode_errors == 0
            && self.search_stop == PhotoSearchStop::Finished
    }
}

pub fn photo_hamming_distance(first: u64, second: u64) -> u32 {
    (first ^ second).count_ones()
}

fn supported_path(path: &Path) -> bool {
    let Some(extension) = path.extension().and_then(|value| value.to_str()) else {
        return false;
    };

    matches!(
        extension.to_ascii_lowercase().as_str(),
        "jpg" | "jpeg" | "png" | "bmp" | "webp"
    )
}

fn supported_format(format: Option<ImageFormat>) -> bool {
    matches!(
        format,
        Some(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::Bmp | ImageFormat::WebP)
    )
}

pub(crate) fn image_reader(bytes: &[u8]) -> io::Result<ImageReader<Cursor<&[u8]>>> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;

    if !supported_format(reader.format()) {
        return Err(invalid("Unsupported image content"));
    }

    let mut limits = Limits::default();

    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(MAX_DECODER_MEMORY);

    reader.limits(limits);

    Ok(reader)
}

pub(crate) fn validate_dimensions(width: u32, height: u32) -> io::Result<()> {
    if width == 0
        || height == 0
        || width > MAX_DIMENSION
        || height > MAX_DIMENSION
        || u64::from(width) * u64::from(height) > MAX_PIXELS
    {
        return Err(invalid("Image dimensions exceed safety limits"));
    }

    Ok(())
}

/// Low-frequency DCT hash with the DC coefficient excluded.
fn perceptual_hash(image: &DynamicImage) -> u64 {
    let gray = image.resize_exact(32, 32, FilterType::Triangle).to_luma8();

    let basis: [[f64; 32]; 8] = std::array::from_fn(|u| {
        std::array::from_fn(|x| {
            let angle = std::f64::consts::PI * (2 * x + 1) as f64 * u as f64 / 64.0;

            let scale = if u == 0 {
                std::f64::consts::FRAC_1_SQRT_2
            } else {
                1.0
            };

            angle.cos() * scale
        })
    });

    let mut rows = [[0.0f64; 8]; 32];

    for (row, pixels) in rows
        .iter_mut()
        .zip(gray.as_raw().as_chunks::<32>().0.iter())
    {
        for (coefficient, weights) in row.iter_mut().zip(basis.iter()) {
            *coefficient = pixels
                .iter()
                .zip(weights.iter())
                .map(|(&pixel, &weight)| (f64::from(pixel) - 128.0) * weight)
                .sum();
        }
    }

    let mut coefficients = Vec::with_capacity(63);

    for (v, weights) in basis.iter().enumerate() {
        for (u, _) in basis.iter().enumerate() {
            if u == 0 && v == 0 {
                continue;
            }

            let coefficient: f64 = rows
                .iter()
                .zip(weights.iter())
                .map(|(row, &weight)| row[u] * weight)
                .sum();

            coefficients.push(coefficient);
        }
    }

    let mut sorted = coefficients.clone();

    sorted.sort_unstable_by(f64::total_cmp);

    let median = sorted[31];

    let mut hash = 0u64;

    for (index, coefficient) in coefficients.iter().enumerate() {
        if *coefficient > median + 1e-7 {
            hash |= 1u64 << index;
        }
    }

    hash
}

#[cfg(windows)]
fn reject_offline(path: &Path) -> io::Result<()> {
    use std::os::windows::fs::MetadataExt;

    let attributes = std::fs::symlink_metadata(path)?.file_attributes();

    if super::windows_attributes_require_skip(attributes) {
        return Err(invalid("Offline or reparse-point image"));
    }

    Ok(())
}

fn read_photo(
    entry: &FileEntry,
    seen: &HashSet<FileIdentity>,
    cancellation: &ScanCancellation,
) -> io::Result<Option<(PhotoFingerprint, DynamicImage)>> {
    if entry.size > MAX_FILE_BYTES {
        return Err(invalid("Image file exceeds size limit"));
    }

    #[cfg(windows)]
    reject_offline(&entry.path)?;

    let (mut file, metadata) = open_checked(&entry.path)?;

    if metadata.len() != entry.size
        || metadata.modified().ok() != entry.metadata.modified
        || metadata.created().ok() != entry.metadata.created
    {
        return Err(io::Error::other("Image changed since scanning"));
    }

    let identity = identity_from_handle(&file)?;

    if seen.contains(&identity) {
        verify_checked(&entry.path, &file, &metadata)?;
        return Ok(None);
    }

    let mut bytes = Vec::new();
    let mut buffer = [0u8; 64 * 1024];

    loop {
        if cancellation.is_cancelled() {
            return Err(io::Error::other("Photo analysis cancelled"));
        }

        let count = file.read(&mut buffer)?;

        if count == 0 {
            break;
        }

        if bytes.len() as u64 + count as u64 > MAX_FILE_BYTES {
            return Err(invalid("Image exceeded read limit"));
        }

        bytes.extend_from_slice(&buffer[..count]);
    }

    if bytes.len() as u64 != metadata.len() {
        return Err(io::Error::other("Image size changed during reading"));
    }

    let reader = image_reader(&bytes)?;
    let format = reader
        .format()
        .ok_or_else(|| invalid("Unknown image format"))?;

    let (width, height) = reader.into_dimensions().map_err(io::Error::other)?;

    validate_dimensions(width, height)?;

    if cancellation.is_cancelled() {
        return Err(io::Error::other("Photo analysis cancelled"));
    }

    let image = image_reader(&bytes)?.decode().map_err(io::Error::other)?;

    if image.width() != width || image.height() != height {
        return Err(invalid("Inconsistent decoded dimensions"));
    }

    let content_hash = *blake3::hash(&bytes).as_bytes();
    drop(bytes);

    if cancellation.is_cancelled() {
        return Err(io::Error::other("Photo analysis cancelled"));
    }

    let hash = perceptual_hash(&image);

    verify_checked(&entry.path, &file, &metadata)?;

    #[cfg(windows)]
    reject_offline(&entry.path)?;

    if file_identity(&entry.path)? != identity {
        return Err(io::Error::other("Image identity changed during analysis"));
    }

    Ok(Some((
        PhotoFingerprint {
            path: entry.path.clone(),
            identity,
            width,
            height,
            logical_bytes: entry.size,
            hash,
            content_hash,
            format,
            created: metadata.created().ok(),
            modified: metadata.modified().ok(),
        },
        image,
    )))
}

fn read_fingerprint(
    entry: &FileEntry,
    seen: &HashSet<FileIdentity>,
    cancellation: &ScanCancellation,
) -> io::Result<Option<PhotoFingerprint>> {
    Ok(read_photo(entry, seen, cancellation)?.map(|(fingerprint, _)| fingerprint))
}

pub(super) fn reload_photo(
    expected: &PhotoFingerprint,
    cancellation: &ScanCancellation,
) -> io::Result<DynamicImage> {
    if cancellation.is_cancelled() {
        return Err(io::Error::other("Photo comparison cancelled"));
    }

    #[cfg(windows)]
    reject_offline(&expected.path)?;

    let metadata = std::fs::symlink_metadata(&expected.path)?;

    if !metadata.is_file()
        || metadata.file_type().is_symlink()
        || metadata.len() != expected.logical_bytes
        || metadata.modified().ok() != expected.modified
        || metadata.created().ok() != expected.created
    {
        return Err(io::Error::other("Photo changed since similarity analysis"));
    }

    let entry = FileEntry {
        path: expected.path.clone(),
        size: metadata.len(),
        extension: expected.path.extension().map(std::ffi::OsStr::to_os_string),
        metadata: crate::core::metadata::FileMetadata::from_fs(&expected.path, &metadata),
    };

    let (fingerprint, image) = read_photo(&entry, &HashSet::new(), cancellation)?
        .ok_or_else(|| io::Error::other("Photo could not be reloaded"))?;

    if &fingerprint != expected {
        return Err(io::Error::other("Photo fingerprint changed since analysis"));
    }

    Ok(image)
}

/// Eight-band indexing. At distance <= 7, at least one
/// of the eight bands must match exactly.
fn match_hashes(
    hashes: &[u64],
    limits: PhotoSearchLimits,
    cancellation: &ScanCancellation,
) -> (Vec<PhotoMatch>, usize, PhotoSearchStop) {
    let mut bands: HashMap<(usize, u8), Vec<usize>> = HashMap::new();

    let mut matches = Vec::new();
    let mut visits = 0usize;

    for (index, &hash) in hashes.iter().enumerate() {
        if cancellation.is_cancelled() {
            return (Vec::new(), visits, PhotoSearchStop::Cancelled);
        }

        let mut seen = HashSet::new();

        for (band, byte) in hash.to_le_bytes().into_iter().enumerate() {
            let key = (band, byte);

            if let Some(candidates) = bands.get(&key) {
                for &previous in candidates {
                    if cancellation.is_cancelled() {
                        return (Vec::new(), visits, PhotoSearchStop::Cancelled);
                    }

                    if visits >= limits.max_candidate_visits {
                        return (matches, visits, PhotoSearchStop::CandidateLimit);
                    }

                    visits += 1;

                    if !seen.insert(previous) {
                        continue;
                    }

                    let distance = photo_hamming_distance(hashes[previous], hash);

                    if distance > limits.max_distance {
                        continue;
                    }

                    if matches.len() >= limits.max_matches {
                        return (matches, visits, PhotoSearchStop::MatchLimit);
                    }

                    matches.push(PhotoMatch {
                        first: previous,
                        second: index,
                        distance,
                    });
                }
            }
        }

        for (band, byte) in hash.to_le_bytes().into_iter().enumerate() {
            bands.entry((band, byte)).or_default().push(index);
        }
    }

    if cancellation.is_cancelled() {
        return (Vec::new(), visits, PhotoSearchStop::Cancelled);
    }

    matches.sort_unstable_by_key(|entry| (entry.distance, entry.first, entry.second));

    (matches, visits, PhotoSearchStop::Finished)
}

/// Read-only, local similarity detection within one scan root.
pub fn find_similar_photos(
    root: impl AsRef<Path>,
    scan_limits: ScanLimits,
    photo_limits: PhotoSearchLimits,
    cancellation: &ScanCancellation,
) -> io::Result<SimilarPhotoReport> {
    find_similar_photos_with_options(
        root,
        &ScanOptions::default(),
        scan_limits,
        photo_limits,
        cancellation,
    )
}

pub fn find_similar_photos_with_options(
    root: impl AsRef<Path>,
    options: &ScanOptions,
    scan_limits: ScanLimits,
    photo_limits: PhotoSearchLimits,
    cancellation: &ScanCancellation,
) -> io::Result<SimilarPhotoReport> {
    photo_limits.validate()?;

    let scan = scan_with_control(root, options, scan_limits, cancellation, |_| {})?;

    let mut report = SimilarPhotoReport {
        photos: Vec::new(),
        matches: Vec::new(),
        scan_completion: scan.completion,
        scan_complete: scan.is_complete(),
        photo_limit_reached: false,
        search_stop: PhotoSearchStop::Finished,
        attempted_photos: 0,
        skipped_aliases: 0,
        decode_errors: 0,
        candidate_visits: 0,
        issues: Vec::new(),
    };

    let mut seen = HashSet::new();

    for entry in scan.result.files {
        if cancellation.is_cancelled() {
            report.search_stop = PhotoSearchStop::Cancelled;
            return Ok(report);
        }

        if !supported_path(&entry.path) {
            continue;
        }

        if report.attempted_photos >= photo_limits.max_photos {
            report.photo_limit_reached = true;
            break;
        }

        report.attempted_photos += 1;

        match read_fingerprint(&entry, &seen, cancellation) {
            Ok(Some(photo)) => {
                seen.insert(photo.identity.clone());
                report.photos.push(photo);
            }
            Ok(None) => {
                report.skipped_aliases += 1;
            }
            Err(error) => {
                if cancellation.is_cancelled() {
                    report.search_stop = PhotoSearchStop::Cancelled;
                    return Ok(report);
                }

                report.decode_errors += 1;

                if report.issues.len() < scan_limits.max_recorded_issues.get() {
                    report.issues.push(PhotoIssue {
                        path: entry.path,
                        message: error.to_string(),
                    });
                }
            }
        }
    }

    let hashes: Vec<_> = report.photos.iter().map(|photo| photo.hash).collect();

    let (matches, visits, stop) = match_hashes(&hashes, photo_limits, cancellation);

    report.matches = matches;
    report.candidate_visits = visits;
    report.search_stop = stop;

    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hamming_distance_counts_different_bits() {
        assert_eq!(photo_hamming_distance(0, 0), 0);
        assert_eq!(photo_hamming_distance(0, 0b1011), 3);
        assert_eq!(photo_hamming_distance(0, u64::MAX >> 1), 63);
    }

    #[test]
    fn index_finds_matches_at_maximum_distance() {
        let hash = (0..7).fold(0u64, |value, band| value | (1u64 << (band * 8)));

        let (matches, _, stop) = match_hashes(
            &[0, hash],
            PhotoSearchLimits::default(),
            &ScanCancellation::new(),
        );

        assert_eq!(stop, PhotoSearchStop::Finished);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].distance, 7);
    }

    #[test]
    fn index_rejects_distances_above_threshold() {
        let (matches, _, stop) = match_hashes(
            &[0, 0xff],
            PhotoSearchLimits::default(),
            &ScanCancellation::new(),
        );

        assert_eq!(stop, PhotoSearchStop::Finished);
        assert!(matches.is_empty());
    }

    #[test]
    fn candidate_budget_bounds_search_work() {
        let limits = PhotoSearchLimits {
            max_candidate_visits: 1,
            ..Default::default()
        };

        let (_, visits, stop) = match_hashes(&[0, 0, 0], limits, &ScanCancellation::new());

        assert_eq!(visits, 1);
        assert_eq!(stop, PhotoSearchStop::CandidateLimit);
    }

    #[test]
    fn match_budget_bounds_result_storage() {
        let limits = PhotoSearchLimits {
            max_matches: 1,
            ..Default::default()
        };

        let (matches, _, stop) = match_hashes(&[0, 0, 0], limits, &ScanCancellation::new());

        assert_eq!(matches.len(), 1);
        assert_eq!(stop, PhotoSearchStop::MatchLimit);
    }

    #[test]
    fn cancelled_candidate_search_returns_no_matches() {
        let cancellation = ScanCancellation::new();
        cancellation.cancel();

        let (matches, _, stop) =
            match_hashes(&[0, 0, 0], PhotoSearchLimits::default(), &cancellation);

        assert!(matches.is_empty());
        assert_eq!(stop, PhotoSearchStop::Cancelled);
    }
}
