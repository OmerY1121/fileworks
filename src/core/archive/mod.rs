use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveFormat {
    Zip,
    Tar,
    TarGz,
    Gzip,
}

impl ArchiveFormat {
    pub fn detect(path: &Path) -> Option<Self> {
        let name = path.file_name()?.to_str()?.to_ascii_lowercase();

        if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
            Some(Self::TarGz)
        } else if name.ends_with(".zip") {
            Some(Self::Zip)
        } else if name.ends_with(".tar") {
            Some(Self::Tar)
        } else if name.ends_with(".gz") {
            Some(Self::Gzip)
        } else {
            None
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::Tar => "tar",
            Self::TarGz => "tar.gz",
            Self::Gzip => "gz",
        }
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn reserved_windows_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_ascii_uppercase();

    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }

    stem.strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
}

pub fn validate_entry_path(raw: &str, directory: bool) -> io::Result<PathBuf> {
    if raw.is_empty() || raw.len() > 4096 {
        return Err(invalid("Invalid archive path length"));
    }

    let name = if directory {
        raw.strip_suffix('/').unwrap_or(raw)
    } else {
        raw
    };

    let mut result = PathBuf::new();

    for part in name.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err(invalid("Unsafe archive path component"));
        }

        if part.encode_utf16().count() > 255 {
            return Err(invalid("Archive filename too long"));
        }

        if part.ends_with([' ', '.']) {
            return Err(invalid("Unsafe filename ending"));
        }

        if part
            .chars()
            .any(|c| c.is_control() || matches!(c, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        {
            return Err(invalid("Invalid archive filename"));
        }

        if reserved_windows_name(part) {
            return Err(invalid("Reserved Windows filename"));
        }

        result.push(part);
    }

    Ok(result)
}

/// Upper bound for callers that explicitly support large archive indexes.
/// Default readers and callers supplying smaller budgets keep their own limits.
pub const MAX_INDEX_ENTRIES: u64 = 250_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchiveLimits {
    pub max_entries: u64,
    pub max_file_bytes: u64,
    pub max_total_bytes: u64,
}

impl Default for ArchiveLimits {
    fn default() -> Self {
        Self {
            max_entries: 100_000,
            max_file_bytes: crate::core::STREAM_BYTE_RANGE,
            max_total_bytes: crate::core::STREAM_BYTE_RANGE,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ArchiveBudget {
    limits: ArchiveLimits,
    entries: u64,
    bytes: u64,
}

impl ArchiveBudget {
    pub fn new(limits: ArchiveLimits) -> Self {
        Self {
            limits,
            entries: 0,
            bytes: 0,
        }
    }

    pub fn reserve_entry(&mut self, bytes: u64) -> io::Result<()> {
        if bytes > self.limits.max_file_bytes {
            return Err(invalid("Archive entry size limit exceeded"));
        }

        let entries = self
            .entries
            .checked_add(1)
            .ok_or_else(|| invalid("Archive entry count overflow"))?;

        let total = self
            .bytes
            .checked_add(bytes)
            .ok_or_else(|| invalid("Archive size overflow"))?;

        if entries > self.limits.max_entries.min(MAX_INDEX_ENTRIES) {
            return Err(invalid("Archive entry count limit exceeded"));
        }

        if total > self.limits.max_total_bytes {
            return Err(invalid("Archive total size limit exceeded"));
        }

        self.entries = entries;
        self.bytes = total;

        Ok(())
    }

    pub fn entries(&self) -> u64 {
        self.entries
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }
}

#[cfg(test)]
mod tests;

pub mod zip_io;

pub mod zip_extract;

mod output;

pub mod gzip_io;

pub mod tar_io;

pub mod tar_extract;

pub mod inspection;

pub mod detection;

mod safety;

mod disk_space;

mod zip_metadata;
pub(crate) use disk_space::seekable_space_writer;
pub(crate) use output::write_new_file_checked;
pub(crate) use zip_metadata::preflight_zip;

#[cfg(test)]
mod security_tests;

pub mod xray;

pub mod diff;

pub mod content;

pub mod verification;

pub mod manifest;

pub mod simulator;

pub mod advisor;

pub mod progress;

pub mod cli;
