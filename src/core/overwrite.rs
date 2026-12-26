use super::identity::{FileFingerprint, fingerprint_file};
use super::journal::{Journal, OperationOutcome};
use super::moving::{MoveDecision, MovePlan, execute_move, plan_move};
use super::operations::{ConflictPolicy, CopyResult, execute_copy, plan_copy};
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverwritePlan {
    source: PathBuf,
    destination: PathBuf,
    backup: PathBuf,
    source_fingerprint: FileFingerprint,
    destination_fingerprint: FileFingerprint,
    backup_move: MovePlan,
}

impl OverwritePlan {
    pub fn source(&self) -> &Path {
        &self.source
    }

    pub fn destination(&self) -> &Path {
        &self.destination
    }

    pub fn backup(&self) -> &Path {
        &self.backup
    }

    pub fn original(&self) -> &FileFingerprint {
        &self.destination_fingerprint
    }

    pub fn bytes(&self) -> u64 {
        self.source_fingerprint.bytes
    }
}

#[derive(Debug)]
pub enum OverwriteOutcome {
    Replaced(CopyResult),
    OriginalNotMoved(io::Error),
    BackupRetained(io::Error),
}

#[derive(Debug)]
pub struct OverwriteReport {
    pub operation_id: String,
    pub outcome: OverwriteOutcome,
    pub journal_error: Option<io::Error>,
}

impl OverwriteReport {
    pub fn succeeded(&self) -> bool {
        matches!(self.outcome, OverwriteOutcome::Replaced(_))
    }

    pub fn recorded(&self) -> bool {
        self.journal_error.is_none()
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn required_move(source: &Path, destination: &Path) -> io::Result<MovePlan> {
    match plan_move(source, destination, ConflictPolicy::Reject)? {
        MoveDecision::Planned(plan) => Ok(plan),
        MoveDecision::Skipped { .. } => Err(invalid("Unexpected skipped move")),
    }
}

pub fn plan_overwrite(
    source: impl AsRef<Path>,
    destination: impl AsRef<Path>,
    backup: impl AsRef<Path>,
) -> io::Result<OverwritePlan> {
    let source = std::path::absolute(source)?;
    let destination = std::path::absolute(destination)?;
    let backup = std::path::absolute(backup)?;

    if destination.parent() != backup.parent() {
        return Err(invalid("Backup must be in the destination directory"));
    }

    // Validate both paths before hashing or starting a journal operation.
    let source_plan = plan_copy(&source, &backup)?;
    let backup_move = required_move(&destination, &backup)?;
    let source_fingerprint = fingerprint_file(&source)?;
    if source_plan.source_identity != source_fingerprint.identity
        || source_plan.bytes != source_fingerprint.bytes
    {
        return Err(invalid("Overwrite source changed during planning"));
    }

    let destination_fingerprint = fingerprint_file(&destination)?;

    if source_fingerprint.identity == destination_fingerprint.identity {
        return Err(invalid("Source and destination refer to the same file"));
    }

    if backup_move.identity() != &destination_fingerprint.identity {
        return Err(invalid("Destination identity changed during planning"));
    }

    Ok(OverwritePlan {
        source,
        destination,
        backup,
        source_fingerprint,
        destination_fingerprint,
        backup_move,
    })
}

pub fn execute_overwrite(journal: &Journal, plan: &OverwritePlan) -> io::Result<OverwriteReport> {
    execute_prepared(journal, plan, None, || Ok(()))
}

/// Consume a verified sibling stage. A pause after backup restores the original without replacing any new destination.
pub fn publish_overwrite(
    journal: &Journal,
    plan: &OverwritePlan,
    stage: &Path,
    identity: &super::identity::FileIdentity,
    before_commit: impl Fn() -> io::Result<()>,
) -> io::Result<OverwriteReport> {
    if stage.parent() != plan.destination().parent()
        || !stage
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with(".fileworks-resume-"))
        || identity == &plan.source_fingerprint.identity
        || identity == &plan.destination_fingerprint.identity
    {
        return Err(invalid("Invalid replacement stage"));
    }
    execute_prepared(journal, plan, Some((stage, identity)), before_commit)
}
fn execute_prepared(
    journal: &Journal,
    plan: &OverwritePlan,
    prepared: Option<(&Path, &super::identity::FileIdentity)>,
    before_commit: impl Fn() -> io::Result<()>,
) -> io::Result<OverwriteReport> {
    let id = journal.begin_overwrite(
        plan.source(),
        plan.destination(),
        plan.backup(),
        plan.bytes(),
        plan.destination_fingerprint.clone(),
    )?;

    let mut backed_up = false;
    let mut published_fingerprint = None;

    let result = (|| -> io::Result<CopyResult> {
        let current = plan_overwrite(plan.source(), plan.destination(), plan.backup())?;

        if &current != plan {
            return Err(invalid("Overwrite plan changed before execution"));
        }

        let parent = plan
            .destination
            .parent()
            .ok_or_else(|| invalid("Missing destination parent"))?;

        let staging;
        let staged_path = if let Some((path, _)) = prepared {
            path.to_owned()
        } else {
            staging = tempfile::Builder::new()
                .prefix(".fileworks-overwrite-")
                .tempdir_in(parent)?;
            let path = staging.path().join("replacement");
            execute_copy(&plan_copy(plan.source(), &path)?)?;
            path
        };

        let staged_fingerprint = fingerprint_file(&staged_path)?;

        if prepared.is_some_and(|(_, id)| id != &staged_fingerprint.identity)
            || staged_fingerprint.hash != plan.source_fingerprint.hash
            || staged_fingerprint.bytes != plan.bytes()
        {
            return Err(invalid("Staged copy verification failed"));
        }

        if fingerprint_file(plan.source())? != plan.source_fingerprint {
            return Err(invalid("Source changed before replacement"));
        }

        if fingerprint_file(plan.destination())? != plan.destination_fingerprint {
            return Err(invalid("Destination changed before replacement"));
        }

        before_commit()?;
        execute_move(&plan.backup_move)?;
        backed_up = true;

        if fingerprint_file(plan.backup())? != plan.destination_fingerprint {
            return Err(invalid("Backup verification failed"));
        }

        let publish = required_move(&staged_path, plan.destination())?;

        if publish.identity() != &staged_fingerprint.identity {
            return Err(invalid("Staged file identity changed"));
        }

        // Pause at the last safe boundary. A competing writer always wins:
        // retain the verified backup if the original name has been reclaimed.
        if let Err(pause) = before_commit() {
            let restore = required_move(plan.backup(), plan.destination())?;
            if restore.identity() != &plan.destination_fingerprint.identity
                || fingerprint_file(plan.backup())? != plan.destination_fingerprint
            {
                return Err(invalid("Backup changed before pause"));
            }
            execute_move(&restore)?;
            backed_up = false;
            return Err(pause);
        }
        execute_move(&publish)?;
        published_fingerprint = Some(staged_fingerprint);

        Ok(CopyResult {
            source: plan.source.clone(),
            destination: plan.destination.clone(),
            bytes_copied: plan.bytes(),
            hash: plan.source_fingerprint.hash.clone(),
        })
    })();

    let (outcome, status, hash, message) = match result {
        Ok(copy) => {
            let hash = copy.hash.clone();

            (
                OverwriteOutcome::Replaced(copy),
                OperationOutcome::Completed,
                Some(hash),
                None,
            )
        }

        Err(error) if backed_up => {
            let message = format!("Replacement interrupted; inspect backup: {error}");

            (
                OverwriteOutcome::BackupRetained(error),
                OperationOutcome::Partial,
                None,
                Some(message),
            )
        }

        Err(error) => {
            let message = error.to_string();

            (
                OverwriteOutcome::OriginalNotMoved(error),
                OperationOutcome::Failed,
                None,
                Some(message),
            )
        }
    };

    let journal_error = journal
        .finish_with_fingerprint(&id, status, hash, message, published_fingerprint)
        .err();

    Ok(OverwriteReport {
        operation_id: id,
        outcome,
        journal_error,
    })
}
