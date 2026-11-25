use super::journal::Journal;
use super::operations::{
    ConflictPolicy, CopyDecision, CopyPlan, CopyResult, plan_copy, plan_copy_with_policy,
};
use super::overwrite::{OverwritePlan, OverwriteReport, execute_overwrite, plan_overwrite};
use super::tracked::{TrackedOperation, tracked_copy};
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum CopyConflictPolicy {
    #[default]
    Reject,
    Skip,
    Rename,
    Overwrite {
        backup: PathBuf,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyOperationPlan {
    Copy(CopyPlan),
    Overwrite(Box<OverwritePlan>),
    Skipped {
        source: PathBuf,
        destination: PathBuf,
    },
}

#[derive(Debug)]
pub enum CopyOperationOutcome {
    Copied(TrackedOperation<CopyResult>),
    Overwritten(OverwriteReport),
    Skipped {
        source: PathBuf,
        destination: PathBuf,
    },
}

pub fn plan_copy_operation(
    source: impl AsRef<Path>,
    destination: impl AsRef<Path>,
    policy: &CopyConflictPolicy,
) -> io::Result<CopyOperationPlan> {
    let source = source.as_ref();
    let destination = destination.as_ref();

    let basic_policy = match policy {
        CopyConflictPolicy::Reject => ConflictPolicy::Reject,

        CopyConflictPolicy::Skip => ConflictPolicy::Skip,

        CopyConflictPolicy::Rename => ConflictPolicy::Rename,

        CopyConflictPolicy::Overwrite { backup } => {
            return match plan_copy(source, destination) {
                Ok(plan) => Ok(CopyOperationPlan::Copy(plan)),

                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    plan_overwrite(source, destination, backup)
                        .map(|plan| CopyOperationPlan::Overwrite(Box::new(plan)))
                }

                Err(error) => Err(error),
            };
        }
    };

    match plan_copy_with_policy(source, destination, basic_policy)? {
        CopyDecision::Planned(plan) => Ok(CopyOperationPlan::Copy(plan)),

        CopyDecision::Skipped {
            source,
            destination,
        } => Ok(CopyOperationPlan::Skipped {
            source,
            destination,
        }),
    }
}

pub fn execute_copy_operation(
    journal: &Journal,
    plan: &CopyOperationPlan,
) -> io::Result<CopyOperationOutcome> {
    match plan {
        CopyOperationPlan::Copy(plan) => {
            tracked_copy(journal, plan).map(CopyOperationOutcome::Copied)
        }

        CopyOperationPlan::Overwrite(plan) => {
            execute_overwrite(journal, plan).map(CopyOperationOutcome::Overwritten)
        }

        CopyOperationPlan::Skipped {
            source,
            destination,
        } => Ok(CopyOperationOutcome::Skipped {
            source: source.clone(),
            destination: destination.clone(),
        }),
    }
}
