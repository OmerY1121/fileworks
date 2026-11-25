use super::identity::{FileFingerprint, fingerprint_file};
use super::journal::{Journal, OperationKind, OperationOutcome};
use super::moving::{MoveDecision, MovePlan, MoveResult, execute_move, plan_move};
use super::operations::ConflictPolicy;
use super::tracked::TrackedOperation;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveFinalizationPlan {
    original_id: String,
    source: PathBuf,
    destination: PathBuf,
    recovery: PathBuf,
    source_fingerprint: FileFingerprint,
    destination_fingerprint: FileFingerprint,
    recovery_move: MovePlan,
}

impl MoveFinalizationPlan {
    pub fn original_id(&self) -> &str {
        &self.original_id
    }

    pub fn source(&self) -> &Path {
        &self.source
    }

    pub fn destination(&self) -> &Path {
        &self.destination
    }

    pub fn recovery(&self) -> &Path {
        &self.recovery
    }

    pub fn bytes(&self) -> u64 {
        self.source_fingerprint.bytes
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn verify_files(plan: &MoveFinalizationPlan) -> io::Result<()> {
    if fingerprint_file(plan.source())? != plan.source_fingerprint {
        return Err(invalid("Original source has changed"));
    }

    if fingerprint_file(plan.destination())? != plan.destination_fingerprint {
        return Err(invalid("Destination copy has changed"));
    }

    Ok(())
}

pub fn plan_move_finalization(
    journal: &Journal,
    id: &str,
    recovery: impl AsRef<Path>,
) -> io::Result<MoveFinalizationPlan> {
    let entry = journal.get(id)?;

    if entry.start.kind != OperationKind::Move {
        return Err(invalid("Expected a move operation"));
    }

    let finish = entry.finish.ok_or_else(|| invalid("Move is unresolved"))?;

    if finish.outcome != OperationOutcome::SourceRetained {
        return Err(invalid("Move does not require finalization"));
    }

    let source = entry.start.source;

    let destination = entry
        .start
        .destination
        .ok_or_else(|| invalid("Missing destination"))?;

    let source_fingerprint = entry
        .start
        .fingerprint
        .ok_or_else(|| invalid("Missing source fingerprint"))?;

    let destination_fingerprint = finish
        .result_fingerprint
        .ok_or_else(|| invalid("Missing destination fingerprint"))?;

    if source_fingerprint.bytes != entry.start.bytes
        || source_fingerprint.bytes != destination_fingerprint.bytes
        || source_fingerprint.hash != destination_fingerprint.hash
        || finish.hash.as_deref() != Some(source_fingerprint.hash.as_str())
    {
        return Err(invalid("Recorded source and destination do not match"));
    }

    if source_fingerprint.identity == destination_fingerprint.identity {
        return Err(invalid("Source and destination are the same file"));
    }

    for previous in journal.entries()? {
        if previous.start.kind == OperationKind::MoveFinalization
            && previous.start.source == source
            && previous.start.destination.as_ref() == Some(&destination)
            && previous.start.fingerprint.as_ref() == Some(&source_fingerprint)
            && previous.finish.as_ref().is_none_or(|record| {
                record.outcome == OperationOutcome::Completed
                    || record.outcome == OperationOutcome::Partial
            })
        {
            return Err(invalid("Move already finalized or requires inspection"));
        }
    }

    let recovery = std::path::absolute(recovery)?;

    if source.parent() != recovery.parent() {
        return Err(invalid("Recovery file must share the source directory"));
    }

    let decision = plan_move(&source, &recovery, ConflictPolicy::Reject)?;

    let MoveDecision::Planned(recovery_move) = decision else {
        return Err(invalid("Could not create recovery move plan"));
    };

    if recovery_move.identity() != &source_fingerprint.identity
        || recovery_move.bytes() != source_fingerprint.bytes
    {
        return Err(invalid("Source changed during planning"));
    }

    let plan = MoveFinalizationPlan {
        original_id: id.to_owned(),
        source,
        destination,
        recovery,
        source_fingerprint,
        destination_fingerprint,
        recovery_move,
    };

    verify_files(&plan)?;

    Ok(plan)
}

pub fn execute_move_finalization(
    journal: &Journal,
    plan: &MoveFinalizationPlan,
) -> io::Result<TrackedOperation<MoveResult>> {
    let current = plan_move_finalization(journal, plan.original_id(), plan.recovery())?;

    if &current != plan {
        return Err(invalid("Finalization plan changed"));
    }

    let id = journal.begin_move_finalization(
        plan.source(),
        plan.destination(),
        plan.recovery(),
        plan.source_fingerprint.clone(),
    )?;

    let mut source_relocated = false;

    let result = (|| {
        verify_files(plan)?;

        let moved = execute_move(&plan.recovery_move)?;

        source_relocated = true;

        if fingerprint_file(plan.recovery())? != plan.source_fingerprint {
            return Err(invalid("Recovery file verification failed"));
        }

        if fingerprint_file(plan.destination())? != plan.destination_fingerprint {
            return Err(invalid("Destination changed; inspect recovery file"));
        }

        Ok(moved)
    })();

    let (outcome, hash, message) = match &result {
        Ok(_) => (
            OperationOutcome::Completed,
            Some(plan.source_fingerprint.hash.clone()),
            Some(format!("Finalization of operation {}", plan.original_id())),
        ),

        Err(error) => (
            if source_relocated {
                OperationOutcome::Partial
            } else {
                OperationOutcome::Failed
            },
            None,
            Some(format!(
                "Finalization of operation {} requires inspection: {error}",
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
