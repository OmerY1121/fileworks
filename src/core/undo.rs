use super::hashing::{HashAlgorithm, hash_file};
use super::journal::{Journal, OperationKind, OperationOutcome};
use super::moving::{MoveDecision, MovePlan, MoveResult, execute_move, plan_move};
use super::operations::ConflictPolicy;
use super::tracked::TrackedOperation;
use std::io;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoCopyPlan {
    original_id: String,
    move_plan: MovePlan,
    expected_hash: String,
}

impl UndoCopyPlan {
    pub fn original_id(&self) -> &str {
        &self.original_id
    }

    pub fn source(&self) -> &Path {
        self.move_plan.source()
    }

    pub fn recovery_destination(&self) -> &Path {
        self.move_plan.destination()
    }

    pub fn bytes(&self) -> u64 {
        self.move_plan.bytes()
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn verify_hash(path: &Path, expected: &str) -> io::Result<()> {
    let current = hash_file(path, HashAlgorithm::Blake3)?;

    if current != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "File content has changed since the original operation",
        ));
    }

    Ok(())
}

pub fn plan_undo_copy(
    journal: &Journal,
    id: &str,
    recovery_destination: impl AsRef<Path>,
) -> io::Result<UndoCopyPlan> {
    let entry = journal.get(id)?;

    if entry.start.kind != OperationKind::Copy {
        return Err(invalid("Undo currently supports copy operations only"));
    }

    let finish = entry
        .finish
        .ok_or_else(|| invalid("Operation has not been finalized"))?;

    if finish.outcome != OperationOutcome::Completed {
        return Err(invalid("Operation was not completed successfully"));
    }

    let expected_hash = finish
        .hash
        .ok_or_else(|| invalid("Missing original verification hash"))?;

    let expected_fingerprint = finish
        .result_fingerprint
        .ok_or_else(|| invalid("Missing copied file identity"))?;

    if expected_fingerprint.hash != expected_hash {
        return Err(invalid("Copy fingerprint mismatch"));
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

    let copied_path = entry
        .start
        .destination
        .ok_or_else(|| invalid("Missing copied file path"))?;

    if entry.start.source == copied_path {
        return Err(invalid("Original and copied paths must be different"));
    }

    verify_hash(&entry.start.source, &expected_hash)?;

    verify_hash(&copied_path, &expected_hash)?;

    if super::identity::fingerprint_file(&copied_path)? != expected_fingerprint {
        return Err(invalid("Copied file identity changed"));
    }

    let decision = plan_move(&copied_path, recovery_destination, ConflictPolicy::Reject)?;

    let MoveDecision::Planned(move_plan) = decision else {
        return Err(invalid("Could not create undo plan"));
    };

    if move_plan.bytes() != entry.start.bytes
        || move_plan.identity() != &expected_fingerprint.identity
    {
        return Err(invalid("Copied file size has changed"));
    }

    Ok(UndoCopyPlan {
        original_id: id.to_owned(),
        move_plan,
        expected_hash,
    })
}

pub fn execute_undo_copy(
    journal: &Journal,
    plan: &UndoCopyPlan,
) -> io::Result<TrackedOperation<MoveResult>> {
    let id = journal.begin(
        OperationKind::Undo,
        plan.source(),
        Some(plan.recovery_destination()),
        plan.bytes(),
    )?;

    let result = (|| {
        let current = plan_undo_copy(journal, plan.original_id(), plan.recovery_destination())?;

        if &current != plan {
            return Err(invalid("Undo plan changed before execution"));
        }

        // No cross-volume fallback and no replacement.
        execute_move(&current.move_plan)
    })();

    let (outcome, hash, message) = match &result {
        Ok(_) => (
            OperationOutcome::Completed,
            Some(plan.expected_hash.clone()),
            Some(format!("Undo of operation {}", plan.original_id())),
        ),

        Err(error) => (
            OperationOutcome::Failed,
            None,
            Some(format!(
                "Undo of operation {} failed: {error}",
                plan.original_id()
            )),
        ),
    };

    let journal_error = journal.finish(&id, outcome, hash, message).err();

    Ok(TrackedOperation {
        operation_id: id,
        result,
        journal_error,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoMovePlan {
    original_id: String,
    move_plan: MovePlan,
    fingerprint: super::identity::FileFingerprint,
}

impl UndoMovePlan {
    pub fn original_id(&self) -> &str {
        &self.original_id
    }

    pub fn source(&self) -> &Path {
        self.move_plan.source()
    }

    pub fn destination(&self) -> &Path {
        self.move_plan.destination()
    }
}

pub fn plan_undo_move(journal: &Journal, id: &str) -> io::Result<UndoMovePlan> {
    plan_undo_move_internal(journal, id, false)
}

pub(crate) fn plan_undo_move_internal(
    journal: &Journal,
    id: &str,
    cleanup: bool,
) -> io::Result<UndoMovePlan> {
    let entry = journal.get(id)?;

    if entry.start.kind != OperationKind::Move {
        return Err(invalid("Expected a move operation"));
    }

    let finish = entry
        .finish
        .ok_or_else(|| invalid("Operation has not been finalized"))?;

    if finish.outcome != OperationOutcome::Completed {
        return Err(invalid("Move was not completed successfully"));
    }

    if (finish.message.as_deref() == Some(super::storage::CLEANUP_MESSAGE)) != cleanup {
        return Err(invalid(
            "Cleanup moves require the dedicated recovery operation",
        ));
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

    let fingerprint = entry
        .start
        .fingerprint
        .ok_or_else(|| invalid("Missing original file fingerprint"))?;

    if finish.hash.as_deref() != Some(fingerprint.hash.as_str()) {
        return Err(invalid("Journal fingerprint does not match"));
    }

    let moved_path = entry
        .start
        .destination
        .ok_or_else(|| invalid("Missing moved file path"))?;

    let current = super::identity::fingerprint_file(&moved_path)?;

    if current != fingerprint {
        return Err(invalid("Moved file identity or content changed"));
    }

    let decision = plan_move(&moved_path, &entry.start.source, ConflictPolicy::Reject)?;

    let MoveDecision::Planned(move_plan) = decision else {
        return Err(invalid("Could not create reverse move plan"));
    };

    if move_plan.identity() != &fingerprint.identity || move_plan.bytes() != fingerprint.bytes {
        return Err(invalid("Moved file changed during planning"));
    }

    Ok(UndoMovePlan {
        original_id: id.to_owned(),
        move_plan,
        fingerprint,
    })
}

pub fn execute_undo_move(
    journal: &Journal,
    plan: &UndoMovePlan,
) -> io::Result<TrackedOperation<MoveResult>> {
    execute_undo_move_internal(journal, plan, false)
}

pub(crate) fn execute_undo_move_internal(
    journal: &Journal,
    plan: &UndoMovePlan,
    cleanup: bool,
) -> io::Result<TrackedOperation<MoveResult>> {
    // Reject mismatched recovery routes before creating an undo journal entry.
    let entry = journal.get(plan.original_id())?;
    let marked = entry
        .finish
        .as_ref()
        .is_some_and(|finish| finish.message.as_deref() == Some(super::storage::CLEANUP_MESSAGE));
    if marked != cleanup {
        return Err(invalid(
            "Cleanup moves require the dedicated recovery operation",
        ));
    }
    let id = journal.begin(
        OperationKind::Undo,
        plan.source(),
        Some(plan.destination()),
        plan.fingerprint.bytes,
    )?;

    let result = (|| {
        let current = plan_undo_move_internal(journal, plan.original_id(), cleanup)?;

        if &current != plan {
            return Err(invalid("Undo plan changed before execution"));
        }

        execute_move(&current.move_plan)
    })();

    let (outcome, hash, message) = match &result {
        Ok(_) => (
            OperationOutcome::Completed,
            Some(plan.fingerprint.hash.clone()),
            Some(format!("Undo of operation {}", plan.original_id())),
        ),

        Err(error) => (
            OperationOutcome::Failed,
            None,
            Some(format!(
                "Undo of operation {} failed: {error}",
                plan.original_id()
            )),
        ),
    };

    let journal_error = journal.finish(&id, outcome, hash, message).err();

    Ok(TrackedOperation {
        operation_id: id,
        result,
        journal_error,
    })
}
