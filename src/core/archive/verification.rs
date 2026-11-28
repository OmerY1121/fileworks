use super::inspection::PathIndex;
use super::manifest::{
    ArchiveManifest, MANIFEST_ALGORITHM, MANIFEST_VERSION, MAX_MANIFEST_BYTES, ManifestEntry,
    build_manifest,
};
use super::{ArchiveBudget, ArchiveLimits, invalid};

use crate::core::hashing::{open_checked, verify_checked};

use serde::Deserializer;
use serde::de::{self, SeqAccess, Visitor};

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{self, Read};
use std::path::Path;

const MAX_MANIFEST_ENTRIES: usize = 100_000;

struct EntriesVisitor;

impl<'de> Visitor<'de> for EntriesVisitor {
    type Value = Vec<ManifestEntry>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a bounded list of manifest entries")
    }

    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut entries = Vec::new();

        while let Some(entry) = sequence.next_element::<ManifestEntry>()? {
            if entries.len() >= MAX_MANIFEST_ENTRIES {
                return Err(de::Error::custom("Manifest entry limit exceeded"));
            }

            entries.push(entry);
        }

        Ok(entries)
    }
}

pub(super) fn deserialize_entries<'de, D>(deserializer: D) -> Result<Vec<ManifestEntry>, D::Error>
where
    D: Deserializer<'de>,
{
    deserializer.deserialize_seq(EntriesVisitor)
}

fn valid_hash(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn validate_manifest(manifest: &ArchiveManifest, limits: ArchiveLimits) -> io::Result<()> {
    if manifest.version != MANIFEST_VERSION {
        return Err(invalid("Unsupported manifest version"));
    }

    if manifest.algorithm != MANIFEST_ALGORITHM {
        return Err(invalid("Unsupported manifest hash algorithm"));
    }

    if !matches!(manifest.format.as_str(), "zip" | "tar" | "tar.gz" | "gz") {
        return Err(invalid("Unsupported manifest archive format"));
    }

    if manifest.entries.len() > MAX_MANIFEST_ENTRIES {
        return Err(invalid("Manifest entry limit exceeded"));
    }

    if manifest.format == "gz" && (manifest.entries.len() != 1 || manifest.entries[0].directory) {
        return Err(invalid("Invalid GZIP manifest structure"));
    }

    let mut budget = ArchiveBudget::new(limits);
    let mut index = PathIndex::default();

    for entry in &manifest.entries {
        if entry.path.ends_with('/') {
            return Err(invalid("Noncanonical manifest path"));
        }

        index.register(
            &entry.path,
            entry.directory,
            limits.max_entries.min(MAX_MANIFEST_ENTRIES as u64),
        )?;

        budget.reserve_entry(entry.bytes)?;

        if entry.directory {
            if entry.bytes != 0 || entry.sha256.is_some() {
                return Err(invalid("Invalid manifest directory metadata"));
            }
        } else if !entry.sha256.as_deref().is_some_and(valid_hash) {
            return Err(invalid("Invalid manifest SHA-256 value"));
        }
    }

    if budget.bytes() != manifest.total_bytes {
        return Err(invalid("Manifest total size mismatch"));
    }

    Ok(())
}

pub fn read_manifest(source: &Path, limits: ArchiveLimits) -> io::Result<ArchiveManifest> {
    let source = std::path::absolute(source)?;

    let (mut input, metadata) = open_checked(&source)?;

    if metadata.len() > MAX_MANIFEST_BYTES {
        return Err(invalid("Manifest size limit exceeded"));
    }

    let mut bytes = Vec::new();

    (&mut input)
        .take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut bytes)?;

    if bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(invalid("Manifest size limit exceeded"));
    }

    verify_checked(&source, &input, &metadata)?;

    let manifest: ArchiveManifest = serde_json::from_slice(&bytes).map_err(io::Error::other)?;

    validate_manifest(&manifest, limits)?;

    Ok(manifest)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerificationKind {
    Verified,
    Modified,
    Missing,
    Unexpected,
    TypeChanged,
    SizeChanged,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationEntry {
    pub path: String,
    pub kind: VerificationKind,
    pub expected_bytes: Option<u64>,
    pub actual_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationReport {
    pub expected_format: String,
    pub actual_format: String,
    pub expected_bytes: u64,
    pub actual_bytes: u64,
    pub entries: Vec<VerificationEntry>,
}

impl VerificationReport {
    pub fn count(&self, kind: VerificationKind) -> usize {
        self.entries
            .iter()
            .filter(|entry| entry.kind == kind)
            .count()
    }

    pub fn format_changed(&self) -> bool {
        self.expected_format != self.actual_format
    }

    pub fn is_verified(&self) -> bool {
        !self.format_changed()
            && self
                .entries
                .iter()
                .all(|entry| entry.kind == VerificationKind::Verified)
    }
}

fn classify(expected: &ManifestEntry, actual: &ManifestEntry) -> VerificationKind {
    if expected.directory != actual.directory {
        return VerificationKind::TypeChanged;
    }

    if expected.bytes != actual.bytes {
        return VerificationKind::SizeChanged;
    }

    if expected.sha256 != actual.sha256 {
        return VerificationKind::Modified;
    }

    VerificationKind::Verified
}

fn compare_manifests(expected: &ArchiveManifest, actual: &ArchiveManifest) -> VerificationReport {
    let expected_index: BTreeMap<_, _> = expected
        .entries
        .iter()
        .map(|entry| (entry.path.as_str(), entry))
        .collect();

    let actual_index: BTreeMap<_, _> = actual
        .entries
        .iter()
        .map(|entry| (entry.path.as_str(), entry))
        .collect();

    let paths: BTreeSet<_> = expected_index
        .keys()
        .chain(actual_index.keys())
        .copied()
        .collect();

    let mut entries = Vec::with_capacity(paths.len());

    for path in paths {
        let expected_entry = expected_index.get(path).copied();

        let actual_entry = actual_index.get(path).copied();

        let kind = match (expected_entry, actual_entry) {
            (Some(a), Some(b)) => classify(a, b),

            (Some(_), None) => VerificationKind::Missing,

            (None, Some(_)) => VerificationKind::Unexpected,

            (None, None) => continue,
        };

        entries.push(VerificationEntry {
            path: path.to_owned(),
            kind,
            expected_bytes: expected_entry.map(|entry| entry.bytes),
            actual_bytes: actual_entry.map(|entry| entry.bytes),
        });
    }

    VerificationReport {
        expected_format: expected.format.clone(),
        actual_format: actual.format.clone(),
        expected_bytes: expected.total_bytes,
        actual_bytes: actual.total_bytes,
        entries,
    }
}

pub fn verify_manifest(
    archive: &Path,
    manifest: &Path,
    limits: ArchiveLimits,
) -> io::Result<VerificationReport> {
    let expected = read_manifest(manifest, limits)?;
    let actual = build_manifest(archive, limits)?;

    validate_manifest(&actual, limits)?;

    Ok(compare_manifests(&expected, &actual))
}

#[cfg(test)]
mod tests;
