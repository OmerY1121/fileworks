//! Immutable single-step approvals. Session owners select roots and present the
//! exact proposed operation before consuming the review.
use super::{
    FileActionPlan, WorkflowError,
    engine::RunState,
    preview::{StepPreview, WorkflowPreview},
    safety::MAX_APPROVED_COPY_BYTES,
};
use crate::core::{
    archive::zip_io::create_reviewed_zip,
    compare_merge::{
        CompareContext, MergePlanDraft, PlannedMergeOperation, execute_merge_checkpoint,
        execute_merge_checkpoint_preserving_originals, prepare_merge_checkpoint, prepare_sync_plan,
    },
    directory_move::directory_identity,
    identity::{FileFingerprint, FileIdentity, fingerprint_file},
    journal::{Journal, OperationKind, OperationOutcome},
    moving::MovePlan,
    tracked::tracked_move,
};
use std::{
    io,
    path::{Path, PathBuf},
};

#[derive(Debug)]
pub enum ReviewedAction {
    Copy {
        plan: crate::core::operations::CopyPlan,
        inbox: Box<super::safety::ApprovalInbox>,
        id: u64,
    },
    Move {
        plan: MovePlan,
        fingerprint: FileFingerprint,
        parent: FileIdentity,
    },
    Zip {
        source: PathBuf,
        destination: PathBuf,
        fingerprint: FileFingerprint,
        parent: FileIdentity,
    },
    Sync {
        roots: [PathBuf; 2],
        draft: Box<MergePlanDraft>,
    },
}
fn parent_identity(path: &Path) -> io::Result<FileIdentity> {
    directory_identity(
        path.parent()
            .ok_or_else(|| io::Error::other("Missing destination parent"))?,
    )
}

impl ReviewedAction {
    pub fn sequence(
        preview: WorkflowPreview,
        ctx: &mut CompareContext,
    ) -> Result<Vec<Self>, WorkflowError> {
        if preview.state != RunState::Completed {
            return Ok(Vec::new());
        }
        let mut result = Vec::new();
        let mut budget = MAX_APPROVED_COPY_BYTES;
        for step in preview.steps {
            ctx.check_cancelled().map_err(WorkflowError::Compare)?;
            let bytes = match &step {
                StepPreview::File(FileActionPlan::Copy(plan)) => plan.bytes,
                StepPreview::File(FileActionPlan::Move(plan)) => plan.bytes(),
                StepPreview::Zip { advice, .. } => advice.original_bytes,
                StepPreview::Hash { .. } | StepPreview::Compare { .. } => continue,
                StepPreview::Sync(_) => step.destination_payload_bytes(),
            };
            if bytes > budget {
                return Ok(Vec::new());
            }
            budget -= bytes;
            let part = WorkflowPreview {
                state: RunState::Completed,
                steps: vec![step],
            };
            let Some(action) = Self::prepare(&part, ctx)? else {
                return Ok(Vec::new());
            };
            result.push(action);
        }
        Ok(result)
    }
    pub fn prepare(
        preview: &WorkflowPreview,
        ctx: &mut CompareContext,
    ) -> Result<Option<Self>, WorkflowError> {
        if preview.state != RunState::Completed {
            return Ok(None);
        }
        match preview.steps.as_slice() {
            [StepPreview::File(FileActionPlan::Copy(plan))]
                if plan.bytes <= MAX_APPROVED_COPY_BYTES =>
            {
                let mut inbox = super::safety::ApprovalInbox::default();
                let id = inbox.submit_copy(preview, MAX_APPROVED_COPY_BYTES)?;
                Ok(Some(Self::Copy {
                    plan: plan.clone(),
                    inbox: Box::new(inbox),
                    id,
                }))
            }
            [StepPreview::Sync(sync)] if sync.conflicts_resolved() => {
                let draft = prepare_sync_plan(sync, None, ctx).map_err(WorkflowError::Compare)?;
                Ok(Some(Self::Sync {
                    roots: sync.roots.clone(),
                    draft: Box::new(draft),
                }))
            }
            [StepPreview::File(FileActionPlan::Move(plan))]
                if plan.bytes() <= MAX_APPROVED_COPY_BYTES =>
            {
                let fingerprint = fingerprint_file(plan.source()).map_err(WorkflowError::Io)?;
                if fingerprint.bytes != plan.bytes() || &fingerprint.identity != plan.identity() {
                    return Err(WorkflowError::Invalid("Move source changed"));
                }
                Ok(Some(Self::Move {
                    parent: parent_identity(plan.destination()).map_err(WorkflowError::Io)?,
                    plan: plan.clone(),
                    fingerprint,
                }))
            }
            [
                StepPreview::Zip {
                    source,
                    destination,
                    advice,
                },
            ] if advice.original_bytes <= MAX_APPROVED_COPY_BYTES => {
                let fingerprint = fingerprint_file(source).map_err(WorkflowError::Io)?;
                if fingerprint.bytes > MAX_APPROVED_COPY_BYTES {
                    return Err(WorkflowError::LimitExceeded("ZIP approval budget exceeded"));
                }
                Ok(Some(Self::Zip {
                    source: source.clone(),
                    destination: destination.clone(),
                    parent: parent_identity(destination).map_err(WorkflowError::Io)?,
                    fingerprint,
                }))
            }
            _ => Ok(None),
        }
    }
    pub fn paths(&self) -> (&Path, &Path) {
        match self {
            Self::Zip {
                source,
                destination,
                ..
            } => (source, destination),
            Self::Copy { plan, .. } => (&plan.source, &plan.destination),
            Self::Move { plan, .. } => (plan.source(), plan.destination()),
            Self::Sync { roots, .. } => (&roots[0], &roots[1]),
        }
    }
    pub fn changes_existing_files(&self) -> bool {
        match self {
            Self::Move { .. } => true,
            Self::Zip { .. } | Self::Copy { .. } => false,
            Self::Sync { draft, .. } => draft.operations().iter().any(|op| {
                matches!(
                    op,
                    PlannedMergeOperation::DeleteFile { .. }
                        | PlannedMergeOperation::CopyFile {
                            expected_destination: Some(_),
                            ..
                        }
                )
            }),
        }
    }
    pub fn description(&self) -> String {
        self.localized_description(false)
    }

    pub fn localized_description(&self, turkish: bool) -> String {
        let label = |en: &'static str, tr: &'static str| if turkish { tr } else { en };
        let (from, to) = self.paths();
        let action = match self {
            Self::Copy { plan, .. } if turkish => {
                format!("Yeni kopya oluştur ({} bayt)", plan.bytes)
            }
            Self::Move { fingerprint, .. } if turkish => format!(
                "Dosyayı taşı veya yeniden adlandır ({} bayt, BLAKE3 {})",
                fingerprint.bytes, fingerprint.hash
            ),
            Self::Zip { fingerprint, .. } if turkish => format!(
                "Tek dosyalı ZIP oluştur ({} bayt, BLAKE3 {})",
                fingerprint.bytes, fingerprint.hash
            ),
            Self::Copy { plan, .. } => format!("Create new copy ({} bytes)", plan.bytes),
            Self::Move { fingerprint, .. } => format!(
                "Move or rename one file ({} bytes, BLAKE3 {})",
                fingerprint.bytes, fingerprint.hash
            ),
            Self::Zip { fingerprint, .. } => format!(
                "Create a ZIP of one file ({} bytes, BLAKE3 {})",
                fingerprint.bytes, fingerprint.hash
            ),
            Self::Sync { draft, .. } => {
                let mut description = if turkish {
                    format!("İncelenen {} işlemi eşitle", draft.operations().len())
                } else {
                    format!(
                        "Synchronize {} reviewed operations",
                        draft.operations().len()
                    )
                };
                for op in draft.operations() {
                    use std::fmt::Write;
                    match op {
                        PlannedMergeOperation::CopyFile {
                            destination,
                            expected_destination,
                            ..
                        } => {
                            let verb = if expected_destination.is_some() {
                                label("Replace", "Değiştir")
                            } else {
                                label("Create", "Oluştur")
                            };
                            let _ = write!(description, "\n{verb} {destination:?}");
                        }
                        PlannedMergeOperation::CreateDirectory { destination } => {
                            let _ = write!(
                                description,
                                "\n{} {destination:?}",
                                label("Create directory", "Dizin oluştur")
                            );
                        }
                        PlannedMergeOperation::DeleteFile { destination, .. } => {
                            let _ = write!(
                                description,
                                "\n{} {destination:?}",
                                label("Retain original and remove", "Aslı sakla ve kaldır")
                            );
                        }
                        PlannedMergeOperation::WriteNewUtf8 { destination, .. } => {
                            let _ = write!(
                                description,
                                "\n{} {destination:?}",
                                label("Write new file", "Yeni dosya yaz")
                            );
                        }
                    }
                }
                description
            }
        };
        format!(
            "{action}\n{}: {from:?}\n{}: {to:?}",
            label("Source", "Kaynak"),
            label("Destination", "Hedef")
        )
    }
    pub fn execute(
        self,
        journal: &Journal,
        checkpoint_parent: &Path,
        ctx: &mut CompareContext,
    ) -> Result<String, String> {
        let preserve = self.changes_existing_files();
        ctx.check_cancelled().map_err(|e| e.to_string())?;
        match self {
            Self::Copy { mut inbox, id, .. } => {
                let copy = inbox.approve(id).map_err(|e| e.to_string())?;
                let result = copy
                    .execute_with_cancellation(journal, ctx.cancellation())
                    .map_err(|e| e.to_string())?;
                result
                    .result
                    .map_err(|e| format!("Copy {}: {e}", result.operation_id))?;
                if let Some(err) = result.journal_error {
                    return Err(format!(
                        "Copy {} published; journal error: {err}",
                        result.operation_id
                    ));
                }
                Ok(format!("Copied. Operation {}", result.operation_id))
            }
            Self::Move {
                plan,
                fingerprint,
                parent,
            } => {
                if parent_identity(plan.destination()).map_err(|e| e.to_string())? != parent
                    || fingerprint_file(plan.source()).map_err(|e| e.to_string())? != fingerprint
                {
                    return Err("Move review expired".into());
                }
                let tracked = tracked_move(journal, &plan).map_err(|e| e.to_string())?;
                let outcome = tracked
                    .result
                    .map_err(|e| format!("Move {}: {e}", tracked.operation_id))?;
                if let Some(err) = tracked.journal_error {
                    return Err(format!(
                        "Move {} finished with journal error: {err}",
                        tracked.operation_id
                    ));
                }
                let status = match outcome {
                    crate::core::moving::MoveOutcome::Moved(_) => "Moved",
                    crate::core::moving::MoveOutcome::SourceRetained(_) => {
                        "Copy created; source retained"
                    }
                };
                Ok(format!("{status}. Operation {}", tracked.operation_id))
            }
            Self::Zip {
                source,
                destination,
                fingerprint,
                parent,
            } => {
                let id = journal
                    .begin_archive(
                        OperationKind::ArchiveCreate,
                        std::slice::from_ref(&source),
                        Some(&destination),
                    )
                    .map_err(|e| e.to_string())?;
                let result = create_reviewed_zip(&source, &destination, &fingerprint, &parent);
                let outcome = if result.is_ok() {
                    OperationOutcome::Completed
                } else {
                    OperationOutcome::Failed
                };
                journal
                    .finish(
                        &id,
                        outcome,
                        None,
                        result.as_ref().err().map(ToString::to_string),
                    )
                    .map_err(|e| {
                        format!("Inspect ZIP operation {id}: journal finish failed: {e}")
                    })?;
                result
                    .map(|_| format!("ZIP created. Operation {id}"))
                    .map_err(|e| format!("ZIP operation {id}: {e}"))
            }
            Self::Sync { draft, .. } => {
                let checkpoint = prepare_merge_checkpoint(draft.approve(), checkpoint_parent, ctx)
                    .map_err(|e| e.to_string())?;
                let directory = checkpoint.directory().to_owned();
                let receipt = if preserve {
                    execute_merge_checkpoint_preserving_originals(checkpoint, ctx)
                } else {
                    execute_merge_checkpoint(checkpoint, ctx)
                }
                .map_err(|e| format!("Checkpoint {directory:?}: {e}"))?;
                if let Some(error) = receipt.failure() {
                    return Err(format!("Sync incomplete at {directory:?}: {error}"));
                }
                Ok(format!("Sync completed. Checkpoint {directory:?}"))
            }
        }
    }
}
