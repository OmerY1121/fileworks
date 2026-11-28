use super::tar_extract::verify_header;
use super::{ArchiveFormat, invalid};

use crate::core::hashing::{open_checked, verify_checked};

use flate2::read::MultiGzDecoder;
use tar::Header;

use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

const TAR_BLOCK: usize = 512;
const PROBE_BYTES: u64 = 1024;
const MAX_COMPRESSED_PROBE: u64 = 1024 * 1024;

fn read_prefix(reader: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(PROBE_BYTES as usize);

    reader.take(PROBE_BYTES).read_to_end(&mut bytes)?;

    Ok(bytes)
}

fn looks_like_tar(bytes: &[u8]) -> bool {
    if bytes.len() < TAR_BLOCK {
        return false;
    }

    let first = &bytes[..TAR_BLOCK];

    if first.iter().all(|&byte| byte == 0) {
        return bytes.len() >= TAR_BLOCK * 2
            && bytes[..TAR_BLOCK * 2].iter().all(|&byte| byte == 0);
    }

    let header = Header::from_byte_slice(first);

    verify_header(header).is_ok()
}

fn looks_like_zip(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06")
}

fn looks_like_gzip(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x1f, 0x8b])
}

fn probe_reader(reader: &mut (impl Read + Seek)) -> io::Result<Option<ArchiveFormat>> {
    let prefix = read_prefix(reader)?;

    if looks_like_zip(&prefix) {
        return Ok(Some(ArchiveFormat::Zip));
    }

    if looks_like_gzip(&prefix) {
        reader.seek(SeekFrom::Start(0))?;

        let mut limited = reader.take(MAX_COMPRESSED_PROBE);

        let decoded = {
            let mut decoder = MultiGzDecoder::new(&mut limited);

            read_prefix(&mut decoder)?
        };

        if limited.limit() == 0 {
            return Err(invalid("Archive format probe limit exceeded"));
        }

        return Ok(Some(if looks_like_tar(&decoded) {
            ArchiveFormat::TarGz
        } else {
            ArchiveFormat::Gzip
        }));
    }

    if looks_like_tar(&prefix) {
        return Ok(Some(ArchiveFormat::Tar));
    }

    Ok(None)
}

pub fn probe_archive(source: &Path) -> io::Result<Option<ArchiveFormat>> {
    let source = std::path::absolute(source)?;

    let (mut input, metadata) = open_checked(&source)?;

    let detected = probe_reader(&mut input)?;

    verify_checked(&source, &input, &metadata)?;

    Ok(detected)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormatDetection {
    pub extension: Option<ArchiveFormat>,
    pub content: Option<ArchiveFormat>,
}

impl FormatDetection {
    pub fn mismatch(&self) -> bool {
        matches!(
            (self.extension, self.content),
            (Some(expected), Some(actual))
                if expected != actual
        )
    }

    pub fn unrecognized_content(&self) -> bool {
        self.extension.is_some() && self.content.is_none()
    }
}

pub fn detect_archive(source: &Path) -> io::Result<FormatDetection> {
    Ok(FormatDetection {
        extension: ArchiveFormat::detect(source),
        content: probe_archive(source)?,
    })
}

#[cfg(test)]
mod tests;
