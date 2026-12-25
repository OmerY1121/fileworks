use super::{
    CompareContext, CompareError, CompareMode, CompareOutcome, CompareResult, FileSnapshot,
};
use crate::core::hashing::BUFFER_SIZE;
use crate::core::identity::FileFingerprint;
use std::io::{self, Read};
use std::path::Path;

/// Metadata differences do not, by themselves, prove different file contents.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FileComparison {
    pub left: FileSnapshot,
    pub right: FileSnapshot,
    pub mode: CompareMode,
    pub outcome: CompareOutcome,
    pub same_identity: bool,
    pub same_size: bool,
    pub same_modified: bool,
    pub left_fingerprint: Option<FileFingerprint>,
    pub right_fingerprint: Option<FileFingerprint>,
}

/// A contiguous unequal byte range, with zero-based offsets. Bytes beyond the
/// shorter file are differences too. This is positional, not an edit script.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct DifferenceRange {
    pub offset: u64,
    pub length: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct BinaryComparison {
    pub comparison: FileComparison,
    pub ranges: Vec<DifferenceRange>,
}

fn capture_pair(
    left: &Path,
    right: &Path,
    context: &mut CompareContext,
) -> CompareResult<FileComparison> {
    let left = FileSnapshot::capture(left, context)?;
    let right = FileSnapshot::capture(right, context)?;
    Ok(comparison_from_snapshots(left, right, context))
}

fn comparison_from_snapshots(
    left: FileSnapshot,
    right: FileSnapshot,
    context: &CompareContext,
) -> FileComparison {
    let same_identity = left.identity() == right.identity();
    let same_size = left.bytes() == right.bytes();
    let same_modified = left.modified() == right.modified();
    FileComparison {
        left,
        right,
        mode: context.options().mode,
        outcome: CompareOutcome::Different,
        same_identity,
        same_size,
        same_modified,
        left_fingerprint: None,
        right_fingerprint: None,
    }
}

fn require_pair_budget(result: &FileComparison, context: &CompareContext) -> CompareResult<()> {
    let bytes = result
        .left
        .bytes()
        .checked_add(result.right.bytes())
        .ok_or(CompareError::LimitExceeded(
            "Comparison read limit exceeded",
        ))?;
    context.require_read_budget(bytes)
}

/// Read-only metadata or BLAKE3 content comparison. Both files are revalidated
/// before success. Metadata mode never produces fingerprints or content proof.
pub fn compare_files(
    left: impl AsRef<Path>,
    right: impl AsRef<Path>,
    context: &mut CompareContext,
) -> CompareResult<FileComparison> {
    let result = capture_pair(left.as_ref(), right.as_ref(), context)?;
    compare_captured(result, context)
}

pub(super) fn compare_snapshots(
    left: FileSnapshot,
    right: FileSnapshot,
    context: &mut CompareContext,
) -> CompareResult<FileComparison> {
    let result = comparison_from_snapshots(left, right, context);
    compare_captured(result, context)
}

fn compare_captured(
    mut result: FileComparison,
    context: &mut CompareContext,
) -> CompareResult<FileComparison> {
    match result.mode {
        CompareMode::Metadata => {
            if result.same_size && result.same_modified {
                result.outcome = CompareOutcome::MetadataMatchUnverified;
            }
        }
        CompareMode::Content => {
            require_pair_budget(&result, context)?;
            let left = result.left.fingerprint(context)?;
            let right = result.right.fingerprint(context)?;
            if result.same_size && left.hash == right.hash {
                result.outcome = CompareOutcome::IdenticalContent;
            }
            result.left_fingerprint = Some(left);
            result.right_fingerprint = Some(right);
        }
    }
    result.left.verify(context)?;
    result.right.verify(context)?;
    if result.outcome == CompareOutcome::Different {
        context.record_difference()?;
    }
    context.check_cancelled()?;
    Ok(result)
}

fn read_chunk(
    reader: &mut impl Read,
    mut output: &mut [u8],
    context: &mut CompareContext,
) -> CompareResult<()> {
    while !output.is_empty() {
        context.check_cancelled()?;
        match reader.read(output) {
            Ok(0) => return Err(CompareError::SnapshotChanged),
            Ok(n) => {
                context.account_read(n as u64)?;
                output = &mut output[n..];
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn push_range(
    ranges: &mut Vec<DifferenceRange>,
    offset: u64,
    length: u64,
    context: &mut CompareContext,
) -> CompareResult<()> {
    if let Some(last) = ranges.last_mut()
        && last.offset + last.length == offset
    {
        last.length += length;
        return Ok(());
    }
    context.record_difference()?;
    ranges.push(DifferenceRange { offset, length });
    Ok(())
}

fn scan_chunk(
    left: &[u8],
    right: &[u8],
    offset: u64,
    ranges: &mut Vec<DifferenceRange>,
    context: &mut CompareContext,
) -> CompareResult<()> {
    let overlap = left.len().min(right.len());
    let a = &left[..overlap];
    let b = &right[..overlap];
    if a != b {
        let mut start = None;
        for (i, (x, y)) in a.iter().zip(b).enumerate() {
            match (x != y, start) {
                (true, None) => start = Some(i),
                (false, Some(s)) => {
                    push_range(ranges, offset + s as u64, (i - s) as u64, context)?;
                    start = None;
                }
                _ => {}
            }
        }
        if let Some(s) = start {
            push_range(ranges, offset + s as u64, (overlap - s) as u64, context)?;
        }
    }
    let tail = left.len().max(right.len()) - overlap;
    if tail != 0 {
        push_range(ranges, offset + overlap as u64, tail as u64, context)?;
    }
    Ok(())
}

/// Exact positional comparison with hashes and contiguous difference ranges.
/// The read and range budgets are hard limits: no partial report is returned.
/// Memory is bounded by two read buffers and the configured range count.
pub fn compare_binary_files(
    left: impl AsRef<Path>,
    right: impl AsRef<Path>,
    context: &mut CompareContext,
) -> CompareResult<BinaryComparison> {
    if context.options().mode != CompareMode::Content {
        return Err(CompareError::InvalidInput(
            "Binary comparison requires content mode",
        ));
    }
    let mut result = capture_pair(left.as_ref(), right.as_ref(), context)?;
    require_pair_budget(&result, context)?;
    let (mut left_file, left_meta) = result.left.open_for_comparison()?;
    let (mut right_file, right_meta) = result.right.open_for_comparison()?;
    let mut a = vec![0u8; result.left.bytes().min(BUFFER_SIZE as u64) as usize];
    let mut b = vec![0u8; result.right.bytes().min(BUFFER_SIZE as u64) as usize];
    let mut left_hash = blake3::Hasher::new();
    let mut right_hash = blake3::Hasher::new();
    let mut ranges = Vec::new();
    let mut offset = 0u64;
    let end = result.left.bytes().max(result.right.bytes());
    while offset < end {
        context.check_cancelled()?;
        let na = result
            .left
            .bytes()
            .saturating_sub(offset)
            .min(BUFFER_SIZE as u64) as usize;
        let nb = result
            .right
            .bytes()
            .saturating_sub(offset)
            .min(BUFFER_SIZE as u64) as usize;
        read_chunk(&mut left_file, &mut a[..na], context)?;
        read_chunk(&mut right_file, &mut b[..nb], context)?;
        left_hash.update(&a[..na]);
        right_hash.update(&b[..nb]);
        scan_chunk(&a[..na], &b[..nb], offset, &mut ranges, context)?;
        offset += na.max(nb) as u64;
    }
    result.left.verify_handle(&left_file, &left_meta)?;
    result.right.verify_handle(&right_file, &right_meta)?;
    context.check_cancelled()?;
    result.left_fingerprint = Some(FileFingerprint {
        identity: result.left.identity().clone(),
        bytes: result.left.bytes(),
        hash: left_hash.finalize().to_hex().to_string(),
    });
    result.right_fingerprint = Some(FileFingerprint {
        identity: result.right.identity().clone(),
        bytes: result.right.bytes(),
        hash: right_hash.finalize().to_hex().to_string(),
    });
    if ranges.is_empty() {
        result.outcome = CompareOutcome::IdenticalContent;
    }
    Ok(BinaryComparison {
        comparison: result,
        ranges,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::compare_merge::CompareOptions;
    use crate::core::storage::ScanCancellation;

    struct ShortReader {
        inner: io::Cursor<Vec<u8>>,
        interrupted: bool,
    }

    impl Read for ShortReader {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            if !self.interrupted {
                self.interrupted = true;
                return Err(io::ErrorKind::Interrupted.into());
            }
            let size = out.len().min(1);
            self.inner.read(&mut out[..size])
        }
    }

    #[test]
    fn chunk_reader_retries_interrupted_and_short_reads() {
        let mut reader = ShortReader {
            inner: io::Cursor::new(vec![1, 2, 3]),
            interrupted: false,
        };
        let mut ctx = CompareContext::new(CompareOptions::default(), ScanCancellation::new());
        let mut output = [0; 3];
        read_chunk(&mut reader, &mut output, &mut ctx).unwrap();
        assert_eq!(output, [1, 2, 3]);
        assert_eq!(ctx.progress().bytes_read, 3);
    }

    #[test]
    fn chunk_reader_rejects_truncated_snapshot_and_counts_consumed_bytes() {
        let mut reader = io::Cursor::new(vec![1, 2]);
        let mut ctx = CompareContext::new(CompareOptions::default(), ScanCancellation::new());
        let mut output = [0; 3];
        assert!(matches!(
            read_chunk(&mut reader, &mut output, &mut ctx),
            Err(CompareError::SnapshotChanged)
        ));
        assert_eq!(ctx.progress().bytes_read, 2);
    }
}
