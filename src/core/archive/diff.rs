use super::content::hash_archive;
use super::detection::detect_archive;
use super::gzip_io::inspect_gzip;
use super::inspection::{ArchiveEntryInfo, ArchiveReport, IntegrityStatus};
use super::progress::checkpoint;
use super::tar_extract::inspect_tar;
use super::zip_extract::inspect_zip;
use super::{ArchiveFormat, ArchiveLimits, invalid};

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffKind {
    Added,
    Removed,
    TypeChanged,
    SizeChanged,
    ChecksumChanged,
    MetadataMatch,
    SameSizeUnverified,
    ContentMatch,
    ContentChanged,
}

impl DiffKind {
    pub fn is_changed(self) -> bool {
        matches!(
            self,
            Self::TypeChanged | Self::SizeChanged | Self::ChecksumChanged | Self::ContentChanged
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntrySummary {
    pub directory: bool,
    pub bytes: u64,
    pub crc32: Option<u32>,
}

impl From<&ArchiveEntryInfo> for EntrySummary {
    fn from(entry: &ArchiveEntryInfo) -> Self {
        Self {
            directory: entry.directory,
            bytes: entry.original_bytes,
            crc32: entry.crc32,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffEntry {
    pub name: String,
    pub kind: DiffKind,
    pub left: Option<EntrySummary>,
    pub right: Option<EntrySummary>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveDiff {
    pub left_format: ArchiveFormat,
    pub right_format: ArchiveFormat,
    pub left_integrity: IntegrityStatus,
    pub right_integrity: IntegrityStatus,
    pub left_bytes: u64,
    pub right_bytes: u64,
    pub entries: Vec<DiffEntry>,
}

impl ArchiveDiff {
    pub fn count(&self, kind: DiffKind) -> usize {
        self.entries
            .iter()
            .filter(|entry| entry.kind == kind)
            .count()
    }

    pub fn changed_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| entry.kind.is_changed())
            .count()
    }

    pub fn size_delta(&self) -> i128 {
        i128::from(self.right_bytes) - i128::from(self.left_bytes)
    }
}

type EntryIndex<'a> = BTreeMap<&'a str, &'a ArchiveEntryInfo>;

fn index_entries(report: &ArchiveReport) -> io::Result<EntryIndex<'_>> {
    let mut index = BTreeMap::new();

    for entry in &report.entries {
        let name = if entry.directory {
            entry.name.strip_suffix('/').unwrap_or(&entry.name)
        } else {
            &entry.name
        };

        if index.insert(name, entry).is_some() {
            return Err(invalid("Duplicate archive comparison path"));
        }
    }

    Ok(index)
}

fn classify(left: &ArchiveEntryInfo, right: &ArchiveEntryInfo) -> DiffKind {
    if left.directory != right.directory {
        return DiffKind::TypeChanged;
    }

    if left.original_bytes != right.original_bytes {
        return DiffKind::SizeChanged;
    }

    if left.directory {
        return DiffKind::MetadataMatch;
    }

    match (left.crc32, right.crc32) {
        (Some(a), Some(b)) if a != b => DiffKind::ChecksumChanged,

        (Some(_), Some(_)) => DiffKind::MetadataMatch,

        _ => DiffKind::SameSizeUnverified,
    }
}

pub fn compare_reports(left: &ArchiveReport, right: &ArchiveReport) -> io::Result<ArchiveDiff> {
    let left_index = index_entries(left)?;
    let right_index = index_entries(right)?;

    let paths: BTreeSet<_> = left_index
        .keys()
        .chain(right_index.keys())
        .copied()
        .collect();

    let mut entries = Vec::with_capacity(paths.len());

    for name in paths {
        checkpoint()?;
        let a = left_index.get(name).copied();
        let b = right_index.get(name).copied();

        let kind = match (a, b) {
            (None, Some(_)) => DiffKind::Added,
            (Some(_), None) => DiffKind::Removed,
            (Some(a), Some(b)) => classify(a, b),
            (None, None) => continue,
        };

        entries.push(DiffEntry {
            name: name.to_owned(),
            kind,
            left: a.map(EntrySummary::from),
            right: b.map(EntrySummary::from),
        });
    }

    Ok(ArchiveDiff {
        left_format: left.format,
        right_format: right.format,
        left_integrity: left.integrity,
        right_integrity: right.integrity,
        left_bytes: left.total_bytes,
        right_bytes: right.total_bytes,
        entries,
    })
}

fn read_report(source: &Path, limits: ArchiveLimits) -> io::Result<ArchiveReport> {
    let detection = detect_archive(source)?;

    let format = detection
        .content
        .ok_or_else(|| invalid("Unrecognized archive format"))?;

    match format {
        ArchiveFormat::Zip => inspect_zip(source, limits),

        ArchiveFormat::Tar | ArchiveFormat::TarGz => inspect_tar(source, format, limits),

        ArchiveFormat::Gzip => inspect_gzip(source, limits),
    }
}

pub fn compare_archives(
    left: &Path,
    right: &Path,
    limits: ArchiveLimits,
) -> io::Result<ArchiveDiff> {
    let left = read_report(left, limits)?;
    let right = read_report(right, limits)?;

    compare_reports(&left, &right)
}

pub fn compare_archives_deep(
    left: &Path,
    right: &Path,
    limits: ArchiveLimits,
) -> io::Result<ArchiveDiff> {
    let left = hash_archive(left, limits)?;
    let right = hash_archive(right, limits)?;

    let mut diff = compare_reports(&left.archive, &right.archive)?;

    for entry in &mut diff.entries {
        checkpoint()?;
        if let (Some(a), Some(b)) = (entry.left, entry.right)
            && !a.directory
            && !b.directory
            && a.bytes == b.bytes
        {
            let a = left
                .hashes
                .get(&entry.name)
                .ok_or_else(|| invalid("Missing left content hash"))?;

            let b = right
                .hashes
                .get(&entry.name)
                .ok_or_else(|| invalid("Missing right content hash"))?;

            entry.kind = if a == b {
                DiffKind::ContentMatch
            } else {
                DiffKind::ContentChanged
            };
        }
    }

    Ok(diff)
}

#[cfg(test)]
mod tests;
