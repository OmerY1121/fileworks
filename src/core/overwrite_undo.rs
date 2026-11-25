use super::identity::{FileFingerprint, fingerprint_file};
use super::journal::{Journal, OperationKind, OperationOutcome};
use super::moving::{MoveDecision, MovePlan, MoveResult, execute_move, plan_move};
use super::operations::ConflictPolicy;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct OverwriteInspection {
    pub destination: Option<FileFingerprint>,
    pub backup: Option<FileFingerprint>,
    pub original_at_destination: bool,
    pub original_at_backup: bool,
    pub replacement_verified: bool,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn inspect_file(path: &Path) -> io::Result<Option<FileFingerprint>> {
    match fs::symlink_metadata(path) {
        Ok(_) => fingerprint_file(path).map(Some),

        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),

        Err(error) => Err(error),
    }
}

pub fn inspect_overwrite(journal: &Journal, id: &str) -> io::Result<OverwriteInspection> {
    let entry = journal.get(id)?;

    if entry.start.kind != OperationKind::Overwrite {
        return Err(invalid("Expected overwrite operation"));
    }

    let destination_path = entry
        .start
        .destination
        .as_deref()
        .ok_or_else(|| invalid("Missing destination path"))?;

    let backup_path = entry
        .start
        .backup
        .as_deref()
        .ok_or_else(|| invalid("Missing backup path"))?;

    let original = entry
        .start
        .fingerprint
        .as_ref()
        .ok_or_else(|| invalid("Missing original fingerprint"))?;

    let destination = inspect_file(destination_path)?;
    let backup = inspect_file(backup_path)?;

    let replacement = entry
        .finish
        .as_ref()
        .and_then(|finish| finish.result_fingerprint.as_ref());

    Ok(OverwriteInspection {
        original_at_destination: destination.as_ref() == Some(original),

        original_at_backup: backup.as_ref() == Some(original),

        replacement_verified: replacement.is_some() && destination.as_ref() == replacement,

        destination,
        backup,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverwriteUndoPlan {
    original_id: String,
    destination: PathBuf,
    backup: PathBuf,
    retained: PathBuf,
    original: FileFingerprint,
    replacement: FileFingerprint,
    retain_move: MovePlan,
}

#[derive(Debug)]
pub struct OverwriteUndoReport {
    pub operation_id: String,
    pub result: io::Result<MoveResult>,
    pub replacement_retained: bool,
    pub journal_error: Option<io::Error>,
}

impl OverwriteUndoReport {
    pub fn succeeded(&self) -> bool {
        self.result.is_ok()
    }

    pub fn recorded(&self) -> bool {
        self.journal_error.is_none()
    }
}

fn required_move(source: &Path, destination: &Path) -> io::Result<MovePlan> {
    match plan_move(source, destination, ConflictPolicy::Reject)? {
        MoveDecision::Planned(plan) => Ok(plan),
        MoveDecision::Skipped { .. } => Err(invalid("Unexpected skipped move")),
    }
}

pub fn plan_undo_overwrite(
    journal: &Journal,
    id: &str,
    retained: impl AsRef<Path>,
) -> io::Result<OverwriteUndoPlan> {
    let entry = journal.get(id)?;

    if entry.start.kind != OperationKind::Overwrite {
        return Err(invalid("Expected overwrite operation"));
    }

    let finish = entry
        .finish
        .ok_or_else(|| invalid("Operation is unresolved"))?;

    if finish.outcome != OperationOutcome::Completed {
        return Err(invalid("Overwrite was not completed successfully"));
    }

    let undo_message = format!("Undo of operation {id}");

    for previous in journal.entries()? {
        if previous.start.kind == OperationKind::Undo
            && previous.finish.as_ref().is_some_and(|record| {
                record.outcome == OperationOutcome::Completed
                    && record.message.as_deref() == Some(undo_message.as_str())
            })
        {
            return Err(invalid("Operation has already been undone"));
        }
    }

    let destination = entry
        .start
        .destination
        .ok_or_else(|| invalid("Missing destination"))?;

    let backup = entry
        .start
        .backup
        .ok_or_else(|| invalid("Missing backup"))?;

    let original = entry
        .start
        .fingerprint
        .ok_or_else(|| invalid("Missing original fingerprint"))?;

    let replacement = finish
        .result_fingerprint
        .ok_or_else(|| invalid("Missing replacement fingerprint"))?;

    if finish.hash.as_deref() != Some(replacement.hash.as_str()) {
        return Err(invalid("Replacement fingerprint mismatch"));
    }

    let retained = std::path::absolute(retained)?;

    if destination.parent() != retained.parent() || destination.parent() != backup.parent() {
        return Err(invalid(
            "Recovery files must share the destination directory",
        ));
    }

    if fingerprint_file(&backup)? != original {
        return Err(invalid("Original backup has changed"));
    }

    if fingerprint_file(&destination)? != replacement {
        return Err(invalid("Replacement file has changed"));
    }

    let retain_move = required_move(&destination, &retained)?;

    if retain_move.identity() != &replacement.identity {
        return Err(invalid("Replacement identity changed"));
    }

    Ok(OverwriteUndoPlan {
        original_id: id.to_owned(),
        destination,
        backup,
        retained,
        original,
        replacement,
        retain_move,
    })
}

pub fn execute_undo_overwrite(
    journal: &Journal,
    plan: &OverwriteUndoPlan,
) -> io::Result<OverwriteUndoReport> {
    let id = journal.begin_overwrite_undo(
        &plan.destination,
        &plan.retained,
        &plan.backup,
        plan.replacement.clone(),
    )?;

    let mut replacement_retained = false;

    let result = (|| {
        let current = plan_undo_overwrite(journal, &plan.original_id, &plan.retained)?;

        if &current != plan {
            return Err(invalid("Undo plan changed"));
        }

        execute_move(&current.retain_move)?;
        replacement_retained = true;

        if fingerprint_file(&plan.retained)? != plan.replacement {
            return Err(invalid("Retained replacement verification failed"));
        }

        if fingerprint_file(&plan.backup)? != plan.original {
            return Err(invalid("Original backup changed"));
        }

        let restore = required_move(&plan.backup, &plan.destination)?;

        if restore.identity() != &plan.original.identity {
            return Err(invalid("Backup identity changed"));
        }

        execute_move(&restore)
    })();

    let (outcome, hash, message) = match &result {
        Ok(_) => (
            OperationOutcome::Completed,
            Some(plan.original.hash.clone()),
            Some(format!("Undo of operation {}", plan.original_id)),
        ),

        Err(error) => (
            if replacement_retained {
                OperationOutcome::Partial
            } else {
                OperationOutcome::Failed
            },
            None,
            Some(format!(
                "Undo of operation {} failed: {error}",
                plan.original_id
            )),
        ),
    };

    let journal_error = journal.finish(&id, outcome, hash, message).err();

    Ok(OverwriteUndoReport {
        operation_id: id,
        result,
        replacement_retained,
        journal_error,
    })
}
