use super::detection::detect_archive;
use super::inspection::ArchiveReport;
use super::{ArchiveFormat, ArchiveLimits, invalid};

use sha2::{Digest, Sha256};

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::Path;

pub type ContentHash = [u8; 32];
pub type DigestIndex = BTreeMap<String, ContentHash>;

#[derive(Default)]
pub(super) struct HashSink(Sha256);

impl Write for HashSink {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl HashSink {
    pub(super) fn finish(self) -> ContentHash {
        self.0.finalize().into()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentReport {
    pub archive: ArchiveReport,
    pub hashes: DigestIndex,
}

pub fn hash_archive(source: &Path, limits: ArchiveLimits) -> io::Result<ContentReport> {
    let format = detect_archive(source)?
        .content
        .ok_or_else(|| invalid("Unrecognized archive format"))?;

    let mut hashes = DigestIndex::new();

    let archive = match format {
        ArchiveFormat::Zip => super::zip_extract::hash_zip(source, limits, &mut hashes)?,
        ArchiveFormat::Tar | ArchiveFormat::TarGz => {
            super::tar_extract::hash_tar(source, format, limits, &mut hashes)?
        }
        ArchiveFormat::Gzip => super::gzip_io::hash_gzip(source, limits, &mut hashes)?,
    };

    if hashes.len() != archive.file_count() {
        return Err(invalid("Incomplete archive content hashes"));
    }

    Ok(ContentReport { archive, hashes })
}

#[cfg(test)]
mod tests;
