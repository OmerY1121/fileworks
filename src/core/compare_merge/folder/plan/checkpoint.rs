//! Persistent pre-execution checkpoint. Never changes a source or destination.
use super::{ApprovedMergePlan, PlanSource, PlannedMergeOperation, canonical_directory, disjoint};
use crate::core::compare_merge::{CompareContext, CompareError, CompareResult, FileSnapshot};
use crate::core::identity::{FileFingerprint, FileIdentity};
use serde::Serialize;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Serialize)]
struct CheckpointEntry {
    operation: &'static str,
    destination: PathBuf,
    source: Option<PathBuf>,
    expected_source: Option<FileFingerprint>,
    expected_destination: Option<FileFingerprint>,
    expected_parent: Option<FileIdentity>,
    backup: Option<String>,
    new_utf8_hash: Option<String>,
}

#[derive(Serialize)]
struct Manifest<'a> {
    schema: u32,
    state: &'static str,
    entries: &'a [CheckpointEntry],
}

/// Contains an approved plan and persistent backup files. Not an execution receipt.
#[derive(Debug)]
pub struct MergeCheckpoint {
    directory: PathBuf,
    plan: ApprovedMergePlan,
    entries: Vec<CheckpointEntry>,
}

impl MergeCheckpoint {
    pub fn directory(&self) -> &Path {
        &self.directory
    }
    pub fn plan(&self) -> &ApprovedMergePlan {
        &self.plan
    }
    pub fn backup_count(&self) -> usize {
        self.entries.iter().filter(|e| e.backup.is_some()).count()
    }
    pub fn backup_path(&self, operation_index: usize) -> Option<PathBuf> {
        self.entries
            .get(operation_index)?
            .backup
            .as_ref()
            .map(|name| self.directory.join(name))
    }
}

fn check_location(
    plan: &ApprovedMergePlan,
    parent: &Path,
    ctx: &CompareContext,
) -> CompareResult<PathBuf> {
    let parent = canonical_directory(parent, ctx)?;
    match &plan.0.source {
        PlanSource::Sync { preview, .. } => {
            for root in &preview.roots {
                disjoint(&parent, &canonical_directory(root, ctx)?)?;
            }
        }
        PlanSource::Multi { roots, .. } => {
            for (root, _) in roots {
                disjoint(&parent, root)?;
            }
        }
        PlanSource::Text {
            inputs,
            destination,
            ..
        } => {
            for path in inputs.iter().chain(std::iter::once(destination)) {
                let directory = path
                    .parent()
                    .ok_or(CompareError::InvalidInput("Missing plan parent"))?;
                disjoint(&parent, &canonical_directory(directory, ctx)?)?;
            }
        }
    }
    Ok(parent)
}

fn new_file(path: &Path) -> CompareResult<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    Ok(options.open(path)?)
}

fn backup_file(
    source: &Path,
    expected: &FileFingerprint,
    output: &Path,
    buffer: &mut [u8],
    ctx: &mut CompareContext,
) -> CompareResult<()> {
    let parent = source
        .parent()
        .ok_or(CompareError::InvalidInput("Missing backup source parent"))?;
    super::super::check_directory_chain(parent, ctx)?;
    let snapshot = FileSnapshot::capture(source, ctx)?;
    if snapshot.identity() != &expected.identity || snapshot.bytes() != expected.bytes {
        return Err(CompareError::SnapshotChanged);
    }
    ctx.require_read_budget(expected.bytes)?;
    let (mut input, metadata) = snapshot.open_for_comparison()?;
    let mut output_file = new_file(output)?;
    let mut hash = blake3::Hasher::new();
    let mut remaining = expected.bytes;
    while remaining != 0 {
        ctx.check_cancelled()?;
        let n = remaining.min(buffer.len() as u64) as usize;
        input.read_exact(&mut buffer[..n])?;
        ctx.account_read(n as u64)?;
        output_file.write_all(&buffer[..n])?;
        hash.update(&buffer[..n]);
        remaining -= n as u64;
    }
    snapshot.verify_handle(&input, &metadata)?;
    if hash.finalize().to_hex().to_string() != expected.hash {
        return Err(CompareError::SnapshotChanged);
    }
    output_file.sync_all()?;
    drop(output_file);
    // Independently read back the backup before declaring it prepared.
    let copied = FileSnapshot::capture(output, ctx)?.fingerprint(ctx)?;
    if copied.bytes != expected.bytes || copied.hash != expected.hash {
        return Err(CompareError::SnapshotChanged);
    }
    Ok(())
}

/// Store verified preimages of every destructive operation in a new checkpoint
/// directory. A failed or cancelled preparation publishes no ready manifest.
/// Use a trusted, local, access-controlled checkpoint parent. Path checks are
/// best effort, not protection against concurrent hostile filesystem mutation.
pub fn prepare_merge_checkpoint(
    plan: ApprovedMergePlan,
    parent: impl AsRef<Path>,
    ctx: &mut CompareContext,
) -> CompareResult<MergeCheckpoint> {
    let parent = check_location(&plan, parent.as_ref(), ctx)?;
    plan.revalidate(ctx)?;
    let directory = tempfile::Builder::new()
        .prefix("fileworks-checkpoint-")
        .tempdir_in(&parent)?;
    let mut entries = Vec::with_capacity(plan.operations().len());
    let mut buffer = vec![0u8; 64 * 1024];
    for (index, operation) in plan.operations().iter().enumerate() {
        ctx.check_cancelled()?;
        let (kind, destination, source, expected_source, expected_destination, new_utf8_hash) =
            match operation {
                PlannedMergeOperation::CreateDirectory { destination } => {
                    ("create_directory", destination, None, None, None, None)
                }
                PlannedMergeOperation::CopyFile {
                    source,
                    destination,
                    expected_source,
                    expected_destination,
                } => (
                    "copy_file",
                    destination,
                    Some(source.clone()),
                    Some(expected_source.clone()),
                    expected_destination.clone(),
                    None,
                ),
                PlannedMergeOperation::DeleteFile {
                    destination,
                    expected_destination,
                } => (
                    "delete_file",
                    destination,
                    None,
                    None,
                    Some(expected_destination.clone()),
                    None,
                ),
                PlannedMergeOperation::WriteNewUtf8 {
                    destination,
                    contents,
                } => (
                    "write_new_utf8",
                    destination,
                    None,
                    None,
                    None,
                    Some(blake3::hash(contents.as_bytes()).to_hex().to_string()),
                ),
            };
        let expected_parent = if expected_destination.is_some() {
            let parent = destination
                .parent()
                .ok_or(CompareError::InvalidInput("Missing destination parent"))?;
            Some(super::DirectorySnapshot::capture(parent, ctx)?.identity)
        } else {
            None
        };
        let backup = if let Some(expected) = &expected_destination {
            let name = format!("backup-{index:08}.bin");
            backup_file(
                destination,
                expected,
                &directory.path().join(&name),
                &mut buffer,
                ctx,
            )?;
            Some(name)
        } else {
            None
        };
        if let Some(expected) = &expected_parent {
            let parent = destination
                .parent()
                .ok_or(CompareError::InvalidInput("Missing destination parent"))?;
            if &super::DirectorySnapshot::capture(parent, ctx)?.identity != expected {
                return Err(CompareError::SnapshotChanged);
            }
        }
        entries.push(CheckpointEntry {
            operation: kind,
            destination: destination.clone(),
            source,
            expected_source,
            expected_destination,
            expected_parent,
            backup,
            new_utf8_hash,
        });
    }
    plan.revalidate(ctx)?;
    let manifest = Manifest {
        schema: 1,
        state: "prepared_not_executed",
        entries: &entries,
    };
    let pending = directory.path().join("manifest.pending");
    let mut file = new_file(&pending)?;
    serde_json::to_writer(&mut file, &manifest)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    file.sync_all()?;
    drop(file);
    ctx.check_cancelled()?;
    std::fs::rename(&pending, directory.path().join("manifest.json"))?;
    #[cfg(unix)]
    {
        File::open(directory.path())?.sync_all()?;
        File::open(&parent)?.sync_all()?;
    }
    ctx.check_cancelled()?;
    // Keep the verified recovery material across process restarts.
    let directory = directory.keep();
    Ok(MergeCheckpoint {
        directory,
        plan,
        entries,
    })
}

mod placement;

mod execution;
pub use execution::{MergeExecution, execute_merge_checkpoint};

pub use execution::execute_merge_checkpoint_preserving_originals;

mod recovery;
pub use recovery::{RecoveryReport, RecoveryStatus, inspect_merge_checkpoint};

mod restore;
pub use restore::{
    OriginalRecoveryOutcome, restore_original_preserving_replacement, restore_retained_original,
};
