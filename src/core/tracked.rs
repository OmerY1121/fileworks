use super::journal::{Journal, OperationKind, OperationOutcome};
use super::moving::{MoveOutcome, MovePlan, execute_move_with_fallback};
use super::operations::{
    CopyCancelled, CopyExpectation, CopyPlan, CopyProgress, CopyResult, execute_copy_checked,
};
use std::io;
use std::sync::atomic::AtomicBool;

#[derive(Debug)]
pub struct TrackedOperation<T> {
    pub operation_id: String,
    pub result: io::Result<T>,
    pub journal_error: Option<io::Error>,
}

impl<T> TrackedOperation<T> {
    pub fn recorded(&self) -> bool {
        self.journal_error.is_none()
    }

    pub fn succeeded(&self) -> bool {
        self.result.is_ok()
    }
}

fn error_outcome(error: &io::Error) -> OperationOutcome {
    if error
        .get_ref()
        .is_some_and(|inner| inner.is::<CopyCancelled>())
    {
        OperationOutcome::Cancelled
    } else {
        OperationOutcome::Failed
    }
}

pub fn tracked_copy(
    journal: &Journal,
    plan: &CopyPlan,
) -> io::Result<TrackedOperation<CopyResult>> {
    let cancel = AtomicBool::new(false);

    tracked_copy_with_progress(journal, plan, &cancel, |_| {})
}

pub fn tracked_copy_with_progress(
    journal: &Journal,
    plan: &CopyPlan,
    cancel: &AtomicBool,
    on_progress: impl FnMut(CopyProgress),
) -> io::Result<TrackedOperation<CopyResult>> {
    tracked_copy_checked(journal, plan, cancel, on_progress, None)
}

pub(crate) fn tracked_copy_checked(
    journal: &Journal,
    plan: &CopyPlan,
    cancel: &AtomicBool,
    on_progress: impl FnMut(CopyProgress),
    expected: Option<&CopyExpectation>,
) -> io::Result<TrackedOperation<CopyResult>> {
    let id = journal.begin(
        OperationKind::Copy,
        &plan.source,
        Some(&plan.destination),
        plan.bytes,
    )?;

    let result = execute_copy_checked(plan, cancel, on_progress, expected);

    let result_fingerprint = result.as_ref().ok().and_then(|copy| {
        super::identity::fingerprint_file(&copy.destination)
            .ok()
            .filter(|fingerprint| {
                fingerprint.hash == copy.hash && fingerprint.bytes == copy.bytes_copied
            })
    });

    let (outcome, hash, message) = match &result {
        Ok(copy) => (OperationOutcome::Completed, Some(copy.hash.clone()), None),

        Err(error) => (error_outcome(error), None, Some(error.to_string())),
    };

    let journal_error = journal
        .finish_with_fingerprint(&id, outcome, hash, message, result_fingerprint)
        .err();

    Ok(TrackedOperation {
        operation_id: id,
        result,
        journal_error,
    })
}

pub fn tracked_move(
    journal: &Journal,
    plan: &MovePlan,
) -> io::Result<TrackedOperation<MoveOutcome>> {
    let fingerprint = super::identity::fingerprint_file(plan.source())?;

    if fingerprint.bytes != plan.bytes() || fingerprint.identity != *plan.identity() {
        return Err(io::Error::other("Source changed since move planning"));
    }

    let id = journal.begin_with_fingerprint(
        OperationKind::Move,
        plan.source(),
        Some(plan.destination()),
        plan.bytes(),
        Some(fingerprint.clone()),
    )?;

    let result = execute_move_with_fallback(plan);

    let result_fingerprint = match &result {
        Ok(MoveOutcome::SourceRetained(copy)) => {
            super::identity::fingerprint_file(&copy.destination)
                .ok()
                .filter(|fingerprint| {
                    fingerprint.hash == copy.hash && fingerprint.bytes == copy.bytes_copied
                })
        }

        _ => None,
    };

    let (outcome, hash, message) = match &result {
        Ok(MoveOutcome::Moved(_)) => (OperationOutcome::Completed, Some(fingerprint.hash), None),

        Ok(MoveOutcome::SourceRetained(copy)) => (
            OperationOutcome::SourceRetained,
            Some(copy.hash.clone()),
            Some("Verified copy created; source retained".into()),
        ),

        Err(error) => (error_outcome(error), None, Some(error.to_string())),
    };

    let journal_error = journal
        .finish_with_fingerprint(&id, outcome, hash, message, result_fingerprint)
        .err();

    Ok(TrackedOperation {
        operation_id: id,
        result,
        journal_error,
    })
}
