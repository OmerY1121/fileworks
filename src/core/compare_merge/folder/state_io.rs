//! Bounded reads of trusted local state files. Never follows journal-supplied paths.
use super::{CompareContext, CompareError, CompareResult, FileSnapshot, check_directory_chain};
use std::{io::Read, path::Path};

pub(super) const MAX_STATE_BYTES: usize = 32 * 1024 * 1024;

pub(super) fn read_state(path: &Path, ctx: &mut CompareContext) -> CompareResult<Vec<u8>> {
    check_directory_chain(
        path.parent()
            .ok_or(CompareError::InvalidInput("Missing state parent"))?,
        ctx,
    )?;
    let snapshot = FileSnapshot::capture(path, ctx)?;
    if snapshot.bytes() > MAX_STATE_BYTES as u64 {
        return Err(CompareError::LimitExceeded("State file too large"));
    }
    ctx.require_read_budget(snapshot.bytes())?;
    let (mut file, metadata) = snapshot.open_for_comparison()?;
    let mut bytes = vec![0; snapshot.bytes() as usize];
    for chunk in bytes.chunks_mut(64 * 1024) {
        ctx.check_cancelled()?;
        file.read_exact(chunk)?;
        ctx.account_read(chunk.len() as u64)?;
    }
    snapshot.verify_handle(&file, &metadata)?;
    ctx.check_cancelled()?;
    Ok(bytes)
}
