//! Read-only action previews. An estimate or plan carries no execution approval.
use super::{
    Action, Condition, FileActionPlan, MAX_ACTIONS, Workflow, WorkflowError,
    engine::{ExecutionGraph, RunState, StepHandler},
    inputs::{FileFacts, check_directory},
    relative_path,
};
use crate::core::{
    archive::{
        ArchiveLimits,
        advisor::{CompressionAdvice, CompressionGoal, advise_compression},
    },
    compare_merge::{
        CompareContext, CompareLimits, CompareOptions, CompareOutcome, SyncOptions, SyncPreview,
        compare_files, preview_folder_sync,
    },
    hashing::{HashAlgorithm, hash_snapshot, open_checked, verify_checked},
    operations::validate_destination,
    storage::ScanCancellation,
};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

const ANALYSIS_BYTES: u64 = crate::core::STREAM_BYTE_RANGE;

#[derive(Debug)]
pub enum StepPreview {
    File(FileActionPlan),
    Zip {
        source: PathBuf,
        destination: PathBuf,
        advice: CompressionAdvice,
    },
    Hash {
        blake3: String,
    },
    Compare {
        outcome: CompareOutcome,
    },
    Sync(SyncPreview),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Review {
    ReadOnly,
    NewOutput,
    SourceChange,
    SyncReview {
        replacements: usize,
        conflicts: usize,
    },
}

impl StepPreview {
    pub fn review(&self) -> Review {
        match self {
            Self::Hash { .. } | Self::Compare { .. } => Review::ReadOnly,
            Self::Zip { .. } | Self::File(FileActionPlan::Copy(_)) => Review::NewOutput,
            Self::File(FileActionPlan::Move(_)) => Review::SourceChange,
            Self::Sync(preview) => Review::SyncReview {
                replacements: preview.summary.replacements,
                conflicts: preview.summary.conflicts,
            },
        }
    }

    /// Logical payload at the destination. ZIP excludes headers, sync excludes
    /// retained backups, and a move reports the bytes staging could require.
    pub fn destination_payload_bytes(&self) -> u64 {
        match self {
            Self::File(FileActionPlan::Copy(plan)) => plan.bytes,
            Self::File(FileActionPlan::Move(plan)) => plan.bytes(),
            Self::Zip { advice, .. } => advice.estimated_payload_bytes,
            Self::Sync(preview) => preview.summary.copy_bytes,
            Self::Hash { .. } | Self::Compare { .. } => 0,
        }
    }
}

#[derive(Debug)]
pub struct WorkflowPreview {
    pub state: RunState,
    pub steps: Vec<StepPreview>,
}

impl WorkflowPreview {
    pub fn destination_payload_bytes(&self) -> u128 {
        self.steps
            .iter()
            .map(|step| u128::from(step.destination_payload_bytes()))
            .sum()
    }
}

/// Preview v1's ordered actions for one file or a directory sync input. Reads of
/// outputs produced earlier in the workflow require a future virtual filesystem.
pub fn preview_workflow(
    workflow: &Workflow,
    source_root: &Path,
    source: &str,
    destination_root: &Path,
    cancellation: ScanCancellation,
) -> Result<WorkflowPreview, WorkflowError> {
    let graph = ExecutionGraph::from_workflow(workflow)?;
    check_directory(source_root)?;
    check_directory(destination_root)?;
    let source_root = fs::canonicalize(source_root).map_err(WorkflowError::Io)?;
    let destination_root = fs::canonicalize(destination_root).map_err(WorkflowError::Io)?;
    let relative = relative_path(source)?;
    let source = source_root.join(&relative);
    let options = CompareOptions {
        limits: CompareLimits::new(4096, 4096, ANALYSIS_BYTES).map_err(WorkflowError::Compare)?,
        ..CompareOptions::default()
    };
    let mut handler = PreviewHandler {
        source_root,
        source,
        relative,
        destination_root,
        facts: None,
        outputs: Vec::new(),
        steps: Vec::new(),
        analysis_bytes_left: ANALYSIS_BYTES,
        compare: CompareContext::new(options, cancellation),
        source_moved: false,
    };
    let mut run = graph.start();
    let state = loop {
        handler
            .compare
            .check_cancelled()
            .map_err(WorkflowError::Compare)?;
        let state = run.step(&mut handler)?;
        if !matches!(state, RunState::Ready(_)) {
            break state;
        }
    };
    Ok(WorkflowPreview {
        state,
        steps: handler.steps,
    })
}

struct PreviewHandler {
    source_root: PathBuf,
    source: PathBuf,
    relative: PathBuf,
    destination_root: PathBuf,
    facts: Option<FileFacts>,
    outputs: Vec<PathBuf>,
    steps: Vec<StepPreview>,
    analysis_bytes_left: u64,
    compare: CompareContext,
    source_moved: bool,
}

impl PreviewHandler {
    fn check_output_overlap(&self, path: &Path) -> Result<(), WorkflowError> {
        let path = collision_key(path);
        if self
            .outputs
            .iter()
            .any(|output| path.starts_with(output) || output.starts_with(&path))
        {
            return Err(WorkflowError::Invalid("Overlapping workflow preview paths"));
        }
        Ok(())
    }

    fn record_output(&mut self, path: &Path) -> Result<(), WorkflowError> {
        self.check_output_overlap(path)?;
        self.outputs.push(collision_key(path));
        Ok(())
    }
}

impl StepHandler for PreviewHandler {
    type Error = WorkflowError;

    fn evaluate(&mut self, condition: &Condition) -> Result<bool, Self::Error> {
        if self.facts.is_none() {
            self.facts = Some(FileFacts::capture(&self.source_root, &self.relative)?);
        }
        self.facts
            .as_ref()
            .expect("captured facts")
            .matches(condition)
    }

    fn act(&mut self, action: &Action) -> Result<(), Self::Error> {
        if self.source_moved {
            return Err(WorkflowError::Invalid(
                "A workflow move or rename must be the last action",
            ));
        }
        self.check_output_overlap(&self.source)?;
        let preview = match action {
            Action::CopyOriginal {}
            | Action::Copy { .. }
            | Action::Move { .. }
            | Action::Rename { .. } => {
                let plan = action.plan_file(&self.source, &self.destination_root)?;
                let destination = match &plan {
                    FileActionPlan::Copy(plan) => &plan.destination,
                    FileActionPlan::Move(plan) => {
                        self.source_moved = true;
                        plan.destination()
                    }
                };
                self.record_output(destination)?;
                StepPreview::File(plan)
            }
            Action::Hash {} => {
                check_directory(parent(&self.source)?)?;
                let (file, metadata) = open_checked(&self.source).map_err(WorkflowError::Io)?;
                self.analysis_bytes_left =
                    self.analysis_bytes_left.checked_sub(metadata.len()).ok_or(
                        WorkflowError::LimitExceeded("Workflow hash preview byte limit reached"),
                    )?;
                let blake3 = hash_snapshot(&file, metadata.len(), HashAlgorithm::Blake3)
                    .map_err(WorkflowError::Io)?;
                verify_checked(&self.source, &file, &metadata).map_err(WorkflowError::Io)?;
                StepPreview::Hash { blake3 }
            }
            Action::Zip { destination } => {
                let destination = self.destination_root.join(relative_path(destination)?);
                self.record_output(&destination)?;
                validate_destination(&destination).map_err(WorkflowError::Io)?;
                check_directory(parent(&self.source)?)?;
                let advice = advise_compression(
                    std::slice::from_ref(&self.source),
                    CompressionGoal::Compatibility,
                    ArchiveLimits {
                        max_entries: 1,
                        max_file_bytes: ANALYSIS_BYTES,
                        max_total_bytes: ANALYSIS_BYTES,
                    },
                )
                .map_err(WorkflowError::Io)?;
                if advice.files != 1 || advice.directories != 0 {
                    return Err(WorkflowError::Invalid(
                        "Workflow ZIP requires a regular file",
                    ));
                }
                StepPreview::Zip {
                    source: self.source.clone(),
                    destination,
                    advice,
                }
            }
            Action::Compare { other } => {
                let other = self.destination_root.join(relative_path(other)?);
                self.check_output_overlap(&other)?;
                check_directory(parent(&self.source)?)?;
                check_directory(parent(&other)?)?;
                let comparison = compare_files(&self.source, other, &mut self.compare)
                    .map_err(WorkflowError::Compare)?;
                StepPreview::Compare {
                    outcome: comparison.outcome,
                }
            }
            Action::Sync { destination } => {
                let destination = self.destination_root.join(relative_path(destination)?);
                check_directory(&self.source)?;
                check_directory(&destination)?;
                self.record_output(&destination)?;
                StepPreview::Sync(
                    preview_folder_sync(
                        &self.source,
                        destination,
                        None,
                        SyncOptions::default(),
                        &mut self.compare,
                    )
                    .map_err(WorkflowError::Compare)?,
                )
            }
        };
        self.steps.push(preview);
        Ok(())
    }
}

/// Preflight an explicit rename batch under a selected root. Cycles, occupied
/// destinations and repeated paths are rejected before any file is modified.
pub fn preview_rename_batch(
    root: &Path,
    renames: &[(&str, &str)],
) -> Result<Vec<FileActionPlan>, WorkflowError> {
    if renames.len() > MAX_ACTIONS {
        return Err(WorkflowError::LimitExceeded(
            "Too many workflow batch renames",
        ));
    }
    check_directory(root)?;
    let root = fs::canonicalize(root).map_err(WorkflowError::Io)?;
    let mut seen = BTreeSet::new();
    let mut plans = Vec::with_capacity(renames.len());
    for &(source, destination) in renames {
        let source = root.join(relative_path(source)?);
        let resolved = root.join(relative_path(destination)?);
        if !seen.insert(collision_key(&source)) || !seen.insert(collision_key(&resolved)) {
            return Err(WorkflowError::Invalid("Overlapping workflow rename paths"));
        }
        plans.push(
            Action::Rename {
                destination: destination.into(),
            }
            .plan_file(&source, &root)?,
        );
    }
    Ok(plans)
}

fn parent(path: &Path) -> Result<&Path, WorkflowError> {
    path.parent()
        .ok_or(WorkflowError::Invalid("Missing workflow parent directory"))
}

fn collision_key(path: &Path) -> PathBuf {
    #[cfg(windows)]
    return PathBuf::from(path.to_string_lossy().to_uppercase());
    #[cfg(not(windows))]
    path.into()
}
