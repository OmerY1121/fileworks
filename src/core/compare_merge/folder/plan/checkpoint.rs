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
    #[serde(skip_serializing_if = "Option::is_none")]
    retention_volume: Option<usize>,
}

#[derive(Debug, Serialize)]
struct VolumeLocation {
    directory: PathBuf,
    identity: FileIdentity,
}

#[derive(Serialize)]
struct Manifest<'a> {
    schema: u32,
    state: &'static str,
    entries: &'a [CheckpointEntry],
    #[serde(skip_serializing_if = "Option::is_none")]
    volumes: Option<&'a [VolumeLocation]>,
}

/// Contains an approved plan and persistent backup files. Not an execution receipt.
#[derive(Debug)]
pub struct MergeCheckpoint {
    directory: PathBuf,
    plan: ApprovedMergePlan,
    entries: Vec<CheckpointEntry>,
    volumes: Option<Vec<VolumeLocation>>,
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
        let entry = self.entries.get(operation_index)?;
        let directory = match &self.volumes {
            Some(volumes) => &volumes.get(entry.retention_volume?)?.directory,
            None => &self.directory,
        };
        entry.backup.as_ref().map(|name| directory.join(name))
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
    prepare_inner(plan, parent.as_ref(), None, ctx)
}

/// Prepare verified backups on explicitly approved, trusted local volumes.
/// The first parent hosts the central manifest; additional parents must be
/// disjoint from plan roots and each other, with one parent per volume.
/// Schema 2 is preparation-only until the multi-volume executor and recovery
/// are implemented. No source or destination is modified by preparation.
pub fn prepare_multi_volume_checkpoint(
    plan: ApprovedMergePlan,
    central_parent: impl AsRef<Path>,
    additional_parents: &[PathBuf],
    ctx: &mut CompareContext,
) -> CompareResult<MergeCheckpoint> {
    prepare_inner(plan, central_parent.as_ref(), Some(additional_parents), ctx)
}

fn prepare_inner(
    plan: ApprovedMergePlan,
    parent: &Path,
    additional_parents: Option<&[PathBuf]>,
    ctx: &mut CompareContext,
) -> CompareResult<MergeCheckpoint> {
    let parent = check_location(&plan, parent, ctx)?;
    plan.revalidate(ctx)?;
    let mut roots = vec![parent];
    let mut identities = vec![super::DirectorySnapshot::capture(&roots[0], ctx)?.identity];
    if let Some(additional) = additional_parents {
        if additional.len() > 31 {
            return Err(CompareError::LimitExceeded(
                "Checkpoint volume limit exceeded",
            ));
        }
        for candidate in additional {
            ctx.check_cancelled()?;
            let candidate = check_location(&plan, candidate, ctx)?;
            for root in &roots {
                disjoint(root, &candidate)?;
            }
            let identity = super::DirectorySnapshot::capture(&candidate, ctx)?.identity;
            if identities
                .iter()
                .any(|other| placement::same_volume(other, &identity))
            {
                return Err(CompareError::InvalidInput("Duplicate checkpoint volume"));
            }
            roots.push(candidate);
            identities.push(identity);
        }
    }
    // Resolve every operation before creating any checkpoint material. Legacy
    // preparation deliberately retains its existing single-volume behavior.
    let mappings = if additional_parents.is_some() {
        let mut mappings = Vec::with_capacity(plan.operations().len());
        for operation in plan.operations() {
            ctx.check_cancelled()?;
            let destination = match operation {
                PlannedMergeOperation::CreateDirectory { destination }
                | PlannedMergeOperation::CopyFile { destination, .. }
                | PlannedMergeOperation::DeleteFile { destination, .. }
                | PlannedMergeOperation::WriteNewUtf8 { destination, .. } => destination,
            };
            let identity = placement::destination_parent_identity(destination, ctx)?;
            mappings.push(placement::select_checkpoint(&identity, &identities)?);
        }
        Some(mappings)
    } else {
        None
    };
    let mut directories = Vec::with_capacity(roots.len());
    let mut locations = Vec::with_capacity(roots.len());
    for (root, identity) in roots.iter().zip(&identities) {
        ctx.check_cancelled()?;
        if super::DirectorySnapshot::capture(root, ctx)?.identity != *identity {
            return Err(CompareError::SnapshotChanged);
        }
        let directory = tempfile::Builder::new()
            .prefix("fileworks-checkpoint-")
            .tempdir_in(root)?;
        let snapshot = super::DirectorySnapshot::capture(directory.path(), ctx)?;
        if !placement::same_volume(&snapshot.identity, identity) {
            return Err(CompareError::SnapshotChanged);
        }
        locations.push(VolumeLocation {
            directory: directory.path().to_path_buf(),
            identity: snapshot.identity,
        });
        directories.push(directory);
    }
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
        let retention_volume = mappings.as_ref().map(|mapping| mapping[index]);
        let location = &locations[retention_volume.unwrap_or(0)];
        if (retention_volume.is_some() || expected_destination.is_some())
            && super::DirectorySnapshot::capture(&location.directory, ctx)?.identity
                != location.identity
        {
            return Err(CompareError::SnapshotChanged);
        }
        let backup = if let Some(expected) = &expected_destination {
            if retention_volume.is_some()
                && !placement::same_volume(&expected.identity, &location.identity)
            {
                return Err(CompareError::SnapshotChanged);
            }
            let name = format!("backup-{index:08}.bin");
            backup_file(
                destination,
                expected,
                &location.directory.join(&name),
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
            retention_volume,
        });
    }
    plan.revalidate(ctx)?;
    for (root, expected) in roots.iter().zip(&identities) {
        if super::DirectorySnapshot::capture(root, ctx)?.identity != *expected {
            return Err(CompareError::SnapshotChanged);
        }
    }
    for location in &locations {
        if super::DirectorySnapshot::capture(&location.directory, ctx)?.identity
            != location.identity
        {
            return Err(CompareError::SnapshotChanged);
        }
    }
    let volumes = mappings.as_ref().map(|_| locations.as_slice());
    let manifest = Manifest {
        schema: if volumes.is_some() { 2 } else { 1 },
        state: "prepared_not_executed",
        entries: &entries,
        volumes,
    };
    let central = &locations[0].directory;
    let pending = central.join("manifest.pending");
    let mut file = new_file(&pending)?;
    serde_json::to_writer(&mut file, &manifest)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    file.sync_all()?;
    drop(file);
    ctx.check_cancelled()?;
    // Flush each volume's backup directory before publishing the central manifest.
    #[cfg(unix)]
    for (root, location) in roots.iter().zip(&locations) {
        File::open(&location.directory)?.sync_all()?;
        File::open(root)?.sync_all()?;
    }
    ctx.check_cancelled()?;
    std::fs::rename(&pending, central.join("manifest.json"))?;
    #[cfg(unix)]
    File::open(central)?.sync_all()?;
    // No fallible operation after keeping the directories. On earlier errors
    // TempDir cleans up preparation artifacts; destination files stay untouched.
    let directory = central.to_path_buf();
    for directory in directories {
        let _ = directory.keep();
    }
    Ok(MergeCheckpoint {
        directory,
        plan,
        entries,
        volumes: mappings.map(|_| locations),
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
