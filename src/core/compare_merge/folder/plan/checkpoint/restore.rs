//! Explicit, single-file crash recovery. Never removes or overwrites a destination.
mod batch;
mod created;
mod volume;
use super::super::super::state_io::read_state;
use super::super::{
    DirectorySnapshot, canonical_directory, disjoint, missing_target, require_content,
};
use crate::core::compare_merge::{CompareContext, CompareError, CompareResult, FileSnapshot};
use crate::core::identity::{FileFingerprint, FileIdentity};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    fs::{File, OpenOptions},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum OriginalRecoveryOutcome {
    Restored,
    OriginalAlreadyPresent,
}

#[derive(Deserialize)]
struct Manifest {
    schema: u32,
    state: String,
    entries: Vec<Entry>,
    volumes: Option<Vec<Volume>>,
}
#[derive(Deserialize)]
struct Volume {
    directory: PathBuf,
    identity: FileIdentity,
}
#[derive(Deserialize)]
struct Entry {
    operation: String,
    destination: PathBuf,
    expected_destination: Option<FileFingerprint>,
    expected_source: Option<FileFingerprint>,
    new_utf8_hash: Option<String>,
    expected_parent: Option<FileIdentity>,
    backup: Option<String>,
    retention_volume: Option<usize>,
}
#[derive(Deserialize)]
struct Event {
    event: String,
    path: Option<PathBuf>,
    retained: Option<PathBuf>,
    directory_identity: Option<FileIdentity>,
    expected: Option<FileFingerprint>,
    expected_parent: Option<FileIdentity>,
}
fn invalid() -> CompareError {
    CompareError::InvalidInput("Unverified or unsupported recovery record")
}
fn missing(path: &Path) -> CompareResult<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(false),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e.into()),
    }
}
fn append(file: &mut File, event: &str, destination: &Path) -> CompareResult<()> {
    serde_json::to_writer(
        &mut *file,
        &serde_json::json!({"event":event,"path":destination}),
    )
    .map_err(std::io::Error::other)?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    Ok(())
}

/// Explicitly restore ONE retained original from an interrupted execution.
/// The caller must independently select/approve the exact destination, and ensure
/// the checkpoint is trusted, private, and no execution or other writer is active.
/// Records are not authenticated. Legacy manifests without a parent identity
/// require manual review. Checks do not eliminate hostile path races.
/// If a replacement is present, leave both files untouched for manual review.
/// No deletion, recursive operations, or fallback to copy-and-delete is allowed.
/// Errors after publication may leave the original restored; retry with a fresh
/// context to distinguish this by file identity. Does not complete whole rollback.
pub fn restore_retained_original(
    directory: impl AsRef<Path>,
    index: usize,
    destination: impl AsRef<Path>,
    ctx: &mut CompareContext,
) -> CompareResult<OriginalRecoveryOutcome> {
    restore_inner(
        directory.as_ref(),
        index,
        destination.as_ref(),
        false,
        None,
        ctx,
    )
}

/// Explicit opt-in recovery of an interrupted replacement. A matching published
/// replacement is retained as a whole file object before restoring the original.
/// Trusted private checkpoint and quiescent local filesystem required. This is
/// not automatic recovery and does not authorize removal of any file object.
pub fn restore_original_preserving_replacement(
    directory: impl AsRef<Path>,
    index: usize,
    destination: impl AsRef<Path>,
    ctx: &mut CompareContext,
) -> CompareResult<OriginalRecoveryOutcome> {
    restore_inner(
        directory.as_ref(),
        index,
        destination.as_ref(),
        true,
        None,
        ctx,
    )
}

fn restore_inner(
    directory: &Path,
    index: usize,
    destination: &Path,
    preserve_replacement: bool,
    approved_retention: Option<&Path>,
    ctx: &mut CompareContext,
) -> CompareResult<OriginalRecoveryOutcome> {
    restore_checked(
        directory,
        index,
        destination,
        preserve_replacement,
        approved_retention,
        Pass::Single,
        ctx,
    )?
    .ok_or_else(invalid)
}

#[derive(PartialEq, Eq)]
enum Pass {
    Single,
    Preflight,
    Apply,
}

fn restore_checked(
    directory: &Path,
    index: usize,
    destination: &Path,
    preserve_replacement: bool,
    approved_retention: Option<&Path>,
    pass: Pass,
    ctx: &mut CompareContext,
) -> CompareResult<Option<OriginalRecoveryOutcome>> {
    require_content(ctx)?;
    let directory = canonical_directory(directory, ctx)?;
    super::super::super::super::snapshot::validate_path(destination)?;
    let parent = destination.parent().ok_or_else(invalid)?;
    let canonical_parent = canonical_directory(parent, ctx)?;
    if parent != canonical_parent.as_path() {
        return Err(invalid());
    }
    disjoint(&directory, parent)?;
    let parent_before = DirectorySnapshot::capture(parent, ctx)?;
    let checkpoint_before = DirectorySnapshot::capture(&directory, ctx)?;
    let manifest_path = directory.join("manifest.json");
    let manifest_snapshot = FileSnapshot::capture(&manifest_path, ctx)?;
    let manifest: Manifest =
        serde_json::from_slice(&read_state(&manifest_path, ctx)?).map_err(std::io::Error::other)?;
    manifest_snapshot.verify(ctx)?;
    if manifest.state != "prepared_not_executed" {
        return Err(invalid());
    }
    if manifest.entries.len() > ctx.options().limits.max_entries() {
        return Err(CompareError::LimitExceeded("Recovery entry limit exceeded"));
    }
    let entry = manifest.entries.get(index).ok_or_else(invalid)?;
    if entry.destination != destination
        || !matches!(entry.operation.as_str(), "copy_file" | "delete_file")
    {
        return Err(invalid());
    }
    if manifest
        .entries
        .iter()
        .filter(|e| e.destination == destination)
        .count()
        != 1
    {
        return Err(invalid());
    }
    let (retention, retention_id) = if let Some(approved) = approved_retention {
        let locations = manifest.checked_volumes(&directory, &checkpoint_before.identity, ctx)?;
        let selected = locations
            .get(entry.retention_volume.ok_or_else(invalid)?)
            .ok_or_else(invalid)?;
        let approved = canonical_directory(approved, ctx)?;
        if approved != selected.directory
            || DirectorySnapshot::capture(&approved, ctx)?.identity != selected.identity
        {
            return Err(CompareError::SnapshotChanged);
        }
        disjoint(&approved, parent)?;
        (approved, &selected.identity)
    } else {
        if manifest.schema != 1 || manifest.volumes.is_some() || entry.retention_volume.is_some() {
            return Err(invalid());
        }
        (directory.clone(), &checkpoint_before.identity)
    };
    let check_storage = |ctx: &CompareContext| -> CompareResult<()> {
        manifest_snapshot.verify(ctx)?;
        if DirectorySnapshot::capture(&directory, ctx)?.identity != checkpoint_before.identity
            || DirectorySnapshot::capture(&retention, ctx)?.identity != *retention_id
        {
            return Err(CompareError::SnapshotChanged);
        }
        Ok(())
    };
    let expected = entry.expected_destination.as_ref().ok_or_else(invalid)?;
    let expected_parent = entry.expected_parent.as_ref().ok_or_else(invalid)?;
    if &parent_before.identity != expected_parent {
        return Err(CompareError::SnapshotChanged);
    }
    let backup_name = format!("backup-{index:08}.bin");
    if entry.backup.as_deref() != Some(backup_name.as_str()) {
        return Err(invalid());
    }
    let retained = retention.join(format!("original-{index:08}.bin"));
    let journal_path = directory.join("execution.jsonl");
    let journal_snapshot = FileSnapshot::capture(&journal_path, ctx)?;
    let journal = read_state(&journal_path, ctx)?;
    if !journal.ends_with(b"\n") {
        return Err(invalid());
    }
    let strict = pass != Pass::Single || approved_retention.is_some();
    let mut progress = volume::Progress::default();
    let mut intent = false;
    let mut published = None;
    let mut last = String::new();
    for (n, line) in journal.split_inclusive(|b| *b == b'\n').enumerate() {
        ctx.check_cancelled()?;
        if n >= ctx.options().limits.max_entries() {
            return Err(CompareError::LimitExceeded(
                "Recovery journal limit exceeded",
            ));
        }
        let event: Event = serde_json::from_slice(line).map_err(std::io::Error::other)?;
        if (n == 0) != (event.event == "started") {
            return Err(invalid());
        }
        match event.event.as_str() {
            "started"
            | "intent"
            | "created"
            | "publish_intent"
            | "recovery_retain_output_intent"
            | "recovery_retain_replacement_intent"
            | "incomplete"
            | "completed"
            | "undo_intent"
            | "undone"
            | "rollback_completed"
            | "retain_original_intent"
            | "original_retained"
            | "restore_original_intent" => (),
            _ => return Err(invalid()),
        }
        if strict {
            progress.observe(&event, destination, &retained, published.as_ref())?;
        }
        if event.event == "retain_original_intent" && event.path.as_deref() == Some(destination) {
            if intent
                || event.retained.as_deref() != Some(retained.as_path())
                || event.expected.as_ref() != Some(expected)
            {
                return Err(invalid());
            }
            intent = true;
        }
        if event.event == "publish_intent" && event.path.as_deref() == Some(destination) {
            if !intent || published.is_some() {
                return Err(invalid());
            }
            let replacement = event.expected.ok_or_else(invalid)?;
            let source = entry.expected_source.as_ref().ok_or_else(invalid)?;
            if entry.operation != "copy_file"
                || event.expected_parent.as_ref() != Some(expected_parent)
                || replacement.identity == expected.identity
                || replacement.bytes != source.bytes
                || replacement.hash != source.hash
            {
                return Err(invalid());
            }
            published = Some(replacement);
        }
        last = event.event;
    }
    if !intent
        || matches!(last.as_str(), "completed" | "rollback_completed")
        || (strict && !progress.interrupted())
    {
        return Err(invalid());
    }
    // A matching original already at its destination is an idempotent no-op,
    // including a crash before the retain move or after recovery publication.
    let replacement = if missing(destination)? {
        // Also rejects portable case aliases, reparse points and unsupported names.
        let _ = missing_target(destination, ctx)?;
        None
    } else {
        let snapshot = FileSnapshot::capture(destination, ctx)?;
        let actual = snapshot.fingerprint(ctx)?;
        if missing(&retained)? && actual == *expected {
            return Ok(Some(OriginalRecoveryOutcome::OriginalAlreadyPresent));
        }
        if !preserve_replacement || published.as_ref() != Some(&actual) {
            return Err(CompareError::SnapshotChanged);
        }
        let path = retention.join(format!("recovery-replacement-{index:08}.bin"));
        if !missing(&path)? || !super::placement::same_volume(&actual.identity, retention_id) {
            return Err(CompareError::SnapshotChanged);
        }
        Some((snapshot, path))
    };
    if strict {
        progress.check_files(
            replacement.is_some(),
            &retained,
            index,
            published.as_ref(),
            ctx,
        )?;
    }
    let backup = FileSnapshot::capture(retention.join(backup_name), ctx)?.fingerprint(ctx)?;
    if backup.bytes != expected.bytes
        || backup.hash != expected.hash
        || !super::placement::same_volume(&backup.identity, retention_id)
        || backup.identity == expected.identity
    {
        return Err(CompareError::SnapshotChanged);
    }
    let retained_snapshot = FileSnapshot::capture(&retained, ctx)?;
    if !super::placement::same_volume(&expected.identity, retention_id)
        || !super::placement::same_volume(&expected.identity, &parent_before.identity)
        || retained_snapshot.fingerprint(ctx)? != *expected
    {
        return Err(CompareError::SnapshotChanged);
    }
    // Confirm the checkpoint journal has not changed since inspection.
    check_storage(ctx)?;
    let mut journal_file = open_journal(&journal_path, &journal_snapshot)?;
    if pass == Pass::Preflight {
        return Ok(None);
    }
    if let Some((snapshot, replacement_path)) = replacement {
        append(
            &mut journal_file,
            "recovery_retain_replacement_intent",
            destination,
        )?;
        ctx.check_cancelled()?;
        check_storage(ctx)?;
        if DirectorySnapshot::capture(parent, ctx)?.identity != parent_before.identity {
            return Err(CompareError::SnapshotChanged);
        }
        let expected_replacement = published.as_ref().ok_or_else(invalid)?;
        if snapshot.fingerprint(ctx)? != *expected_replacement {
            return Err(CompareError::SnapshotChanged);
        }
        retained_snapshot.verify(ctx)?;
        crate::core::moving::rename_no_replace(destination, &replacement_path)?;
        #[cfg(unix)]
        {
            File::open(parent)?.sync_all()?;
            File::open(&retention)?.sync_all()?;
        }
        if FileSnapshot::capture(&replacement_path, ctx)?.fingerprint(ctx)? != *expected_replacement
        {
            return Err(CompareError::SnapshotChanged);
        }
    }
    append(&mut journal_file, "restore_original_intent", destination)?;
    ctx.check_cancelled()?;
    check_storage(ctx)?;
    if missing_target(destination, ctx)?.identity != parent_before.identity {
        return Err(CompareError::SnapshotChanged);
    }
    retained_snapshot.verify(ctx)?;
    crate::core::moving::rename_no_replace(&retained, destination)?;
    #[cfg(unix)]
    {
        File::open(parent)?.sync_all()?;
        File::open(&retention)?.sync_all()?;
    }
    if FileSnapshot::capture(destination, ctx)?.fingerprint(ctx)? != *expected {
        return Err(CompareError::SnapshotChanged);
    }
    append(&mut journal_file, "undone", destination)?;
    Ok(Some(OriginalRecoveryOutcome::Restored))
}

fn open_journal(journal_path: &Path, journal_snapshot: &FileSnapshot) -> CompareResult<File> {
    let mut options = OpenOptions::new();
    options.read(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000);
    }
    let journal_file = options.open(journal_path)?;
    journal_snapshot.verify_handle(&journal_file, &journal_file.metadata()?)?;
    Ok(journal_file)
}
