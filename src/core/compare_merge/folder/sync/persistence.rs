//! Explicit persistence of a verified common baseline in trusted local storage.
//! The checksum detects corruption, not malicious modification or replay.
use super::super::{
    DirectorySnapshot, check_directory_chain,
    state_io::{MAX_STATE_BYTES, read_state},
};
use super::{Content, SyncBaseline, validate_paths};
use crate::core::compare_merge::{CompareContext, CompareError, CompareResult};
use crate::core::identity::FileIdentity;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::{self, Write},
    path::{Path, PathBuf},
};

const MAGIC: &[u8] = b"FW-SYNC-1\n";
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored<'a> {
    roots: [PathBuf; 2],
    identities: [FileIdentity; 2],
    entries: Vec<(PathBuf, StoredContent<'a>)>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum StoredContent<'a> {
    Directory,
    File {
        bytes: u64,
        hash: std::borrow::Cow<'a, str>,
    },
}

struct Bounded(Vec<u8>);
impl Write for Bounded {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.len() > MAX_STATE_BYTES - MAGIC.len() - 32 - self.0.len() {
            return Err(io::Error::other("Baseline exceeds state size limit"));
        }
        self.0.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
fn validate_location(base: &SyncBaseline, path: &Path, ctx: &CompareContext) -> CompareResult<()> {
    let parent = path
        .parent()
        .ok_or(CompareError::InvalidInput("Missing baseline parent"))?;
    check_directory_chain(parent, ctx)?;
    let parent = parent.canonicalize()?;
    if base.roots[0].starts_with(&base.roots[1])
        || base.roots[1].starts_with(&base.roots[0])
        || base.identities[0] == base.identities[1]
    {
        return Err(CompareError::InvalidInput("Overlapping baseline roots"));
    }
    for (root, id) in base.roots.iter().zip(&base.identities) {
        if root.canonicalize()? != *root || DirectorySnapshot::capture(root, ctx)?.identity != *id {
            return Err(CompareError::SnapshotChanged);
        }
        if parent.starts_with(root) || DirectorySnapshot::capture(&parent, ctx)?.identity == *id {
            return Err(CompareError::InvalidInput(
                "Baseline must be outside sync roots",
            ));
        }
    }
    Ok(())
}
fn validate_entries(base: &SyncBaseline, ctx: &CompareContext) -> CompareResult<()> {
    if base.entries.len() > ctx.options().limits.max_entries() {
        return Err(CompareError::LimitExceeded("Baseline entry limit exceeded"));
    }
    validate_paths(base.entries.keys(), ctx)?;
    for (path, content) in &base.entries {
        ctx.check_cancelled()?;
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty())
            && !matches!(base.entries.get(parent), Some(Content::Directory))
        {
            return Err(CompareError::InvalidInput(
                "Missing baseline parent directory",
            ));
        }
        if let Content::File { hash, .. } = content
            && (hash.len() != 64
                || !hash
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
        {
            return Err(CompareError::InvalidInput("Invalid baseline hash"));
        }
    }
    Ok(())
}
/// Save to a new file only; use a fresh name for each baseline generation.
pub fn save_sync_baseline(
    base: &SyncBaseline,
    path: impl AsRef<Path>,
    ctx: &CompareContext,
) -> CompareResult<()> {
    let path = path.as_ref();
    validate_location(base, path, ctx)?;
    validate_entries(base, ctx)?;
    let stored = Stored {
        roots: base.roots.clone(),
        identities: base.identities.clone(),
        entries: base
            .entries
            .iter()
            .map(|(p, c)| {
                (
                    p.clone(),
                    match c {
                        Content::Directory => StoredContent::Directory,
                        Content::File { bytes, hash } => StoredContent::File {
                            bytes: *bytes,
                            hash: hash.as_str().into(),
                        },
                    },
                )
            })
            .collect(),
    };
    let mut bounded = Bounded(Vec::new());
    serde_json::to_writer(&mut bounded, &stored).map_err(io::Error::other)?;
    ctx.check_cancelled()?;
    let parent = path
        .parent()
        .ok_or(CompareError::InvalidInput("Missing baseline parent"))?;
    let mut staged = tempfile::Builder::new()
        .prefix(".fileworks-baseline-")
        .tempfile_in(parent)?;
    staged.write_all(MAGIC)?;
    staged.write_all(blake3::hash(&bounded.0).as_bytes())?;
    staged.write_all(&bounded.0)?;
    staged.as_file().sync_all()?;
    validate_location(base, path, ctx)?;
    ctx.check_cancelled()?;
    staged.persist_noclobber(path).map_err(|e| e.error)?;
    #[cfg(unix)]
    std::fs::File::open(parent)?.sync_all()?;
    Ok(())
}
/// Load only an application-owned baseline from trusted storage. Root identities
/// are checked without recapturing current content (which may have changed).
pub fn load_sync_baseline(
    path: impl AsRef<Path>,
    ctx: &mut CompareContext,
) -> CompareResult<SyncBaseline> {
    let path = path.as_ref();
    let data = read_state(path, ctx)?;
    let data = data
        .strip_prefix(MAGIC)
        .ok_or(CompareError::InvalidInput("Invalid baseline format"))?;
    if data.len() < 32 {
        return Err(CompareError::InvalidInput("Truncated baseline"));
    }
    let (hash, json) = data.split_at(32);
    if hash != blake3::hash(json).as_bytes() {
        return Err(CompareError::InvalidInput("Baseline checksum mismatch"));
    }
    let stored: Stored<'_> = serde_json::from_slice(json).map_err(io::Error::other)?;
    if stored.entries.len() > ctx.options().limits.max_entries() {
        return Err(CompareError::LimitExceeded("Baseline entry limit exceeded"));
    }
    let mut entries = BTreeMap::new();
    for (path, value) in stored.entries {
        ctx.check_cancelled()?;
        let content = match value {
            StoredContent::Directory => Content::Directory,
            StoredContent::File { bytes, hash } => Content::File {
                bytes,
                hash: hash.into_owned(),
            },
        };
        if entries.insert(path, content).is_some() {
            return Err(CompareError::InvalidInput("Duplicate baseline entry"));
        }
    }
    let base = SyncBaseline {
        roots: stored.roots,
        identities: stored.identities,
        entries,
    };
    validate_entries(&base, ctx)?;
    validate_location(&base, path, ctx)?;
    Ok(base)
}
