//! One-shot approval for a bounded, journaled, no-clobber copy.
use super::{
    FileActionPlan, WorkflowError,
    engine::RunState,
    preview::{StepPreview, WorkflowPreview},
};
use crate::core::{
    directory_move::directory_identity,
    hashing::{HashAlgorithm, hash_snapshot, open_checked, verify_checked},
    identity::identity_from_handle,
    journal::{Journal, OperationKind},
    operations::{CopyExpectation, CopyPlan, CopyResult, plan_copy},
    recovery::{RecoveryReport, inspect_unresolved},
    storage::ScanCancellation,
    tracked::{TrackedOperation, tracked_copy_checked},
};
use std::sync::atomic::AtomicBool;

pub const MAX_APPROVED_COPY_BYTES: u64 = crate::core::STREAM_BYTE_RANGE;

#[derive(Debug)]
struct PendingCopy {
    id: u64,
    plan: CopyPlan,
    expected: CopyExpectation,
}

/// A bounded inbox for one explicit review at a time. IDs only identify
/// current state; the caller must authorize the reviewer.
#[derive(Debug, Default)]
pub struct ApprovalInbox {
    next_id: u64,
    pending: Option<PendingCopy>,
}

impl ApprovalInbox {
    pub fn submit_copy(
        &mut self,
        preview: &WorkflowPreview,
        byte_budget: u64,
    ) -> Result<u64, WorkflowError> {
        if self.pending.is_some() {
            return Err(WorkflowError::Invalid("A FileFlow copy is already pending"));
        }
        let [StepPreview::File(FileActionPlan::Copy(plan))] = preview.steps.as_slice() else {
            return Err(WorkflowError::Invalid(
                "FileFlow approval requires exactly one copy",
            ));
        };
        if preview.state != RunState::Completed {
            return Err(WorkflowError::Invalid("FileFlow preview did not complete"));
        }
        if plan.bytes > byte_budget.min(MAX_APPROVED_COPY_BYTES) {
            return Err(WorkflowError::LimitExceeded(
                "FileFlow copy safety budget exceeded",
            ));
        }

        let current = plan_copy(&plan.source, &plan.destination).map_err(WorkflowError::Io)?;
        if &current != plan {
            return Err(WorkflowError::Invalid(
                "FileFlow copy plan changed before review",
            ));
        }
        let parent = plan
            .destination
            .parent()
            .ok_or(WorkflowError::Invalid("Missing copy destination parent"))?;
        let destination_parent = directory_identity(parent).map_err(WorkflowError::Io)?;
        let (file, metadata) = open_checked(&plan.source).map_err(WorkflowError::Io)?;
        if metadata.len() != plan.bytes {
            return Err(WorkflowError::Invalid("FileFlow copy source size changed"));
        }
        let hash =
            hash_snapshot(&file, plan.bytes, HashAlgorithm::Blake3).map_err(WorkflowError::Io)?;
        verify_checked(&plan.source, &file, &metadata).map_err(WorkflowError::Io)?;
        if identity_from_handle(&file).map_err(WorkflowError::Io)? != plan.source_identity {
            return Err(WorkflowError::Invalid(
                "FileFlow copy source changed before review",
            ));
        }

        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or(WorkflowError::LimitExceeded(
                "FileFlow approval IDs exhausted",
            ))?;
        let id = self.next_id;
        self.pending = Some(PendingCopy {
            id,
            plan: current,
            expected: CopyExpectation {
                hash,
                destination_parent,
            },
        });
        Ok(id)
    }

    /// Return the exact paths, size and content fingerprint presented for review.
    pub fn review(&self, id: u64) -> Result<(&CopyPlan, &str), WorkflowError> {
        let pending = self
            .pending
            .as_ref()
            .filter(|pending| pending.id == id)
            .ok_or(WorkflowError::Invalid("Unknown FileFlow approval"))?;
        Ok((&pending.plan, &pending.expected.hash))
    }

    pub fn reject(&mut self, id: u64) -> Result<(), WorkflowError> {
        self.take(id).map(drop)
    }

    pub fn approve(&mut self, id: u64) -> Result<ApprovedCopy, WorkflowError> {
        self.take(id).map(ApprovedCopy)
    }

    fn take(&mut self, id: u64) -> Result<PendingCopy, WorkflowError> {
        self.review(id)?;
        self.pending
            .take()
            .ok_or(WorkflowError::Invalid("Unknown FileFlow approval"))
    }
}

/// Consumed by execution so an old approval cannot retry a failed operation.
pub struct ApprovedCopy(PendingCopy);

impl ApprovedCopy {
    pub fn execute_with_cancellation(
        self,
        journal: &Journal,
        cancellation: &ScanCancellation,
    ) -> Result<TrackedOperation<CopyResult>, WorkflowError> {
        self.execute(journal, cancellation.flag())
    }

    /// The host must supply its private journal and authorize both reviewed paths.
    /// A journal finish error remains visible even when the copy was published.
    pub fn execute(
        self,
        journal: &Journal,
        cancel: &AtomicBool,
    ) -> Result<TrackedOperation<CopyResult>, WorkflowError> {
        tracked_copy_checked(
            journal,
            &self.0.plan,
            cancel,
            |_| {},
            Some(&self.0.expected),
        )
        .map_err(WorkflowError::Io)
    }
}

/// Inspect the existing operation checkpoint after interruption. Recovery is
/// advisory here and does not remove or overwrite either file.
pub fn inspect_interrupted_copy(
    journal: &Journal,
    id: &str,
) -> Result<RecoveryReport, WorkflowError> {
    let entry = journal.get(id).map_err(WorkflowError::Io)?;
    if entry.start.kind != OperationKind::Copy || !entry.unresolved() {
        return Err(WorkflowError::Invalid(
            "Expected an unresolved copy checkpoint",
        ));
    }
    inspect_unresolved(journal, id).map_err(WorkflowError::Io)
}
