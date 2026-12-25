//! Windows merge metadata. Bind source and destination state to the approved
//! plan without serializing ACLs, SIDs or stream names to a log or manifest.
mod security;
use super::{PlannedMergeOperation, stream_copy};
use crate::core::compare_merge::{CompareContext, CompareError, CompareResult, FileSnapshot};
use crate::core::identity::{FileFingerprint, FileIdentity, identity_from_handle};
use security::Security;
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{ERROR_HANDLE_EOF, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_OPEN_REPARSE_POINT, FindClose, FindFirstStreamW, FindNextStreamW,
    FindStreamInfoStandard, WIN32_FIND_STREAM_DATA,
};

#[derive(Debug, PartialEq, Eq, Default)]
pub(super) struct Stamp {
    source: Option<Observed>,
    destination: Option<Observed>,
}

#[derive(Debug, PartialEq, Eq)]
struct Observed {
    security: blake3::Hash,
    streams: blake3::Hash,
}

struct Search(HANDLE);
impl Drop for Search {
    fn drop(&mut self) {
        // SAFETY: acquired from a successful FindFirstStreamW only.
        unsafe {
            FindClose(self.0);
        }
    }
}

fn streams(path: &Path, ctx: &mut CompareContext) -> CompareResult<BTreeMap<String, u64>> {
    ctx.check_cancelled()?;
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(CompareError::InvalidInput("Invalid stream base path"));
    }
    wide.push(0);
    let mut data = WIN32_FIND_STREAM_DATA::default();
    // SAFETY: NUL-terminated path, initialized and correctly sized output buffer.
    let handle = unsafe {
        FindFirstStreamW(
            wide.as_ptr(),
            FindStreamInfoStandard,
            std::ptr::addr_of_mut!(data).cast(),
            0,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error().into());
    }
    let search = Search(handle);
    let mut result = BTreeMap::new();
    let mut primary = false;
    loop {
        ctx.check_cancelled()?;
        let end = data
            .cStreamName
            .iter()
            .position(|v| *v == 0)
            .ok_or(CompareError::InvalidInput("Unterminated stream name"))?;
        let name = String::from_utf16(&data.cStreamName[..end])
            .map_err(|_| CompareError::InvalidInput("Unsupported stream name"))?;
        if let Some(label) = stream_copy::parse(&name)? {
            ctx.record_entry()?;
            let length = u64::try_from(data.StreamSize)
                .map_err(|_| CompareError::InvalidInput("Invalid stream length"))?;
            if result.len() >= 1024 {
                return Err(CompareError::LimitExceeded("Too many named streams"));
            }
            if result.insert(label.to_owned(), length).is_some() {
                return Err(CompareError::InvalidInput("Duplicate stream"));
            }
        } else if primary {
            return Err(CompareError::InvalidInput("Duplicate unnamed stream"));
        } else {
            primary = true;
        }
        // SAFETY: the search handle is live and the same buffer is reused.
        if unsafe { FindNextStreamW(search.0, std::ptr::addr_of_mut!(data).cast()) } == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_HANDLE_EOF as i32) {
                return Err(error.into());
            }
            break;
        }
    }
    if !primary {
        return Err(CompareError::InvalidInput("Missing default stream"));
    }
    Ok(result)
}

fn named(path: &Path, name: &str, identity: &FileIdentity, create: bool) -> CompareResult<File> {
    let mut full = path.as_os_str().to_owned();
    full.push(":");
    full.push(name);
    full.push(":$DATA");
    let file = OpenOptions::new()
        .read(!create)
        .write(create)
        .create_new(create)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(PathBuf::from(full))?;
    if &identity_from_handle(&file)? != identity {
        return Err(CompareError::SnapshotChanged);
    }
    Ok(file)
}

fn scan(
    base: &File,
    path: &Path,
    target: Option<(&tempfile::NamedTempFile, &Observed)>,
    ctx: &mut CompareContext,
    buffer: &mut [u8],
) -> CompareResult<Observed> {
    let identity = identity_from_handle(base)?;
    let security = Security::read(base)?;
    let mut hash = blake3::Hasher::new();
    let descriptor = security.digest()?;
    let inventory = streams(path, ctx)?;
    if let Some((stage, approved)) = target {
        if descriptor != approved.security {
            return Err(CompareError::SnapshotChanged);
        }
        security.apply_to_empty_stage(stage)?;
    }
    for (label, &size) in &inventory {
        ctx.require_read_budget(size)?;
        let mut input = named(path, label, &identity, false)?;
        if input.metadata()?.len() != size {
            return Err(CompareError::SnapshotChanged);
        }
        let digest = if let Some((stage, _)) = target {
            let mut output = named(
                stage.path(),
                label,
                &identity_from_handle(stage.as_file())?,
                true,
            )?;
            let digest = stream_copy::transfer(&mut input, &mut output, size, buffer, ctx)?;
            output.sync_all()?;
            digest
        } else {
            stream_copy::transfer(&mut input, &mut io::sink(), size, buffer, ctx)?
        };
        if input.metadata()?.len() != size {
            return Err(CompareError::SnapshotChanged);
        }
        hash.update(&(label.len() as u64).to_le_bytes());
        hash.update(label.as_bytes());
        hash.update(&size.to_le_bytes());
        hash.update(digest.as_bytes());
    }
    if !inventory.is_empty() && streams(path, ctx)? != inventory {
        return Err(CompareError::SnapshotChanged);
    }
    Ok(Observed {
        security: descriptor,
        streams: hash.finalize(),
    })
}

fn capture(
    path: &Path,
    expected: &FileFingerprint,
    ctx: &mut CompareContext,
    buffer: &mut [u8],
) -> CompareResult<Observed> {
    let snapshot = FileSnapshot::capture(path, ctx)?;
    if snapshot.identity() != &expected.identity {
        return Err(CompareError::SnapshotChanged);
    }
    let (file, metadata) = snapshot.open_for_comparison()?;
    let result = scan(&file, path, None, ctx, buffer)?;
    snapshot.verify_handle(&file, &metadata)?;
    Ok(result)
}

pub(super) fn capture_plan(
    ops: &[PlannedMergeOperation],
    ctx: &mut CompareContext,
) -> CompareResult<Vec<Stamp>> {
    let mut buffer = vec![0; 64 * 1024];
    let mut stamps = Vec::with_capacity(ops.len());
    for op in ops {
        ctx.check_cancelled()?;
        let stamp = match op {
            PlannedMergeOperation::CopyFile {
                source,
                expected_source,
                destination,
                expected_destination,
            } => Stamp {
                source: Some(capture(source, expected_source, ctx, &mut buffer)?),
                destination: expected_destination
                    .as_ref()
                    .map(|fp| capture(destination, fp, ctx, &mut buffer))
                    .transpose()?,
            },
            PlannedMergeOperation::DeleteFile {
                destination,
                expected_destination,
            } => Stamp {
                destination: Some(capture(
                    destination,
                    expected_destination,
                    ctx,
                    &mut buffer,
                )?),
                ..Stamp::default()
            },
            _ => Stamp::default(),
        };
        stamps.push(stamp);
    }
    Ok(stamps)
}

pub(super) fn stage(
    source: &File,
    path: &Path,
    staged: &tempfile::NamedTempFile,
    stamp: &Stamp,
    ctx: &mut CompareContext,
    buffer: &mut [u8],
) -> CompareResult<()> {
    let approved = stamp
        .source
        .as_ref()
        .ok_or(CompareError::InvalidInput("Missing source metadata"))?;
    let actual = scan(source, path, Some((staged, approved)), ctx, buffer)?;
    if &actual != approved || scan(staged.as_file(), staged.path(), None, ctx, buffer)? != actual {
        return Err(CompareError::SnapshotChanged);
    }
    Ok(())
}
