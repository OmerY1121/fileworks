use super::content::{ContentHash, hash_archive};
use super::output::write_new_file;
use super::progress::checkpoint;
use super::{ArchiveLimits, invalid};

use serde::{Deserialize, Serialize};

use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub const MANIFEST_VERSION: u32 = 1;
pub const MANIFEST_ALGORITHM: &str = "SHA-256";
pub const MAX_MANIFEST_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestEntry {
    pub path: String,
    pub directory: bool,
    pub bytes: u64,
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchiveManifest {
    pub version: u32,
    pub algorithm: String,
    pub format: String,
    pub total_bytes: u64,
    #[serde(deserialize_with = "super::verification::deserialize_entries")]
    pub entries: Vec<ManifestEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestResult {
    pub destination: PathBuf,
    pub entries: u64,
    pub manifest_bytes: u64,
}

pub(super) fn encode_hash(hash: &ContentHash) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";

    let mut result = String::with_capacity(64);

    for &byte in hash {
        result.push(HEX[(byte >> 4) as usize] as char);
        result.push(HEX[(byte & 15) as usize] as char);
    }

    result
}

pub fn default_manifest_path(source: &Path) -> io::Result<PathBuf> {
    let mut name = source
        .file_name()
        .ok_or_else(|| invalid("Missing archive filename"))?
        .to_os_string();

    name.push(".fwmanifest.json");

    Ok(source.with_file_name(name))
}

pub fn build_manifest(source: &Path, limits: ArchiveLimits) -> io::Result<ArchiveManifest> {
    let content = hash_archive(source, limits)?;

    let mut entries = Vec::with_capacity(content.archive.entries.len());

    for entry in &content.archive.entries {
        checkpoint()?;
        let path = if entry.directory {
            entry.name.strip_suffix('/').unwrap_or(&entry.name)
        } else {
            &entry.name
        };

        let sha256 = if entry.directory {
            None
        } else {
            let hash = content
                .hashes
                .get(&entry.name)
                .ok_or_else(|| invalid("Missing archive content hash"))?;

            Some(encode_hash(hash))
        };

        entries.push(ManifestEntry {
            path: path.to_owned(),
            directory: entry.directory,
            bytes: entry.original_bytes,
            sha256,
        });
    }

    entries.sort_by(|a, b| a.path.cmp(&b.path));

    if entries.windows(2).any(|pair| pair[0].path == pair[1].path) {
        return Err(invalid("Duplicate manifest paths"));
    }

    Ok(ArchiveManifest {
        version: MANIFEST_VERSION,
        algorithm: MANIFEST_ALGORITHM.to_owned(),
        format: content.archive.format.extension().to_owned(),
        total_bytes: content.archive.total_bytes,
        entries,
    })
}

struct LimitedWriter<W> {
    inner: W,
    remaining: u64,
}

impl<W: Write> Write for LimitedWriter<W> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if buffer.len() as u64 > self.remaining {
            return Err(invalid("Manifest size limit exceeded"));
        }

        let written = self.inner.write(buffer)?;

        self.remaining -= written as u64;

        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn serialize_manifest(
    manifest: &ArchiveManifest,
    output: &mut impl Write,
    limit: u64,
) -> io::Result<()> {
    let mut writer = LimitedWriter {
        inner: output,
        remaining: limit,
    };

    serde_json::to_writer_pretty(&mut writer, manifest).map_err(io::Error::other)?;

    writer.write_all(b"\n")?;
    writer.flush()?;

    Ok(())
}

pub fn create_manifest(
    source: &Path,
    destination: &Path,
    limits: ArchiveLimits,
) -> io::Result<ManifestResult> {
    let manifest = build_manifest(source, limits)?;

    let entries = manifest.entries.len() as u64;

    let (destination, (), manifest_bytes) = write_new_file(destination, |output| {
        serialize_manifest(&manifest, output, MAX_MANIFEST_BYTES)
    })?;

    Ok(ManifestResult {
        destination,
        entries,
        manifest_bytes,
    })
}

#[cfg(test)]
mod tests;
