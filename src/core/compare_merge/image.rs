//! Compare decoded pixels at their original coordinates, without resizing inputs.
use super::{CompareContext, CompareError, CompareMode, CompareResult, FileSnapshot};
use crate::core::storage::{
    MAX_PREVIEW_DIMENSION, PhotoPreview, image_reader, validate_dimensions,
};
use ::image::{ColorType, DynamicImage, ImageFormat};
use std::io::{self, Read};
use std::path::Path;
use std::time::SystemTime;

const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
// Below the storage scanner's limit: two full-resolution images may be retained.
const MAX_COMPARE_PIXELS: u64 = 16_000_000;
const READ_BLOCK: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageCompareOptions {
    pub difference_map: bool,
}
impl Default for ImageCompareOptions {
    fn default() -> Self {
        Self {
            difference_map: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageMetadata {
    pub width: u32,
    pub height: u32,
    pub format: ImageFormat,
    pub color: ColorType,
    pub file_bytes: u64,
    pub modified: SystemTime,
    pub created: Option<SystemTime>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct ImageMetadataChanges {
    pub resolution: bool,
    pub format: bool,
    pub color: bool,
    pub file_bytes: bool,
    pub modified: bool,
    pub created: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PixelDifference {
    pub total_pixels: u64,
    pub different_pixels: u64,
    /// Maximum absolute channel difference, on the normalized 0..=65535 scale.
    pub max_channel_delta: u16,
    /// Per-cell maximum difference, red intensity, opaque. Not a resized source image.
    pub map: Option<PhotoPreview>,
}
impl PixelDifference {
    pub fn different_fraction(&self) -> f64 {
        self.different_pixels as f64 / self.total_pixels as f64
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageComparison {
    pub left: ImageMetadata,
    pub right: ImageMetadata,
    pub metadata_changes: ImageMetadataChanges,
    /// None for unequal dimensions; no misleading pixel alignment or rescaling.
    pub pixels: Option<PixelDifference>,
}
impl ImageComparison {
    /// Decoded pixel equality is NOT encoded file equality or color-managed visual equality.
    pub fn pixel_equivalent(&self) -> bool {
        self.pixels
            .as_ref()
            .is_some_and(|p| p.different_pixels == 0)
    }
}

enum Pixels {
    Eight(Vec<u8>),
    Sixteen(Vec<u16>),
}
impl Pixels {
    fn from_image(image: DynamicImage) -> Self {
        match image.color() {
            ColorType::L16 | ColorType::La16 | ColorType::Rgb16 | ColorType::Rgba16 => {
                Self::Sixteen(image.into_rgba16().into_raw())
            }
            _ => Self::Eight(image.into_rgba8().into_raw()),
        }
    }
    fn delta(&self, other: &Self, offset: usize) -> u16 {
        match (self, other) {
            (Self::Eight(a), Self::Eight(b)) => (0..4)
                .map(|i| u16::from(a[offset + i].abs_diff(b[offset + i])) * 257)
                .max()
                .unwrap_or(0),
            (Self::Sixteen(a), Self::Sixteen(b)) => (0..4)
                .map(|i| a[offset + i].abs_diff(b[offset + i]))
                .max()
                .unwrap_or(0),
            (Self::Eight(a), Self::Sixteen(b)) => (0..4)
                .map(|i| (u16::from(a[offset + i]) * 257).abs_diff(b[offset + i]))
                .max()
                .unwrap_or(0),
            (Self::Sixteen(a), Self::Eight(b)) => (0..4)
                .map(|i| a[offset + i].abs_diff(u16::from(b[offset + i]) * 257))
                .max()
                .unwrap_or(0),
        }
    }
}

fn invalid_image() -> CompareError {
    CompareError::InvalidInput("Invalid or unsupported image content")
}

fn decoder_error(e: ::image::ImageError) -> CompareError {
    if matches!(e, ::image::ImageError::Limits(_)) {
        CompareError::LimitExceeded("Image decoder limit exceeded")
    } else {
        invalid_image()
    }
}

fn decode(
    snapshot: &FileSnapshot,
    ctx: &mut CompareContext,
) -> CompareResult<(ImageMetadata, Pixels)> {
    ctx.check_cancelled()?;
    let (mut file, metadata) = snapshot.open_for_comparison()?;
    let mut bytes = vec![0u8; snapshot.bytes() as usize];
    let mut offset = 0;
    while offset < bytes.len() {
        ctx.check_cancelled()?;
        let end = (offset + READ_BLOCK).min(bytes.len());
        match file.read(&mut bytes[offset..end]) {
            Ok(0) => return Err(CompareError::SnapshotChanged),
            Ok(n) => {
                ctx.account_read(n as u64)?;
                offset += n;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
    }
    snapshot.verify_handle(&file, &metadata)?;
    let reader = image_reader(&bytes).map_err(|_| invalid_image())?;
    let format = reader.format().ok_or_else(invalid_image)?;
    let (width, height) = reader.into_dimensions().map_err(decoder_error)?;
    validate_dimensions(width, height)
        .map_err(|_| CompareError::LimitExceeded("Image dimensions exceed safety limits"))?;
    if u64::from(width) * u64::from(height) > MAX_COMPARE_PIXELS {
        return Err(CompareError::LimitExceeded(
            "Image comparison pixel limit exceeded",
        ));
    }
    ctx.check_cancelled()?;
    let image = image_reader(&bytes)
        .map_err(|_| invalid_image())?
        .decode()
        .map_err(decoder_error)?;
    drop(bytes);
    ctx.check_cancelled()?;
    if (image.width(), image.height()) != (width, height) {
        return Err(invalid_image());
    }
    let info = ImageMetadata {
        width,
        height,
        format,
        color: image.color(),
        file_bytes: snapshot.bytes(),
        modified: snapshot.modified(),
        created: metadata.created().ok(),
    };
    let pixels = Pixels::from_image(image);
    snapshot.verify_handle(&file, &metadata)?;
    ctx.check_cancelled()?;
    Ok((info, pixels))
}

fn pixel_diff(
    a: &Pixels,
    b: &Pixels,
    width: u32,
    height: u32,
    options: ImageCompareOptions,
    ctx: &CompareContext,
) -> CompareResult<PixelDifference> {
    let (w, h) = (width as usize, height as usize);
    let max_side = w.max(h);
    let map_side = max_side.min(MAX_PREVIEW_DIMENSION as usize);
    let (mw, mh) = (
        (w * map_side / max_side).max(1),
        (h * map_side / max_side).max(1),
    );
    let mut map = if options.difference_map {
        let mut rgba = vec![0; mw * mh * 4];
        for p in rgba.as_chunks_mut::<4>().0 {
            p[3] = 255;
        }
        Some(PhotoPreview {
            width: mw as u32,
            height: mh as u32,
            rgba,
        })
    } else {
        None
    };
    let mut different_pixels = 0;
    let mut max_channel_delta = 0;
    for y in 0..h {
        ctx.check_cancelled()?;
        for x in 0..w {
            let delta = a.delta(b, (y * w + x) * 4);
            if delta == 0 {
                continue;
            }
            different_pixels += 1;
            max_channel_delta = max_channel_delta.max(delta);
            if let Some(ref mut map) = map {
                let cell = ((y * mh / h) * mw + x * mw / w) * 4;
                let intensity = u32::from(delta).div_ceil(257) as u8;
                map.rgba[cell] = map.rgba[cell].max(intensity);
            }
        }
    }
    Ok(PixelDifference {
        total_pixels: w as u64 * h as u64,
        different_pixels,
        max_channel_delta,
        map,
    })
}

/// Read-only static decoded-frame comparison. EXIF orientation, ICC profiles, animation
/// timelines and arbitrary embedded metadata are not interpreted. RGB under transparent
/// pixels is compared as stored. Decoder allocation limits are best effort, not a hard RSS cap.
pub fn compare_images(
    left: impl AsRef<Path>,
    right: impl AsRef<Path>,
    options: ImageCompareOptions,
    ctx: &mut CompareContext,
) -> CompareResult<ImageComparison> {
    ctx.check_cancelled()?;
    if ctx.options().mode != CompareMode::Content {
        return Err(CompareError::InvalidInput(
            "Image comparison requires content mode",
        ));
    }
    let a = FileSnapshot::capture(left, ctx)?;
    let b = FileSnapshot::capture(right, ctx)?;
    if a.bytes() > MAX_FILE_BYTES || b.bytes() > MAX_FILE_BYTES {
        return Err(CompareError::LimitExceeded(
            "Image file size limit exceeded",
        ));
    }
    ctx.require_read_budget(a.bytes() + b.bytes())?;
    let (left, lp) = decode(&a, ctx)?;
    let (right, rp) = decode(&b, ctx)?;
    let metadata_changes = ImageMetadataChanges {
        resolution: (left.width, left.height) != (right.width, right.height),
        format: left.format != right.format,
        color: left.color != right.color,
        file_bytes: left.file_bytes != right.file_bytes,
        modified: left.modified != right.modified,
        created: left.created != right.created,
    };
    let pixels = if metadata_changes.resolution {
        None
    } else {
        Some(pixel_diff(&lp, &rp, left.width, left.height, options, ctx)?)
    };
    if metadata_changes.resolution || pixels.as_ref().is_some_and(|p| p.different_pixels != 0) {
        // One result per image pair, not an unbounded per-pixel difference list.
        ctx.record_difference()?;
    }
    a.verify(ctx)?;
    b.verify(ctx)?;
    Ok(ImageComparison {
        left,
        right,
        metadata_changes,
        pixels,
    })
}
