//! Create-only by default; opt-in original-preserving replacement for validation.
//! Requires a trusted, quiescent local filesystem; path checks are not race-free.
use super::super::{ApprovedMergePlan, DirectorySnapshot, PlannedMergeOperation};
use super::MergeCheckpoint;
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

/// Partial outcomes are retained even if an operation or journal write fails.
/// Recovery after a process crash is manual; the journal is not an executable plan.
#[derive(Debug)]
pub struct MergeExecution {
    checkpoint: MergeCheckpoint,
    journal: File,
    created: Vec<Created>,
    parents: Vec<FileIdentity>,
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
        while let Some(created) = self.created.last() {
            ctx.check_cancelled()?;
            let path = match created {
                Created::File(p, _) | Created::Directory(p, _) | Created::Original(p, _, _) => p,
            };
            let parent_path = parent(path)?;
            super::super::super::check_directory_chain(parent_path, ctx)?;
            super::super::super::check_directory_chain(self.checkpoint.directory(), ctx)?;
            if self.parents.last() != Some(&DirectorySnapshot::capture(parent_path, ctx)?.identity)
                || DirectorySnapshot::capture(self.checkpoint.directory(), ctx)?.identity
                    != self.checkpoint_identity
            {
                return Err(CompareError::SnapshotChanged);
            }
            match created {
                Created::File(p, expected) => {
                    // Preserve replacements as whole file objects: the primary data hash
                    // does not cover alternate streams, ACLs or other metadata.
                    let mut replacement_backup = None;
                    if let Some(Created::Original(original_path, retained, original)) =
                        self.created.iter().rev().nth(1)
                        && original_path == p
                    {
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
                        self.checkpoint
                            .directory()
                            .join(format!("rollback-created-{:08}.bin", self.created.len()))
                    });
                    if !same_volume(&expected.identity, &self.checkpoint_identity) {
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
                    if self.parents.last()
                        != Some(&DirectorySnapshot::capture(parent_path, ctx)?.identity)
                        || DirectorySnapshot::capture(self.checkpoint.directory(), ctx)?.identity
                            != self.checkpoint_identity
                    {
                        return Err(CompareError::SnapshotChanged);
                    }
                    crate::core::moving::rename_no_replace(p, &backup)?;
                }
                Created::Original(p, retained, expected) => {
                    super::super::super::check_directory_chain(parent(retained)?, ctx)?;
                    require_missing(p)?;
                    if FileSnapshot::capture(retained, ctx)?.fingerprint(ctx)? != *expected {
                        return Err(CompareError::SnapshotChanged);
                    }
                    log(&mut self.journal, "restore_original_intent", Some(p))?;
                    ctx.check_cancelled()?;
                    if self.parents.last()
                        != Some(&DirectorySnapshot::capture(parent_path, ctx)?.identity)
                        || DirectorySnapshot::capture(self.checkpoint.directory(), ctx)?.identity
                            != self.checkpoint_identity
                    {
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
                    fs::remove_dir(p)?;
                }
            }
            let path = path.clone();
            let retained_file = matches!(created, Created::File(..) | Created::Original(..));
            self.created.pop();
            self.parents.pop();
            if retained_file {
                sync_directory(self.checkpoint.directory())?;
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
fn sync_directory(path: &Path) -> CompareResult<()> {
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
fn publish_file(
    op: &PlannedMergeOperation,
    path: &Path,
    ctx: &mut CompareContext,
    buffer: &mut [u8],
    journal: &mut File,
) -> CompareResult<FileFingerprint> {
    let parent_path = parent(path)?;
    let before = DirectorySnapshot::capture(parent_path, ctx)?;
    require_missing(path)?;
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
            ctx.require_read_budget(expected_source.bytes)?;
            let (mut input, metadata) = snapshot.open_for_comparison()?;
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
    if DirectorySnapshot::capture(parent_path, ctx)?.identity != before.identity {
        return Err(CompareError::SnapshotChanged);
    }
    ctx.check_cancelled()?;
    require_missing(path)?;
    let fingerprint = FileFingerprint {
        identity,
        bytes,
        hash,
    };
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

pub(super) fn same_volume(a: &FileIdentity, b: &FileIdentity) -> bool {
    match (a, b) {
        (FileIdentity::Unix { device: a, .. }, FileIdentity::Unix { device: b, .. }) => a == b,
        (FileIdentity::Windows { volume: a, .. }, FileIdentity::Windows { volume: b, .. }) => {
            a == b
        }
        _ => false,
    }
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
            // Every plan must be able to retain its newly created files on undo.
            // New parent directories may not exist yet; check the nearest existing ancestor.
            let mut ancestor = parent(destination)?;
            loop {
                match fs::symlink_metadata(ancestor) {
                    Ok(_) => break,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        ancestor = parent(ancestor)?
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            super::super::super::check_directory_chain(ancestor, ctx)?;
            if !same_volume(
                &DirectorySnapshot::capture(ancestor, ctx)?.identity,
                &directory.identity,
            ) {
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
                if !same_volume(&expected.identity, &directory.identity) {
                    return Err(CompareError::InvalidInput(
                        "Original retention requires the same filesystem",
                    ));
                }
                require_missing(&checkpoint.directory().join(format!("original-{i:08}.bin")))?;
                let backup = checkpoint
                    .backup_path(i)
                    .ok_or(CompareError::InvalidInput("Missing backup"))?;
                let verified = FileSnapshot::capture(backup, ctx)?.fingerprint(ctx)?;
                if verified.bytes != expected.bytes || verified.hash != expected.hash {
                    return Err(CompareError::SnapshotChanged);
                }
            }
        }
    }
    super::super::super::check_directory_chain(checkpoint.directory(), ctx)?;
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
    let mut parents = Vec::new();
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
            if !same_volume(&operation_parent, &directory.identity) {
                return Err(CompareError::InvalidInput("Destination filesystem changed"));
            }
            if DirectorySnapshot::capture(checkpoint.directory(), ctx)?.identity
                != directory.identity
            {
                return Err(CompareError::SnapshotChanged);
            }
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
                let retained = checkpoint.directory().join(format!("original-{i:08}.bin"));
                require_missing(&retained)?;
                // Intent contains both paths before the atomic no-replace move.
                serde_json::to_writer(&mut journal, &serde_json::json!({"event": "retain_original_intent", "path": destination, "retained": retained, "expected": expected}))
                    .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
                journal.write_all(b"\n")?;
                journal.sync_all()?;
                ctx.check_cancelled()?;
                if &DirectorySnapshot::capture(parent(destination)?, ctx)?.identity
                    != expected_parent
                    || DirectorySnapshot::capture(checkpoint.directory(), ctx)?.identity
                        != directory.identity
                {
                    return Err(CompareError::SnapshotChanged);
                }
                crate::core::moving::rename_no_replace(destination, &retained)?;
                created.push(Created::Original(
                    destination.clone(),
                    retained.clone(),
                    expected.clone(),
                ));
                parents.push(operation_parent.clone());
                sync_directory(parent(destination)?)?;
                sync_directory(checkpoint.directory())?;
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
            if DirectorySnapshot::capture(parent(destination)?, ctx)?.identity != operation_parent
                || DirectorySnapshot::capture(checkpoint.directory(), ctx)?.identity
                    != directory.identity
            {
                return Err(CompareError::SnapshotChanged);
            }
            match op {
                PlannedMergeOperation::CreateDirectory { .. } => {
                    fs::create_dir(destination)?;
                    // If capture fails, the unmatched intent remains for manual recovery.
                    let receipt_context = CompareContext::new(
                        ctx.options(),
                        crate::core::storage::ScanCancellation::new(),
                    );
                    let identity =
                        DirectorySnapshot::capture(destination, &receipt_context)?.identity;
                    created.push(Created::Directory(destination.clone(), identity));
                    parents.push(operation_parent);
                }
                _ => {
                    let fingerprint =
                        publish_file(op, destination, ctx, &mut buffer, &mut journal)?;
                    created.push(Created::File(destination.clone(), fingerprint));
                    parents.push(operation_parent);
                }
            }
            sync_directory(parent(destination)?)?;
            log(&mut journal, "created", Some(destination))?;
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
        parents,
        checkpoint_identity: directory.identity,
        failure,
    })
}
