use super::gzip_io::compression_level;
use super::safety::check_expansion;
use super::zip_io::{CompressionLevel, SourceEntry, plan_sources};
use super::{ArchiveFormat, ArchiveLimits, invalid};

use crate::core::hashing::{open_checked, verify_checked};
use crate::core::identity::identity_from_handle;

use flate2::write::DeflateEncoder;

use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;

const MAX_SAMPLE_FILES: usize = 64;
const SAMPLE_BYTES: usize = 64 * 1024;
const MIN_SAVINGS_PERCENT: u128 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CompressionGoal {
    #[default]
    Compatibility,
    Speed,
    SmallestSize,
    UnixCompatibility,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompressionAdvice {
    pub format: ArchiveFormat,
    pub compression: CompressionLevel,
    pub original_bytes: u64,
    pub estimated_payload_bytes: u64,
    pub files: usize,
    pub directories: usize,
    pub sampled_files: usize,
    pub sampled_bytes: u64,
    pub represented_bytes: u64,
    pub expansion_policy_fallback: bool,
}

impl CompressionAdvice {
    pub fn estimated_saved_bytes(&self) -> u64 {
        self.original_bytes
            .saturating_sub(self.estimated_payload_bytes)
    }

    pub fn estimated_savings_percent(&self) -> Option<f64> {
        if self.original_bytes == 0 {
            return None;
        }

        Some(self.estimated_saved_bytes() as f64 / self.original_bytes as f64 * 100.0)
    }

    pub fn sample_coverage_percent(&self) -> Option<f64> {
        if self.original_bytes == 0 {
            return None;
        }

        Some(self.sampled_bytes as f64 / self.original_bytes as f64 * 100.0)
    }
}

fn read_sample(entry: &SourceEntry) -> io::Result<Vec<u8>> {
    let (mut input, metadata) = open_checked(&entry.path)?;

    if metadata.len() != entry.bytes || identity_from_handle(&input)? != entry.identity {
        return Err(invalid("Source file changed"));
    }

    let size = entry.bytes.min(SAMPLE_BYTES as u64) as usize;

    let mut sample = vec![0_u8; size];

    if entry.bytes <= SAMPLE_BYTES as u64 {
        input.read_exact(&mut sample)?;
    } else {
        let middle = size / 2;

        input.read_exact(&mut sample[..middle])?;

        let tail = size - middle;

        input.seek(SeekFrom::End(-(tail as i64)))?;

        input.read_exact(&mut sample[middle..])?;
    }

    verify_checked(&entry.path, &input, &metadata)?;

    Ok(sample)
}

fn compressed_sample_size(sample: &[u8], level: CompressionLevel) -> io::Result<u64> {
    let mut encoder = DeflateEncoder::new(Vec::new(), compression_level(level));

    encoder.write_all(sample)?;

    Ok(encoder.finish()?.len() as u64)
}

fn worthwhile(original: u64, estimated: u128) -> bool {
    let original = u128::from(original);

    original > 0
        && estimated < original
        && (original - estimated) * 100 >= original * MIN_SAVINGS_PERCENT
}

fn preferred_format(goal: CompressionGoal, single_file: bool, compressed: bool) -> ArchiveFormat {
    match (goal, single_file, compressed) {
        (CompressionGoal::UnixCompatibility, _, true) => ArchiveFormat::TarGz,

        (CompressionGoal::UnixCompatibility, _, false) => ArchiveFormat::Tar,

        (CompressionGoal::SmallestSize, true, true) => ArchiveFormat::Gzip,

        _ => ArchiveFormat::Zip,
    }
}

pub fn advise_compression(
    sources: &[PathBuf],
    goal: CompressionGoal,
    limits: ArchiveLimits,
) -> io::Result<CompressionAdvice> {
    let plan = plan_sources(sources, None, limits)?;

    let original = plan.budget.bytes();

    let files = plan.entries.iter().filter(|entry| !entry.directory).count();

    let directories = plan.entries.len() - files;

    let single_file = files == 1 && directories == 0;

    let level = match goal {
        CompressionGoal::Speed => CompressionLevel::Fast,

        CompressionGoal::SmallestSize => CompressionLevel::Maximum,

        _ => CompressionLevel::Balanced,
    };

    let mut candidates: Vec<_> = plan
        .entries
        .iter()
        .filter(|entry| !entry.directory && entry.bytes > 0)
        .collect();

    candidates.sort_unstable_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));

    let mut sampled_files = 0;
    let mut sampled_bytes = 0_u64;
    let mut represented_bytes = 0_u64;
    let mut estimated = u128::from(original);
    let mut unsafe_expansion = false;

    for entry in candidates.into_iter().take(MAX_SAMPLE_FILES) {
        super::progress::checkpoint()?;
        let sample = read_sample(entry)?;

        if sample.is_empty() {
            continue;
        }

        let compressed = compressed_sample_size(&sample, level)?;

        let estimate =
            (u128::from(entry.bytes) * u128::from(compressed)).div_ceil(sample.len() as u128);

        estimated = estimated - u128::from(entry.bytes) + estimate;

        let estimate_for_policy = u64::try_from(estimate).unwrap_or(u64::MAX);

        if check_expansion(estimate_for_policy, entry.bytes).is_err() {
            unsafe_expansion = true;
        }

        sampled_files += 1;
        sampled_bytes += sample.len() as u64;
        represented_bytes += entry.bytes;
    }

    let estimated_for_policy = u64::try_from(estimated).unwrap_or(u64::MAX);

    if check_expansion(estimated_for_policy, original).is_err() {
        unsafe_expansion = true;
    }

    let use_compression = !unsafe_expansion && worthwhile(original, estimated);

    let estimated_payload_bytes = if use_compression {
        u64::try_from(estimated).map_err(|_| invalid("Compression estimate overflow"))?
    } else {
        original
    };

    Ok(CompressionAdvice {
        format: preferred_format(goal, single_file, use_compression),
        compression: if use_compression {
            level
        } else {
            CompressionLevel::Store
        },
        original_bytes: original,
        estimated_payload_bytes,
        files,
        directories,
        sampled_files,
        sampled_bytes,
        represented_bytes,
        expansion_policy_fallback: unsafe_expansion,
    })
}

#[cfg(test)]
mod tests;
