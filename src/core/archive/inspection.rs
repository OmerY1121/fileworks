use super::{ArchiveFormat, invalid, validate_entry_path};

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;

const MAX_INDEX_PATH_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntegrityStatus {
    NotChecked,
    StructureOnly,
    ChecksumVerified,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveEntryInfo {
    pub name: String,
    pub directory: bool,
    pub original_bytes: u64,
    pub compressed_bytes: Option<u64>,
    pub crc32: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveReport {
    pub format: ArchiveFormat,
    pub archive_bytes: u64,
    pub total_bytes: u64,
    pub entries: Vec<ArchiveEntryInfo>,
    pub integrity: IntegrityStatus,
}

impl ArchiveReport {
    pub fn file_count(&self) -> usize {
        self.entries.iter().filter(|entry| !entry.directory).count()
    }

    pub fn directory_count(&self) -> usize {
        self.entries.iter().filter(|entry| entry.directory).count()
    }

    pub fn space_saved_percent(&self) -> Option<f64> {
        if self.total_bytes == 0 {
            return None;
        }

        Some((1.0 - self.archive_bytes as f64 / self.total_bytes as f64) * 100.0)
    }
}

struct PathRecord {
    spelling: String,
    directory: bool,
    explicit: bool,
}

#[derive(Default)]
pub(super) struct PathIndex {
    paths: HashMap<String, PathRecord>,
    directories: u64,
    path_bytes: usize,
}

impl PathIndex {
    pub(super) fn register(
        &mut self,
        name: &str,
        directory: bool,
        max_directories: u64,
    ) -> io::Result<PathBuf> {
        let relative = validate_entry_path(name, directory)?;

        let normalized = if directory {
            name.strip_suffix('/').unwrap_or(name)
        } else {
            name
        };

        let parts: Vec<_> = normalized.split('/').collect();

        if parts.len() > 64 {
            return Err(invalid("Archive directory depth exceeded"));
        }

        let mut prefix = String::new();

        for (index, part) in parts.iter().enumerate() {
            if !prefix.is_empty() {
                prefix.push('/');
            }

            prefix.push_str(part);

            let final_part = index + 1 == parts.len();
            let is_directory = !final_part || directory;
            let key = prefix.to_lowercase();

            if let Some(previous) = self.paths.get_mut(&key) {
                if previous.spelling != prefix {
                    return Err(invalid("Archive path case collision"));
                }

                if previous.directory != is_directory {
                    return Err(invalid("Archive file-directory conflict"));
                }

                if final_part {
                    if previous.explicit {
                        return Err(invalid("Duplicate archive path"));
                    }

                    previous.explicit = true;
                }

                continue;
            }

            if is_directory {
                if self.directories >= max_directories {
                    return Err(invalid("Archive directory limit exceeded"));
                }

                self.directories += 1;
            }

            let cost = key
                .len()
                .checked_add(prefix.len())
                .ok_or_else(|| invalid("Path index overflow"))?;

            self.path_bytes = self
                .path_bytes
                .checked_add(cost)
                .ok_or_else(|| invalid("Path index overflow"))?;

            if self.path_bytes > MAX_INDEX_PATH_BYTES {
                return Err(invalid("Archive path index limit exceeded"));
            }

            self.paths.insert(
                key,
                PathRecord {
                    spelling: prefix.clone(),
                    directory: is_directory,
                    explicit: final_part,
                },
            );
        }

        Ok(relative)
    }
}

#[cfg(test)]
mod tests;
