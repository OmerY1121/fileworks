//! Approval and preflight only. No filesystem mutations are implemented here.
use super::{DirectorySnapshot, check_directory_chain, multi::portable_key};
use crate::core::compare_merge::{
    CompareContext, CompareError, CompareMode, CompareResult, FileSnapshot, MergePreview,
    MergeResolution, MultiMergeOptions, MultiMergePreview, MultiProposal, SyncAction, SyncBaseline,
    SyncPreview, SyncSide, SyncState, merge_text_files, preview_folder_sync, preview_multi_merge,
};
use crate::core::identity::FileFingerprint;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub enum PlannedMergeOperation {
    CreateDirectory {
        destination: PathBuf,
    },
    CopyFile {
        source: PathBuf,
        destination: PathBuf,
        expected_source: FileFingerprint,
        expected_destination: Option<FileFingerprint>,
    },
    DeleteFile {
        destination: PathBuf,
        expected_destination: FileFingerprint,
    },
    WriteNewUtf8 {
        destination: PathBuf,
        contents: String,
    },
}

#[derive(Debug, PartialEq, Eq)]
enum PlanSource {
    Sync {
        preview: SyncPreview,
        baseline: Option<SyncBaseline>,
    },
    Multi {
        preview: MultiMergePreview,
        options: MultiMergeOptions,
        destination: PathBuf,
        roots: Vec<(PathBuf, DirectorySnapshot)>,
    },
    Text {
        inputs: [PathBuf; 3],
        fingerprints: [FileFingerprint; 3],
        preview: MergePreview,
        resolutions: Vec<MergeResolution>,
        destination: PathBuf,
        parent: DirectorySnapshot,
    },
}

/// Private fields prevent callers from editing the reviewed operation list.
/// Approval is an explicit in-process transition, not a serialized capability.
#[derive(Debug, PartialEq, Eq)]
pub struct MergePlanDraft {
    #[cfg(windows)]
    metadata: Vec<windows_metadata::Stamp>,
    source: PlanSource,
    operations: Vec<PlannedMergeOperation>,
}

#[derive(Debug)]
pub struct ApprovedMergePlan(MergePlanDraft);

impl MergePlanDraft {
    pub fn operations(&self) -> &[PlannedMergeOperation] {
        &self.operations
    }
    #[must_use]
    pub fn approve(self) -> ApprovedMergePlan {
        ApprovedMergePlan(self)
    }
}

impl ApprovedMergePlan {
    pub fn operations(&self) -> &[PlannedMergeOperation] {
        self.0.operations()
    }
    /// Rebuild using current observations. A changed plan is never silently accepted.
    /// Success is not a race-free guarantee and never authorizes direct unchecked writes.
    pub fn revalidate(&self, ctx: &mut CompareContext) -> CompareResult<()> {
        let fresh = match &self.0.source {
            PlanSource::Sync { preview, baseline } => {
                prepare_sync_plan(preview, baseline.as_ref(), ctx)?
            }
            PlanSource::Multi {
                preview,
                options,
                destination,
                ..
            } => prepare_multi_plan(preview, options, destination, ctx)?,
            PlanSource::Text {
                inputs,
                preview,
                resolutions,
                destination,
                ..
            } => prepare_text_plan(inputs, preview, resolutions, destination, ctx)?,
        };
        if fresh != self.0 {
            return Err(CompareError::SnapshotChanged);
        }
        ctx.check_cancelled()
    }
}

fn require_content(ctx: &CompareContext) -> CompareResult<()> {
    ctx.check_cancelled()?;
    if ctx.options().mode != CompareMode::Content {
        return Err(CompareError::InvalidInput(
            "Merge preflight requires content mode",
        ));
    }
    Ok(())
}
fn index(side: SyncSide) -> usize {
    if side == SyncSide::Left { 0 } else { 1 }
}
fn as_file(state: Option<&SyncState>) -> CompareResult<FileFingerprint> {
    match state {
        Some(SyncState::File(f)) => Ok(f.clone()),
        _ => Err(CompareError::InvalidInput("Missing expected file")),
    }
}
fn disjoint(a: &Path, b: &Path) -> CompareResult<()> {
    if a.starts_with(b) || b.starts_with(a) {
        return Err(CompareError::InvalidInput("Overlapping plan roots"));
    }
    Ok(())
}
fn canonical_directory(path: &Path, ctx: &CompareContext) -> CompareResult<PathBuf> {
    check_directory_chain(path, ctx)?;
    let canonical = fs::canonicalize(path)?;
    check_directory_chain(&canonical, ctx)?;
    Ok(canonical)
}

pub fn prepare_sync_plan(
    expected: &SyncPreview,
    baseline: Option<&SyncBaseline>,
    ctx: &mut CompareContext,
) -> CompareResult<MergePlanDraft> {
    require_content(ctx)?;
    let a = canonical_directory(&expected.roots[0], ctx)?;
    let b = canonical_directory(&expected.roots[1], ctx)?;
    disjoint(&a, &b)?;
    let fresh = preview_folder_sync(
        &expected.roots[0],
        &expected.roots[1],
        baseline,
        expected.options,
        ctx,
    )?;
    if &fresh != expected {
        return Err(CompareError::SnapshotChanged);
    }
    if !fresh.conflicts_resolved() {
        return Err(CompareError::InvalidInput(
            "Unresolved synchronization conflicts",
        ));
    }
    let mut operations = Vec::new();
    for entry in &fresh.entries {
        ctx.check_cancelled()?;
        portable_key(&entry.relative_path)?;
        let states = [entry.left.as_ref(), entry.right.as_ref()];
        let path = |i: usize| fresh.roots[i].join(&entry.relative_path);
        let op = match entry.action {
            SyncAction::NoChange | SyncAction::RetainRight => continue,
            SyncAction::CreateDirectory { target } => PlannedMergeOperation::CreateDirectory {
                destination: path(index(target)),
            },
            SyncAction::CopyFile { source, replace } => {
                let i = index(source);
                PlannedMergeOperation::CopyFile {
                    source: path(i),
                    destination: path(1 - i),
                    expected_source: as_file(states[i])?,
                    expected_destination: if replace {
                        Some(as_file(states[1 - i])?)
                    } else {
                        None
                    },
                }
            }
            SyncAction::DeleteFile { target } => PlannedMergeOperation::DeleteFile {
                destination: path(index(target)),
                expected_destination: as_file(states[index(target)])?,
            },
            SyncAction::Conflict(_) => {
                return Err(CompareError::InvalidInput(
                    "Unresolved synchronization conflict",
                ));
            }
        };
        operations.push(op);
    }
    ctx.check_cancelled()?;
    Ok(MergePlanDraft {
        #[cfg(windows)]
        metadata: windows_metadata::capture_plan(&operations, ctx)?,
        source: PlanSource::Sync {
            preview: fresh,
            baseline: baseline.cloned(),
        },
        operations,
    })
}

fn empty_destination(path: &Path, ctx: &CompareContext) -> CompareResult<DirectorySnapshot> {
    let before = DirectorySnapshot::capture(path, ctx)?;
    if let Some(entry) = fs::read_dir(path)?.next() {
        entry?;
        return Err(CompareError::InvalidInput(
            "Multi-merge destination must be empty",
        ));
    }
    before.verify(path, ctx)?;
    Ok(before)
}

/// Initial multi-merge execution scope: an existing empty destination, no overwrite.
pub fn prepare_multi_plan(
    expected: &MultiMergePreview,
    options: &MultiMergeOptions,
    destination: impl AsRef<Path>,
    ctx: &mut CompareContext,
) -> CompareResult<MergePlanDraft> {
    require_content(ctx)?;
    if !(2..=32).contains(&expected.sources.len()) {
        return Err(CompareError::InvalidInput("Invalid merge source count"));
    }
    let destination = destination.as_ref();
    let target = canonical_directory(destination, ctx)?;
    let target_snapshot = empty_destination(destination, ctx)?;
    let mut roots: Vec<(PathBuf, DirectorySnapshot)> =
        Vec::with_capacity(expected.sources.len() + 1);
    for source in &expected.sources {
        let canonical = canonical_directory(source, ctx)?;
        disjoint(&canonical, &target)?;
        let snapshot = DirectorySnapshot::capture(source, ctx)?;
        if snapshot.identity == target_snapshot.identity {
            return Err(CompareError::InvalidInput("Aliased destination"));
        }
        for (other, observed) in &roots {
            disjoint(&canonical, other)?;
            if snapshot.identity == observed.identity {
                return Err(CompareError::InvalidInput("Aliased source"));
            }
        }
        roots.push((canonical, snapshot));
    }
    let fresh = preview_multi_merge(&expected.sources, options, ctx)?;
    if &fresh != expected {
        return Err(CompareError::SnapshotChanged);
    }
    if !fresh.source_conflicts_resolved() {
        return Err(CompareError::InvalidInput("Unresolved merge conflicts"));
    }
    let mut operations = Vec::with_capacity(fresh.entries.len());
    for entry in &fresh.entries {
        ctx.check_cancelled()?;
        portable_key(&entry.relative_path)?;
        let destination = destination.join(&entry.relative_path);
        operations.push(match &entry.proposal {
            MultiProposal::CreateDirectory => {
                PlannedMergeOperation::CreateDirectory { destination }
            }
            MultiProposal::CopyFile {
                source_index,
                fingerprint,
            } => PlannedMergeOperation::CopyFile {
                source: fresh.sources[*source_index].join(&entry.relative_path),
                destination,
                expected_source: fingerprint.clone(),
                expected_destination: None,
            },
            _ => return Err(CompareError::InvalidInput("Unresolved merge proposal")),
        });
    }
    for (source, (_, snapshot)) in expected.sources.iter().zip(&roots) {
        snapshot.verify(source, ctx)?;
    }
    if empty_destination(destination, ctx)? != target_snapshot {
        return Err(CompareError::SnapshotChanged);
    }
    roots.push((target, target_snapshot));
    Ok(MergePlanDraft {
        #[cfg(windows)]
        metadata: windows_metadata::capture_plan(&operations, ctx)?,
        source: PlanSource::Multi {
            preview: fresh,
            options: options.clone(),
            destination: destination.to_path_buf(),
            roots,
        },
        operations,
    })
}

fn missing_target(path: &Path, ctx: &CompareContext) -> CompareResult<DirectorySnapshot> {
    let parent = path
        .parent()
        .ok_or(CompareError::InvalidInput("Missing output parent"))?;
    let filename = path
        .file_name()
        .ok_or(CompareError::InvalidInput("Missing output name"))?;
    let key = portable_key(Path::new(filename))?;
    super::super::snapshot::validate_path(path)?;
    let before = DirectorySnapshot::capture(parent, ctx)?;
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
        Ok(_) => return Err(CompareError::InvalidInput("Text output must not exist")),
    }
    // Fail closed on a portable case alias. Bound enumeration by the context entry limit.
    for (i, entry) in fs::read_dir(parent)?.enumerate() {
        ctx.check_cancelled()?;
        if i >= ctx.options().limits.max_entries() {
            return Err(CompareError::LimitExceeded(
                "Text destination parent entry limit",
            ));
        }
        let entry = entry?;
        if portable_key(Path::new(&entry.file_name()))? == key {
            return Err(CompareError::InvalidInput("Aliased text output"));
        }
    }
    before.verify(parent, ctx)?;
    Ok(before)
}

/// Resolved text is exported to a new UTF-8 file only (no implicit replacement).
pub fn prepare_text_plan(
    inputs: &[PathBuf; 3],
    expected: &MergePreview,
    resolutions: &[MergeResolution],
    destination: impl AsRef<Path>,
    ctx: &mut CompareContext,
) -> CompareResult<MergePlanDraft> {
    require_content(ctx)?;
    let destination = destination.as_ref();
    let parent = missing_target(destination, ctx)?;
    let mut fingerprints = Vec::with_capacity(3);
    let mut snapshots = Vec::with_capacity(3);
    for input in inputs {
        check_directory_chain(
            input
                .parent()
                .ok_or(CompareError::InvalidInput("Missing input parent"))?,
            ctx,
        )?;
        let snapshot = FileSnapshot::capture(input, ctx)?;
        if snapshot.bytes() > 4 * 1024 * 1024 {
            return Err(CompareError::LimitExceeded(
                "Text input size limit exceeded",
            ));
        }
        fingerprints.push(snapshot.fingerprint(ctx)?);
        snapshots.push(snapshot);
    }
    let fresh = merge_text_files(&inputs[0], &inputs[1], &inputs[2], ctx)?;
    if &fresh != expected {
        return Err(CompareError::SnapshotChanged);
    }
    let contents = fresh.resolve(resolutions, ctx)?;
    for (snapshot, fingerprint) in snapshots.iter().zip(&fingerprints) {
        if &snapshot.fingerprint(ctx)? != fingerprint {
            return Err(CompareError::SnapshotChanged);
        }
    }
    if missing_target(destination, ctx)? != parent {
        return Err(CompareError::SnapshotChanged);
    }
    let fingerprints = fingerprints
        .try_into()
        .map_err(|_| CompareError::InvalidInput("Invalid text input count"))?;
    Ok(MergePlanDraft {
        #[cfg(windows)]
        metadata: vec![windows_metadata::Stamp::default()],
        source: PlanSource::Text {
            inputs: (*inputs).clone(),
            fingerprints,
            preview: fresh,
            resolutions: resolutions.to_vec(),
            destination: destination.to_path_buf(),
            parent,
        },
        operations: vec![PlannedMergeOperation::WriteNewUtf8 {
            destination: destination.to_path_buf(),
            contents,
        }],
    })
}

#[cfg(any(test, windows))]
mod stream_copy;
#[cfg(windows)]
mod windows_metadata;

mod checkpoint;
pub use checkpoint::{MergeCheckpoint, prepare_merge_checkpoint, prepare_multi_volume_checkpoint};

pub use checkpoint::{MergeExecution, execute_merge_checkpoint};

pub use checkpoint::execute_merge_checkpoint_preserving_originals;

pub use checkpoint::{RecoveryReport, RecoveryStatus, inspect_merge_checkpoint};

pub use checkpoint::{
    OriginalRecoveryOutcome, restore_original_preserving_replacement, restore_retained_original,
};
