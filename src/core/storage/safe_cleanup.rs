use super::passport::observe;
use super::{
    AdvancedDuplicateReport, CleanupPreview, ScanCancellation, simulate_duplicate_cleanup,
};
use crate::core::identity::FileFingerprint;
use crate::core::journal::{Journal, OperationKind, OperationOutcome};
use crate::core::moving::{MoveDecision, MoveResult, execute_move, plan_move};
use crate::core::operations::{ConflictPolicy, validate_parent};
use crate::core::tracked::TrackedOperation;
use crate::core::undo::{execute_undo_move_internal, plan_undo_move_internal};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

pub const CLEANUP_MESSAGE: &str = "FileWorks cleanup quarantine";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanupExecutionStatus {
    Completed,
    Cancelled,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanupExecutionItem {
    pub source: PathBuf,
    pub destination: PathBuf,
    pub operation_id: Option<String>,
    pub completed: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanupExecutionReport {
    pub status: CleanupExecutionStatus,
    pub recovery_directory: PathBuf,
    pub planned_paths: usize,
    pub completed_paths: usize,
    pub items: Vec<CleanupExecutionItem>,
}

impl CleanupExecutionReport {
    pub fn remaining_paths(&self) -> usize {
        self.planned_paths.saturating_sub(self.completed_paths)
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn check_cancel(cancellation: &ScanCancellation) -> io::Result<()> {
    if cancellation.is_cancelled() {
        return Err(io::Error::other("Cleanup execution cancelled"));
    }

    Ok(())
}

fn validate_directory_chain(path: &Path) -> io::Result<()> {
    if !path.is_absolute() {
        return Err(invalid("Absolute directory path required"));
    }

    for ancestor in path.ancestors() {
        if ancestor.has_root() {
            validate_parent(ancestor)?;
        }
    }

    Ok(())
}

fn checked_directory(path: &Path) -> io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;

    validate_directory_chain(&absolute)?;

    let canonical = fs::canonicalize(absolute)?;

    validate_directory_chain(&canonical)?;

    Ok(canonical)
}

fn acquire_lock(journal: &Journal) -> io::Result<File> {
    journal.verify_root()?;
    validate_directory_chain(journal.root())?;

    let path = journal.root().join("operation.lock");

    match fs::symlink_metadata(&path) {
        Ok(metadata) => {
            if !metadata.is_file() || metadata.file_type().is_symlink() {
                return Err(invalid("Unsafe operation lock file"));
            }

            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;

                if super::windows_attributes_require_skip(metadata.file_attributes()) {
                    return Err(invalid("Unsafe operation lock attributes"));
                }
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }

    let mut options = OpenOptions::new();

    options.read(true).write(true).create(true).truncate(false);

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;

        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;

        options.custom_flags(0x0020_0000);
        options.share_mode(0x00000003);
    }

    let file = options.open(&path)?;

    if !file.metadata()?.is_file() {
        return Err(invalid("Operation lock is not a regular file"));
    }

    fs2::FileExt::try_lock_exclusive(&file)?;
    journal.verify_root()?;
    if crate::core::identity::identity_from_handle(&file)?
        != crate::core::identity::file_identity(&path)?
    {
        return Err(invalid("Cleanup lock changed during acquisition"));
    }

    Ok(file)
}

fn checked_source(path: &Path, vault: &Path, journal_root: &Path) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| invalid("Missing source parent"))?;

    validate_directory_chain(parent)?;

    let canonical = fs::canonicalize(path)?;

    if canonical.starts_with(vault) || canonical.starts_with(journal_root) {
        return Err(invalid("Cleanup cannot select internal recovery files"));
    }

    Ok(())
}

fn verify_expected(
    path: &Path,
    expected: &FileFingerprint,
    cancellation: &ScanCancellation,
) -> io::Result<()> {
    check_cancel(cancellation)?;

    let current = observe(path, cancellation).map_err(io::Error::other)?;

    if current.metadata.identity != expected.identity
        || current.metadata.logical_bytes != expected.bytes
        || current.blake3 != expected.hash
    {
        return Err(invalid("File identity or content changed"));
    }

    Ok(())
}

fn verify_retained(
    group: &super::ExactDuplicateGroup,
    selected: &[usize],
    vault: &Path,
    journal_root: &Path,
    cancellation: &ScanCancellation,
) -> io::Result<()> {
    for (index, copy) in group.copies.iter().enumerate() {
        if selected.contains(&index) {
            continue;
        }

        let expected = FileFingerprint {
            identity: copy.identity.clone(),
            bytes: group.size,
            hash: group.hash.clone(),
        };

        for path in &copy.paths {
            check_cancel(cancellation)?;

            if checked_source(path, vault, journal_root).is_ok()
                && verify_expected(path, &expected, cancellation).is_ok()
            {
                return Ok(());
            }

            check_cancel(cancellation)?;
        }
    }

    Err(invalid("No independent retained copy could be verified"))
}

fn move_to_recovery(
    journal: &Journal,
    item: &mut CleanupExecutionItem,
    recovery_id: &crate::core::identity::FileIdentity,
    expected: &FileFingerprint,
    cancellation: &ScanCancellation,
) -> io::Result<()> {
    check_cancel(cancellation)?;

    let decision = plan_move(&item.source, &item.destination, ConflictPolicy::Reject)?;

    let MoveDecision::Planned(plan) = decision else {
        return Err(invalid("Unable to plan recovery move"));
    };

    if plan.identity() != &expected.identity || plan.bytes() != expected.bytes {
        return Err(invalid("File changed during move planning"));
    }

    verify_expected(&item.source, expected, cancellation)?;

    let id = journal.begin_with_fingerprint(
        OperationKind::Move,
        &item.source,
        Some(&item.destination),
        expected.bytes,
        Some(expected.clone()),
    )?;

    item.operation_id = Some(id.clone());

    check_cancel(cancellation)?;

    journal.verify_root()?;
    let batch = item
        .destination
        .parent()
        .ok_or_else(|| invalid("Missing recovery directory"))?;
    validate_directory_chain(batch)?;
    if &crate::core::directory_move::directory_identity(batch)? != recovery_id {
        return Err(invalid("Recovery batch directory changed"));
    }
    // Same-volume rename only.
    // No replacement and no copy-and-delete fallback.
    execute_move(&plan)?;

    // Once the move has happened, finish verification
    // even if cancellation was requested.
    let final_verification = ScanCancellation::new();

    verify_expected(&item.destination, expected, &final_verification)?;

    journal.finish_with_fingerprint(
        &id,
        OperationOutcome::Completed,
        Some(expected.hash.clone()),
        Some(CLEANUP_MESSAGE.to_owned()),
        Some(expected.clone()),
    )?;

    item.completed = true;

    Ok(())
}

/// Execute a reviewed exact-duplicate cleanup plan.
///
/// All selected files are moved to a recovery directory.
/// Permanent deletion and cross-volume fallback are disabled.
///
/// If an operation stops after a journal start record,
/// the unresolved record is intentionally preserved.
pub fn execute_duplicate_cleanup(
    journal: &Journal,
    report: &AdvancedDuplicateReport,
    approved: &CleanupPreview,
    recovery_root: impl AsRef<Path>,
    confirmed: bool,
    cancellation: &ScanCancellation,
) -> io::Result<CleanupExecutionReport> {
    if !confirmed || !approved.ready_for_review() {
        return Err(invalid("Explicitly approved cleanup plan required"));
    }

    check_cancel(cancellation)?;

    let _lock = acquire_lock(journal)?;

    let vault = checked_directory(recovery_root.as_ref())?;

    let journal_root = journal.root();

    if vault.starts_with(journal_root) || journal_root.starts_with(&vault) {
        return Err(invalid("Recovery and journal directories must be separate"));
    }

    let selections: Vec<_> = approved
        .groups
        .iter()
        .flat_map(|group| {
            group
                .selected_copy_indices
                .iter()
                .map(move |&copy| (group.group_index, copy))
        })
        .collect();

    let fresh = simulate_duplicate_cleanup(report, &selections, cancellation)?;

    if !fresh.ready_for_review() || &fresh != approved {
        return Err(invalid("Cleanup plan changed; review again"));
    }

    // Reject any group whose only verified retained paths are internal files.
    // The fresh simulation has already verified content; each move still
    // repeats the retained-copy and selected-file checks immediately before use.
    for group in &fresh.groups {
        check_cancel(cancellation)?;
        for path in &group.selected_paths {
            checked_source(path, &vault, journal_root)?;
        }
        if !group.guardian.findings.iter().any(|finding| {
            finding.state == super::GuardianFileState::VerifiedRetained
                && checked_source(&finding.path, &vault, journal_root).is_ok()
        }) {
            return Err(invalid("No verified retained copy outside internal data"));
        }
    }

    check_cancel(cancellation)?;

    // Keep the directory permanently until the user
    // explicitly manages its recovery contents.
    let recovery_directory = tempfile::Builder::new()
        .prefix("cleanup-")
        .tempdir_in(&vault)?
        .keep();
    let recovery_id = crate::core::directory_move::directory_identity(&recovery_directory)?;

    let mut result = CleanupExecutionReport {
        status: CleanupExecutionStatus::Completed,
        recovery_directory,
        planned_paths: fresh.selected_paths,
        completed_paths: 0,
        items: Vec::new(),
    };

    for preview in &fresh.groups {
        let group = &report.groups[preview.group_index];

        for &copy_index in &preview.selected_copy_indices {
            let copy = &group.copies[copy_index];

            let expected = FileFingerprint {
                identity: copy.identity.clone(),
                bytes: group.size,
                hash: group.hash.clone(),
            };

            for source in &copy.paths {
                if cancellation.is_cancelled() {
                    result.status = CleanupExecutionStatus::Cancelled;

                    return Ok(result);
                }

                let destination = result
                    .recovery_directory
                    .join(format!("{:06}", result.items.len(),));

                let mut item = CleanupExecutionItem {
                    source: source.clone(),
                    destination,
                    operation_id: None,
                    completed: false,
                    error: None,
                };

                let operation = (|| {
                    checked_source(source, &vault, journal_root)?;

                    validate_directory_chain(&result.recovery_directory)?;

                    verify_retained(
                        group,
                        &preview.selected_copy_indices,
                        &vault,
                        journal_root,
                        cancellation,
                    )?;

                    move_to_recovery(journal, &mut item, &recovery_id, &expected, cancellation)
                })();

                if let Err(error) = operation {
                    item.error = Some(error.to_string());
                    result.items.push(item);

                    result.status = if cancellation.is_cancelled() {
                        CleanupExecutionStatus::Cancelled
                    } else {
                        CleanupExecutionStatus::Stopped
                    };

                    return Ok(result);
                }

                result.completed_paths += 1;
                result.items.push(item);
            }
        }
    }

    Ok(result)
}

/// Restore a completed cleanup move without overwriting
/// a file at its original location.
pub fn restore_cleanup_move(
    journal: &Journal,
    operation_id: &str,
    recovery_root: impl AsRef<Path>,
) -> io::Result<TrackedOperation<MoveResult>> {
    let _lock = acquire_lock(journal)?;

    let vault = checked_directory(recovery_root.as_ref())?;

    let entry = journal.get(operation_id)?;

    let finish = entry
        .finish
        .as_ref()
        .ok_or_else(|| invalid("Cleanup operation is unresolved"))?;

    if entry.start.kind != OperationKind::Move
        || finish.outcome != OperationOutcome::Completed
        || finish.message.as_deref() != Some(CLEANUP_MESSAGE)
    {
        return Err(invalid("Expected a completed cleanup move"));
    }

    let destination = entry
        .start
        .destination
        .as_ref()
        .ok_or_else(|| invalid("Missing recovery destination"))?;

    let batch = destination
        .parent()
        .ok_or_else(|| invalid("Missing recovery batch directory"))?;

    validate_directory_chain(batch)?;

    if batch.parent() != Some(vault.as_path())
        || !batch
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("cleanup-"))
    {
        return Err(invalid("Recovery destination is outside the vault"));
    }

    let original_parent = entry
        .start
        .source
        .parent()
        .ok_or_else(|| invalid("Missing original parent"))?;

    let original_parent = checked_directory(original_parent)?;

    if original_parent.starts_with(&vault) || original_parent.starts_with(journal.root()) {
        return Err(invalid(
            "Cannot restore into internal recovery or journal data",
        ));
    }

    let plan = plan_undo_move_internal(journal, operation_id, true)?;

    execute_undo_move_internal(journal, &plan, true)
}
