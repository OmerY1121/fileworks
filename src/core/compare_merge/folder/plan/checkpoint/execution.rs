//! Create-only by default; opt-in original-preserving replacement for validation.
//! Requires a trusted, quiescent local filesystem; path checks are not race-free.
use super::super::{ApprovedMergePlan, DirectorySnapshot, PlannedMergeOperation};
use super::MergeCheckpoint;
use super::placement::{destination_parent_identity, same_volume};
use crate::core::compare_merge::{CompareContext, CompareError, CompareResult, FileSnapshot};
use crate::core::identity::{FileFingerprint, FileIdentity, identity_from_handle};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[derive(Debug)]
enum Created {
    File(PathBuf, FileFingerprint),
    Directory(PathBuf, FileIdentity),
    Original(PathBuf, PathBuf, FileFingerprint),
}

#[derive(Debug)]
struct Receipt {
    action: Created,
    parent: FileIdentity,
    operation: usize,
}

// Resolve only from the immutable, approved in-memory checkpoint. Persisted
// paths are evidence and never supply destinations or authorize a rename.
struct Retention<'a> {
    central: &'a Path,
    central_id: &'a FileIdentity,
    directory: &'a Path,
    identity: &'a FileIdentity,
}

impl Retention<'_> {
    fn verify(&self, ctx: &CompareContext) -> CompareResult<()> {
        if DirectorySnapshot::capture(self.central, ctx)?.identity != *self.central_id
            || (self.directory != self.central
                && DirectorySnapshot::capture(self.directory, ctx)?.identity != *self.identity)
        {
            return Err(CompareError::SnapshotChanged);
        }
        Ok(())
    }
}

impl MergeCheckpoint {
    /// Explicit validation API for trusted, idle local filesystems only.
    /// Full rollback requires the live receipt. Restart recovery is per original.
    /// Callers must bind every backup volume to explicit user selection and keep the live receipt for rollback.
    pub fn execute_multi_volume_preserving_originals(
        self,
        ctx: &mut CompareContext,
    ) -> CompareResult<MergeExecution> {
        let volumes = self.volumes.as_deref().ok_or(CompareError::InvalidInput(
            "A multi-volume checkpoint is required",
        ))?;
        if volumes.first().map(|v| v.directory.as_path()) != Some(self.directory()) {
            return Err(CompareError::SnapshotChanged);
        }
        for volume in volumes {
            if DirectorySnapshot::capture(&volume.directory, ctx)?.identity != volume.identity {
                return Err(CompareError::SnapshotChanged);
            }
        }
        let manifest = super::Manifest {
            schema: 2,
            state: "prepared_not_executed",
            entries: &self.entries,
            volumes: Some(volumes),
        };
        let stored = super::super::super::state_io::read_state(
            &self.directory().join("manifest.json"),
            ctx,
        )?;
        if stored != serde_json::to_vec(&manifest).map_err(std::io::Error::other)? {
            return Err(CompareError::SnapshotChanged);
        }
        drop(stored);
        run_checkpoint(self, true, ctx)
    }

    fn retention<'a>(
        &'a self,
        operation: usize,
        central_id: &'a FileIdentity,
    ) -> CompareResult<Retention<'a>> {
        let central = self.directory();
        let (directory, identity) = if let Some(volumes) = &self.volumes {
            if volumes.first().map(|v| &v.identity) != Some(central_id) {
                return Err(CompareError::SnapshotChanged);
            }
            let location = self
                .entries
                .get(operation)
                .and_then(|entry| entry.retention_volume)
                .and_then(|index| volumes.get(index))
                .ok_or(CompareError::InvalidInput("Missing retention volume"))?;
            (location.directory.as_path(), &location.identity)
        } else {
            (central, central_id)
        };
        Ok(Retention {
            central,
            central_id,
            directory,
            identity,
        })
    }
}

/// Partial outcomes are retained even if an operation or journal write fails.
/// Recovery after a process crash is manual; the journal is not an executable plan.
#[derive(Debug)]
pub struct MergeExecution {
    checkpoint: MergeCheckpoint,
    journal: File,
    created: Vec<Receipt>,
    checkpoint_identity: FileIdentity,
    failure: Option<CompareError>,
}

impl MergeExecution {
    pub fn checkpoint_directory(&self) -> &Path {
        self.checkpoint.directory()
    }
    pub fn created_count(&self) -> usize {
        self.created.len()
    }
    pub fn failure(&self) -> Option<&CompareError> {
        self.failure.as_ref()
    }
    pub fn completed(&self) -> bool {
        self.failure.is_none()
    }

    /// Only undo files whose identity AND content still match the receipt.
    /// Remove directories only when empty and still the same directory.
    /// Use a fresh context; an execution cancellation must not block recovery.
    /// Stop on first unsafe or failed operation. Never recursively remove anything.
    pub fn rollback(&mut self, ctx: &mut CompareContext) -> CompareResult<()> {
        while let Some(receipt) = self.created.last() {
            let created = &receipt.action;
            let location = self
                .checkpoint
                .retention(receipt.operation, &self.checkpoint_identity)?;
            location.verify(ctx)?;
            ctx.check_cancelled()?;
            let path = match created {
                Created::File(p, _) | Created::Directory(p, _) | Created::Original(p, _, _) => p,
            };
            let parent_path = parent(path)?;
            if DirectorySnapshot::capture(parent_path, ctx)?.identity != receipt.parent
                || !same_volume(&receipt.parent, location.identity)
            {
                return Err(CompareError::SnapshotChanged);
            }
            match created {
                Created::File(p, expected) => {
                    // Preserve replacements as whole file objects: the primary data hash
                    // does not cover alternate streams, ACLs or other metadata.
                    let mut replacement_backup = None;
                    if let Some(Receipt {
                        action: Created::Original(original_path, retained, original),
                        operation,
                        ..
                    }) = self.created.iter().rev().nth(1)
                        && original_path == p
                    {
                        if *operation != receipt.operation
                            || parent(retained)? != location.directory
                        {
                            return Err(CompareError::SnapshotChanged);
                        }
                        super::super::super::check_directory_chain(parent(retained)?, ctx)?;
                        if FileSnapshot::capture(retained, ctx)?.fingerprint(ctx)? != *original {
                            return Err(CompareError::SnapshotChanged);
                        }
                        let backup = retained.with_extension("replacement.bin");
                        require_missing(&backup)?;
                        replacement_backup = Some(backup);
                    }
                    if FileSnapshot::capture(p, ctx)?.fingerprint(ctx)? != *expected {
                        return Err(CompareError::SnapshotChanged);
                    }
                    let backup = replacement_backup.unwrap_or_else(|| {
                        location
                            .directory
                            .join(format!("rollback-created-{:08}.bin", self.created.len()))
                    });
                    if !same_volume(&expected.identity, location.identity) {
                        return Err(CompareError::InvalidInput(
                            "Rollback retention requires the same filesystem",
                        ));
                    }
                    require_missing(&backup)?;
                    // A content hash does not cover ADS, extended attributes or ACLs.
                    // Retain every created file object rather than unlinking it.
                    serde_json::to_writer(&mut self.journal, &serde_json::json!({"event": "undo_intent", "path": p, "retained": backup, "expected": expected}))
                        .map_err(std::io::Error::other)?;
                    self.journal.write_all(b"\n")?;
                    self.journal.sync_all()?;
                    ctx.check_cancelled()?;
                    location.verify(ctx)?;
                    if DirectorySnapshot::capture(parent_path, ctx)?.identity != receipt.parent {
                        return Err(CompareError::SnapshotChanged);
                    }
                    crate::core::moving::rename_no_replace(p, &backup)?;
                }
                Created::Original(p, retained, expected) => {
                    super::super::super::check_directory_chain(parent(retained)?, ctx)?;
                    require_missing(p)?;
                    if parent(retained)? != location.directory
                        || !same_volume(&expected.identity, location.identity)
                        || FileSnapshot::capture(retained, ctx)?.fingerprint(ctx)? != *expected
                    {
                        return Err(CompareError::SnapshotChanged);
                    }
                    log(&mut self.journal, "restore_original_intent", Some(p))?;
                    ctx.check_cancelled()?;
                    location.verify(ctx)?;
                    if DirectorySnapshot::capture(parent_path, ctx)?.identity != receipt.parent {
                        return Err(CompareError::SnapshotChanged);
                    }
                    crate::core::moving::rename_no_replace(retained, p)?;
                }
                Created::Directory(p, expected) => {
                    if DirectorySnapshot::capture(p, ctx)?.identity != *expected {
                        return Err(CompareError::SnapshotChanged);
                    }
                    log(&mut self.journal, "undo_intent", Some(p))?;
                    ctx.check_cancelled()?;
                    location.verify(ctx)?;
                    if DirectorySnapshot::capture(parent_path, ctx)?.identity != receipt.parent
                        || DirectorySnapshot::capture(p, ctx)?.identity != *expected
                    {
                        return Err(CompareError::SnapshotChanged);
                    }
                    fs::remove_dir(p)?;
                }
            }
            let path = path.clone();
            let retained_file = matches!(created, Created::File(..) | Created::Original(..));
            self.created.pop();
            if retained_file {
                sync_directory(location.directory)?;
            }
            sync_directory(parent(&path)?)?;
            log(&mut self.journal, "undone", Some(&path))?;
        }
        log(&mut self.journal, "rollback_completed", None)
    }
}

fn parent(path: &Path) -> CompareResult<&Path> {
    path.parent()
        .ok_or(CompareError::InvalidInput("Missing execution parent"))
}
pub(super) fn sync_directory(path: &Path) -> CompareResult<()> {
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}
fn log(file: &mut File, event: &str, path: Option<&Path>) -> CompareResult<()> {
    serde_json::to_writer(
        &mut *file,
        &serde_json::json!({"event": event, "path": path}),
    )
    .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    Ok(())
}
fn require_create_only(plan: &ApprovedMergePlan) -> CompareResult<()> {
    for op in plan.operations() {
        if matches!(
            op,
            PlannedMergeOperation::DeleteFile { .. }
                | PlannedMergeOperation::CopyFile {
                    expected_destination: Some(_),
                    ..
                }
        ) {
            return Err(CompareError::InvalidInput(
                "Destructive execution is not supported",
            ));
        }
    }
    Ok(())
}
fn require_missing(path: &Path) -> CompareResult<()> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
        Ok(_) => Err(CompareError::SnapshotChanged),
    }
}
struct StagedFile {
    file: tempfile::NamedTempFile,
    fingerprint: FileFingerprint,
}

// Finish all fallible source copying and verification while any original is
// still in place. Only the final no-clobber publication needs an empty target.
fn stage_file(
    plan: &ApprovedMergePlan,
    index: usize,
    path: &Path,
    ctx: &mut CompareContext,
    buffer: &mut [u8],
    expected_parent: &FileIdentity,
) -> CompareResult<StagedFile> {
    let op = &plan.operations()[index];
    let parent_path = parent(path)?;
    if &DirectorySnapshot::capture(parent_path, ctx)?.identity != expected_parent {
        return Err(CompareError::SnapshotChanged);
    }
    let mut staged = tempfile::Builder::new()
        .prefix(".fileworks-stage-")
        .tempfile_in(parent_path)?;
    let (bytes, hash) = match op {
        PlannedMergeOperation::CopyFile {
            source,
            expected_source,
            ..
        } => {
            super::super::super::check_directory_chain(parent(source)?, ctx)?;
            let snapshot = FileSnapshot::capture(source, ctx)?;
            if snapshot.identity() != &expected_source.identity
                || snapshot.bytes() != expected_source.bytes
            {
                return Err(CompareError::SnapshotChanged);
            }
            let (mut input, metadata) = snapshot.open_for_comparison()?;
            #[cfg(windows)]
            super::super::windows_metadata::stage(
                &input,
                source,
                &staged,
                &plan.0.metadata[index],
                ctx,
                buffer,
            )?;
            ctx.require_read_budget(expected_source.bytes)?;
            let mut remaining = expected_source.bytes;
            let mut hasher = blake3::Hasher::new();
            while remaining != 0 {
                ctx.check_cancelled()?;
                let n = remaining.min(buffer.len() as u64) as usize;
                input.read_exact(&mut buffer[..n])?;
                ctx.account_read(n as u64)?;
                staged.write_all(&buffer[..n])?;
                hasher.update(&buffer[..n]);
                remaining -= n as u64;
            }
            snapshot.verify_handle(&input, &metadata)?;
            let hash = hasher.finalize().to_hex().to_string();
            if hash != expected_source.hash {
                return Err(CompareError::SnapshotChanged);
            }
            (expected_source.bytes, hash)
        }
        PlannedMergeOperation::WriteNewUtf8 { contents, .. } => {
            for chunk in contents.as_bytes().chunks(buffer.len()) {
                ctx.check_cancelled()?;
                staged.write_all(chunk)?;
            }
            (
                contents.len() as u64,
                blake3::hash(contents.as_bytes()).to_hex().to_string(),
            )
        }
        _ => return Err(CompareError::InvalidInput("Expected a new file operation")),
    };
    staged.as_file().sync_all()?;
    let identity = identity_from_handle(staged.as_file())?;
    // Verify staging contents before making the destination visible.
    let verified = FileSnapshot::capture(staged.path(), ctx)?.fingerprint(ctx)?;
    if verified.identity != identity || verified.bytes != bytes || verified.hash != hash {
        return Err(CompareError::SnapshotChanged);
    }
    if &DirectorySnapshot::capture(parent_path, ctx)?.identity != expected_parent {
        return Err(CompareError::SnapshotChanged);
    }
    ctx.check_cancelled()?;
    Ok(StagedFile {
        file: staged,
        fingerprint: verified,
    })
}

fn publish_file(
    staged: StagedFile,
    path: &Path,
    ctx: &mut CompareContext,
    journal: &mut File,
    location: &Retention<'_>,
    expected_parent: &FileIdentity,
) -> CompareResult<FileFingerprint> {
    let parent_path = parent(path)?;
    let before = DirectorySnapshot::capture(parent_path, ctx)?;
    if &before.identity != expected_parent {
        return Err(CompareError::SnapshotChanged);
    }
    require_missing(path)?;
    let StagedFile {
        file: staged,
        fingerprint,
    } = staged;
    if identity_from_handle(staged.as_file())? != fingerprint.identity {
        return Err(CompareError::SnapshotChanged);
    }
    // Persist identity before publication: a crash can happen before the receipt
    // is recorded. This record alone never authorizes deletion.
    serde_json::to_writer(
        &mut *journal,
        &serde_json::json!({
            "event": "publish_intent", "path": path, "expected": fingerprint,
            "expected_parent": before.identity,
        }),
    )
    .map_err(std::io::Error::other)?;
    journal.write_all(b"\n")?;
    journal.sync_all()?;
    ctx.check_cancelled()?;
    if DirectorySnapshot::capture(parent_path, ctx)?.identity != before.identity {
        return Err(CompareError::SnapshotChanged);
    }
    require_missing(path)?;
    location.verify(ctx)?;
    let _file = staged.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(fingerprint)
}

/// Execute a checkpoint once, on a trusted filesystem. Preflight rejects the entire
/// plan if it contains any destructive operations. A failed execution returns a
/// receipt for completed operations; no automatic destructive rollback is attempted.
pub fn execute_merge_checkpoint(
    checkpoint: MergeCheckpoint,
    ctx: &mut CompareContext,
) -> CompareResult<MergeExecution> {
    require_create_only(checkpoint.plan())?;
    execute_inner(checkpoint, false, ctx)
}

/// Explicit opt-in for integration testing on a trusted, quiescent local filesystem.
/// Retains the original file object, not merely a copy of its unnamed data stream.
/// Cross-volume moves, existing quarantine names and stale plans are rejected.
/// Explicit desktop opt-in is available for development validation only.
pub fn execute_merge_checkpoint_preserving_originals(
    checkpoint: MergeCheckpoint,
    ctx: &mut CompareContext,
) -> CompareResult<MergeExecution> {
    execute_inner(checkpoint, true, ctx)
}

fn expected_original(op: &PlannedMergeOperation) -> Option<&FileFingerprint> {
    match op {
        PlannedMergeOperation::DeleteFile {
            expected_destination,
            ..
        } => Some(expected_destination),
        PlannedMergeOperation::CopyFile {
            expected_destination,
            ..
        } => expected_destination.as_ref(),
        _ => None,
    }
}
fn execute_inner(
    checkpoint: MergeCheckpoint,
    preserve_originals: bool,
    ctx: &mut CompareContext,
) -> CompareResult<MergeExecution> {
    if checkpoint.volumes.is_some() {
        return Err(CompareError::InvalidInput(
            "Multi-volume execution is not supported yet",
        ));
    }
    run_checkpoint(checkpoint, preserve_originals, ctx)
}

fn run_checkpoint(
    checkpoint: MergeCheckpoint,
    preserve_originals: bool,
    ctx: &mut CompareContext,
) -> CompareResult<MergeExecution> {
    checkpoint.plan().revalidate(ctx)?;
    super::super::super::check_directory_chain(checkpoint.directory(), ctx)?;
    let directory = DirectorySnapshot::capture(checkpoint.directory(), ctx)?;
    {
        for (i, op) in checkpoint.plan().operations().iter().enumerate() {
            ctx.check_cancelled()?;
            let destination = match op {
                PlannedMergeOperation::CreateDirectory { destination }
                | PlannedMergeOperation::CopyFile { destination, .. }
                | PlannedMergeOperation::WriteNewUtf8 { destination, .. }
                | PlannedMergeOperation::DeleteFile { destination, .. } => destination,
            };
            // Each destination needs a same-volume retention location before any writes.
            let identity = destination_parent_identity(destination, ctx)?;
            let location = checkpoint.retention(i, &directory.identity)?;
            if !same_volume(&identity, location.identity) {
                return Err(CompareError::InvalidInput(
                    "Rollback retention requires the same filesystem for every destination",
                ));
            }
            if let Some(expected) = expected_original(op) {
                let entry = checkpoint
                    .entries
                    .get(i)
                    .ok_or(CompareError::InvalidInput("Missing checkpoint entry"))?;
                let expected_parent =
                    entry
                        .expected_parent
                        .as_ref()
                        .ok_or(CompareError::InvalidInput(
                            "Missing checkpoint parent identity",
                        ))?;
                if &DirectorySnapshot::capture(parent(&entry.destination)?, ctx)?.identity
                    != expected_parent
                {
                    return Err(CompareError::SnapshotChanged);
                }
                if !same_volume(&expected.identity, location.identity) {
                    return Err(CompareError::InvalidInput(
                        "Original retention requires the same filesystem",
                    ));
                }
                require_missing(&location.directory.join(format!("original-{i:08}.bin")))?;
                let backup = checkpoint
                    .backup_path(i)
                    .ok_or(CompareError::InvalidInput("Missing backup"))?;
                let verified = FileSnapshot::capture(backup, ctx)?.fingerprint(ctx)?;
                if !same_volume(&verified.identity, location.identity)
                    || verified.bytes != expected.bytes
                    || verified.hash != expected.hash
                {
                    return Err(CompareError::SnapshotChanged);
                }
            }
        }
    }
    if DirectorySnapshot::capture(checkpoint.directory(), ctx)?.identity != directory.identity {
        return Err(CompareError::SnapshotChanged);
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut journal = options.open(checkpoint.directory().join("execution.jsonl"))?;
    log(&mut journal, "started", None)?;
    sync_directory(checkpoint.directory())?;
    let mut created = Vec::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let result = (|| -> CompareResult<()> {
        let operations = checkpoint.plan().operations();
        let mut order: Vec<_> = (0..operations.len()).collect();
        order.sort_by_key(|&i| match &operations[i] {
            PlannedMergeOperation::CreateDirectory { destination } => {
                (0, destination.components().count())
            }
            _ => (1, 0),
        });
        for i in order {
            ctx.check_cancelled()?;
            let op = &operations[i];
            let destination = match op {
                PlannedMergeOperation::CreateDirectory { destination }
                | PlannedMergeOperation::CopyFile { destination, .. }
                | PlannedMergeOperation::WriteNewUtf8 { destination, .. }
                | PlannedMergeOperation::DeleteFile { destination, .. } => destination,
            };
            super::super::super::check_directory_chain(parent(destination)?, ctx)?;
            let operation_parent = DirectorySnapshot::capture(parent(destination)?, ctx)?.identity;
            let location = checkpoint.retention(i, &directory.identity)?;
            location.verify(ctx)?;
            if !same_volume(&operation_parent, location.identity) {
                return Err(CompareError::InvalidInput("Destination filesystem changed"));
            }
            let staged = match op {
                PlannedMergeOperation::CopyFile { .. }
                | PlannedMergeOperation::WriteNewUtf8 { .. } => {
                    if expected_original(op).is_none() {
                        require_missing(destination)?;
                    }
                    Some(stage_file(
                        checkpoint.plan(),
                        i,
                        destination,
                        ctx,
                        &mut buffer,
                        &operation_parent,
                    )?)
                }
                _ => None,
            };
            if let Some(expected) = expected_original(op) {
                if !preserve_originals {
                    return Err(CompareError::InvalidInput(
                        "Destructive execution is not supported",
                    ));
                }
                if FileSnapshot::capture(destination, ctx)?.fingerprint(ctx)? != *expected {
                    return Err(CompareError::SnapshotChanged);
                }
                let expected_parent = checkpoint
                    .entries
                    .get(i)
                    .and_then(|entry| entry.expected_parent.as_ref())
                    .ok_or(CompareError::InvalidInput(
                        "Missing checkpoint parent identity",
                    ))?;
                if &DirectorySnapshot::capture(parent(destination)?, ctx)?.identity
                    != expected_parent
                {
                    return Err(CompareError::SnapshotChanged);
                }
                let retained = location.directory.join(format!("original-{i:08}.bin"));
                require_missing(&retained)?;
                // Intent contains both paths before the atomic no-replace move.
                serde_json::to_writer(&mut journal, &serde_json::json!({"event": "retain_original_intent", "path": destination, "retained": retained, "expected": expected}))
                    .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
                journal.write_all(b"\n")?;
                journal.sync_all()?;
                ctx.check_cancelled()?;
                if &DirectorySnapshot::capture(parent(destination)?, ctx)?.identity
                    != expected_parent
                {
                    return Err(CompareError::SnapshotChanged);
                }
                location.verify(ctx)?;
                crate::core::moving::rename_no_replace(destination, &retained)?;
                created.push(Receipt {
                    action: Created::Original(
                        destination.clone(),
                        retained.clone(),
                        expected.clone(),
                    ),
                    parent: operation_parent.clone(),
                    operation: i,
                });
                sync_directory(parent(destination)?)?;
                sync_directory(location.directory)?;
                if FileSnapshot::capture(&retained, ctx)?.fingerprint(ctx)? != *expected {
                    return Err(CompareError::SnapshotChanged);
                }
                log(&mut journal, "original_retained", Some(destination))?;
                if matches!(op, PlannedMergeOperation::DeleteFile { .. }) {
                    continue;
                }
            }
            require_missing(destination)?;
            log(&mut journal, "intent", Some(destination))?;
            ctx.check_cancelled()?;
            location.verify(ctx)?;
            if DirectorySnapshot::capture(parent(destination)?, ctx)?.identity != operation_parent {
                return Err(CompareError::SnapshotChanged);
            }
            let action = match op {
                PlannedMergeOperation::CreateDirectory { .. } => {
                    fs::create_dir(destination)?;
                    // If capture fails, the unmatched intent remains for manual recovery.
                    let receipt_context = CompareContext::new(
                        ctx.options(),
                        crate::core::storage::ScanCancellation::new(),
                    );
                    let identity =
                        DirectorySnapshot::capture(destination, &receipt_context)?.identity;
                    Created::Directory(destination.clone(), identity)
                }
                _ => {
                    let staged = staged.ok_or(CompareError::InvalidInput("Missing staged file"))?;
                    let fingerprint = publish_file(
                        staged,
                        destination,
                        ctx,
                        &mut journal,
                        &location,
                        &operation_parent,
                    )?;
                    Created::File(destination.clone(), fingerprint)
                }
            };
            let directory_identity = match &action {
                Created::Directory(_, identity) => Some(identity.clone()),
                _ => None,
            };
            created.push(Receipt {
                action,
                parent: operation_parent.clone(),
                operation: i,
            });
            sync_directory(parent(destination)?)?;
            if let Some(identity) = directory_identity {
                serde_json::to_writer(&mut journal, &serde_json::json!({"event":"created","path":destination,"directory_identity":identity,"expected_parent":operation_parent})).map_err(std::io::Error::other)?;
                journal.write_all(b"\n")?;
                journal.sync_all()?;
            } else {
                log(&mut journal, "created", Some(destination))?;
            }
        }
        ctx.check_cancelled()?;
        log(&mut journal, "completed", None)
    })();
    let failure = result.err();
    if failure.is_some() {
        let _ = log(&mut journal, "incomplete", None);
    }
    Ok(MergeExecution {
        checkpoint,
        journal,
        created,
        checkpoint_identity: directory.identity,
        failure,
    })
}
