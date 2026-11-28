use super::progress::checkpoint;
use super::{ArchiveLimits, invalid};

use std::io::{self, Read, Seek, SeekFrom};

const MAX_CENTRAL_BYTES: u64 = 32 * 1024 * 1024;
const MAX_ENTRIES: u64 = 100_000;
const MAX_FOOTER_BYTES: u64 = 65_557;

fn le16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
}

fn le32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn le64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

fn validate_directory(
    entries: u64,
    size: u64,
    offset: u64,
    end: u64,
    limits: ArchiveLimits,
) -> io::Result<()> {
    if entries > limits.max_entries.min(MAX_ENTRIES) {
        return Err(invalid("ZIP metadata entry limit exceeded"));
    }

    if size > MAX_CENTRAL_BYTES {
        return Err(invalid("ZIP central directory size exceeded"));
    }

    if entries * 46 > size {
        return Err(invalid("Invalid ZIP metadata entry count"));
    }

    if offset.checked_add(size) != Some(end) {
        return Err(invalid("Invalid ZIP central directory bounds"));
    }

    Ok(())
}

pub(super) fn preflight_zip(
    reader: &mut (impl Read + Seek),
    limits: ArchiveLimits,
) -> io::Result<()> {
    let length = reader.seek(SeekFrom::End(0))?;

    if length < 22 {
        return Err(invalid("Truncated ZIP footer"));
    }

    let tail_size = length.min(MAX_FOOTER_BYTES);
    let tail_start = length - tail_size;

    reader.seek(SeekFrom::Start(tail_start))?;

    let mut tail = vec![0_u8; tail_size as usize];

    reader.read_exact(&mut tail)?;

    let position = tail
        .windows(4)
        .rposition(|window| window == b"PK\x05\x06")
        .ok_or_else(|| invalid("ZIP footer not found"))?;

    let footer = &tail[position..];

    if footer.len() < 22 {
        return Err(invalid("Invalid ZIP footer"));
    }

    if footer.len() != 22 + usize::from(le16(footer, 20)) {
        return Err(invalid("Invalid ZIP footer comment"));
    }

    if le16(footer, 4) != 0 || le16(footer, 6) != 0 || le16(footer, 8) != le16(footer, 10) {
        return Err(invalid("Multi-disk ZIP is unsupported"));
    }

    let footer_offset = tail_start + position as u64;

    let mut entries = u64::from(le16(footer, 10));
    let mut size = u64::from(le32(footer, 12));
    let mut offset = u64::from(le32(footer, 16));
    let mut end = footer_offset;

    let mut locator = [0_u8; 20];

    if footer_offset >= 20 {
        reader.seek(SeekFrom::Start(footer_offset - 20))?;
        reader.read_exact(&mut locator)?;
    }

    if locator.starts_with(b"PK\x06\x07") {
        if le32(&locator, 4) != 0 || le32(&locator, 16) != 1 {
            return Err(invalid("Multi-disk ZIP64 is unsupported"));
        }

        let zip64_offset = le64(&locator, 8);

        if zip64_offset.checked_add(56) != Some(footer_offset - 20) {
            return Err(invalid("Invalid ZIP64 footer bounds"));
        }

        let mut record = [0_u8; 56];

        reader.seek(SeekFrom::Start(zip64_offset))?;
        reader.read_exact(&mut record)?;

        if !record.starts_with(b"PK\x06\x06")
            || le64(&record, 4) != 44
            || le32(&record, 16) != 0
            || le32(&record, 20) != 0
            || le64(&record, 24) != le64(&record, 32)
        {
            return Err(invalid("Unsupported ZIP64 footer"));
        }

        entries = le64(&record, 32);
        size = le64(&record, 40);
        offset = le64(&record, 48);
        end = zip64_offset;
    } else if size == u64::from(u32::MAX) || offset == u64::from(u32::MAX) {
        return Err(invalid("Missing ZIP64 footer"));
    }

    validate_directory(entries, size, offset, end, limits)?;

    let mut current = offset;
    let mut header = [0_u8; 46];

    for _ in 0..entries {
        checkpoint()?;
        if end - current < 46 {
            return Err(invalid("Truncated ZIP central header"));
        }

        reader.seek(SeekFrom::Start(current))?;
        reader.read_exact(&mut header)?;

        if !header.starts_with(b"PK\x01\x02") {
            return Err(invalid("Invalid ZIP central header"));
        }

        let variable_size = u64::from(le16(&header, 28))
            + u64::from(le16(&header, 30))
            + u64::from(le16(&header, 32));

        current = current
            .checked_add(46 + variable_size)
            .ok_or_else(|| invalid("ZIP metadata offset overflow"))?;

        if current > end {
            return Err(invalid("ZIP metadata exceeds directory bounds"));
        }
    }

    if current != end {
        return Err(invalid("ZIP central directory count mismatch"));
    }

    reader.seek(SeekFrom::Start(0))?;

    Ok(())
}

#[cfg(test)]
mod tests;
