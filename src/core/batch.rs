use super::hashing::{open_checked, verify_checked};
use super::operations::{
    CopyPlan, CopyResult, execute_copy_with_progress, plan_copy, validate_destination,
    validate_parent,
};
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct BatchPlan {
    directories: Vec<(PathBuf, PathBuf)>,
    files: Vec<CopyPlan>,
}

impl BatchPlan {
    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    pub fn directory_count(&self) -> usize {
        self.directories.len()
    }

    pub fn total_bytes(&self) -> u128 {
        self.files.iter().map(|file| u128::from(file.bytes)).sum()
    }
}

#[derive(Debug)]
pub struct BatchFailure {
    pub path: PathBuf,
    pub error: io::Error,
}

#[derive(Debug, Default)]
pub struct BatchReport {
    pub copied_files: Vec<CopyResult>,
    pub created_directories: Vec<PathBuf>,
    pub failure: Option<BatchFailure>,
}

impl BatchReport {
    pub fn completed(&self) -> bool {
        self.failure.is_none()
    }

    pub fn bytes_copied(&self) -> u128 {
        self.copied_files
            .iter()
            .map(|file| u128::from(file.bytes_copied))
            .sum()
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

pub fn plan_batch_copy(
    sources: &[PathBuf],
    destination_directory: impl AsRef<Path>,
) -> io::Result<BatchPlan> {
    if sources.is_empty() {
        return Err(invalid("No source files selected"));
    }

    let destination_directory = std::path::absolute(destination_directory)?;

    validate_parent(&destination_directory)?;

    let destination_directory = fs::canonicalize(destination_directory)?;

    let mut destinations = BTreeSet::new();
    let mut files = Vec::new();

    for source in sources {
        let name = source
            .file_name()
            .ok_or_else(|| invalid("Invalid source file name"))?;

        let destination = destination_directory.join(name);

        if !destinations.insert(destination.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Multiple sources have the same destination",
            ));
        }

        files.push(plan_copy(source, destination)?);
    }

    Ok(BatchPlan {
        directories: Vec::new(),
        files,
    })
}

fn is_inside(path: &Path, root: &Path) -> bool {
    #[cfg(windows)]
    {
        let path = path.to_string_lossy().to_lowercase();
        let root = root.to_string_lossy().to_lowercase();

        Path::new(&path).starts_with(Path::new(&root))
    }

    #[cfg(not(windows))]
    {
        path.starts_with(root)
    }
}

pub fn plan_directory_copy(
    source: impl AsRef<Path>,
    destination: impl AsRef<Path>,
) -> io::Result<BatchPlan> {
    let source = std::path::absolute(source)?;
    let destination = std::path::absolute(destination)?;

    validate_parent(&source)?;
    validate_destination(&destination)?;

    let source_root = fs::canonicalize(&source)?;

    let parent = destination
        .parent()
        .ok_or_else(|| invalid("Missing destination parent"))?;

    let parent = fs::canonicalize(parent)?;

    if is_inside(&parent, &source_root) {
        return Err(invalid("Cannot copy a directory into itself"));
    }

    let name = destination
        .file_name()
        .ok_or_else(|| invalid("Invalid destination name"))?;

    let destination_root = parent.join(name);

    let mut plan = BatchPlan {
        directories: Vec::new(),
        files: Vec::new(),
    };

    let mut pending = vec![(source_root, destination_root)];

    while let Some((source_dir, target_dir)) = pending.pop() {
        validate_parent(&source_dir)?;

        plan.directories
            .push((source_dir.clone(), target_dir.clone()));

        let mut entries = fs::read_dir(&source_dir)?.collect::<Result<Vec<_>, _>>()?;

        entries.sort_by_key(|entry| entry.file_name());

        for entry in entries {
            let source_path = entry.path();
            let target_path = target_dir.join(entry.file_name());

            let metadata = fs::symlink_metadata(&source_path)?;

            if metadata.file_type().is_symlink() {
                return Err(invalid("Symbolic links are not supported"));
            }

            if metadata.is_dir() {
                validate_parent(&source_path)?;

                pending.push((source_path, target_path));
            } else {
                let (file, metadata) = open_checked(&source_path)?;

                verify_checked(&source_path, &file, &metadata)?;

                plan.files.push(CopyPlan {
                    source_identity: super::identity::identity_from_handle(&file)?,
                    source: source_path,
                    destination: target_path,
                    bytes: metadata.len(),
                });
            }
        }
    }

    Ok(plan)
}

use super::operations::{CopyPhase, check_cancel};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchPhase {
    CreatingDirectories,
    File(CopyPhase),
    Completed,
}

#[derive(Debug, Clone)]
pub struct BatchProgress {
    pub phase: BatchPhase,
    pub current_path: Option<PathBuf>,
    pub completed_files: usize,
    pub total_files: usize,
    pub created_directories: usize,
    pub total_directories: usize,
    pub bytes_copied: u128,
    pub total_bytes: u128,
    pub elapsed: std::time::Duration,
    pub bytes_per_second: f64,
    pub remaining_seconds: Option<f64>,
}

impl BatchProgress {
    pub fn percentage(&self) -> f64 {
        if self.total_bytes == 0 {
            return if self.phase == BatchPhase::Completed {
                100.0
            } else {
                0.0
            };
        }

        (self.bytes_copied as f64 / self.total_bytes as f64 * 100.0).clamp(0.0, 100.0)
    }
}

impl BatchReport {
    pub fn cancelled(&self) -> bool {
        self.failure.as_ref().is_some_and(|failure| {
            failure
                .error
                .get_ref()
                .is_some_and(|error| error.is::<super::operations::CopyCancelled>())
        })
    }
}

pub fn execute_batch(plan: &BatchPlan) -> BatchReport {
    let cancel = std::sync::atomic::AtomicBool::new(false);

    execute_batch_with_progress(plan, &cancel, |_| {})
}

pub fn execute_batch_with_progress(
    plan: &BatchPlan,
    cancel: &std::sync::atomic::AtomicBool,
    mut on_progress: impl FnMut(BatchProgress),
) -> BatchReport {
    use std::time::Instant;

    let mut report = BatchReport::default();

    let start = Instant::now();
    let total_bytes = plan.total_bytes();
    let mut completed_bytes = 0u128;

    let mut emit =
        |phase: BatchPhase, path: Option<&Path>, bytes: u128, files: usize, directories: usize| {
            let elapsed = start.elapsed();
            let seconds = elapsed.as_secs_f64();

            let speed = if seconds > 0.0 {
                bytes as f64 / seconds
            } else {
                0.0
            };

            let remaining = if speed > 0.0 && phase == BatchPhase::File(CopyPhase::Copying) {
                Some(total_bytes.saturating_sub(bytes) as f64 / speed)
            } else {
                None
            };

            on_progress(BatchProgress {
                phase,
                current_path: path.map(Path::to_path_buf),
                completed_files: files,
                total_files: plan.file_count(),
                created_directories: directories,
                total_directories: plan.directory_count(),
                bytes_copied: bytes,
                total_bytes,
                elapsed,
                bytes_per_second: speed,
                remaining_seconds: remaining,
            });
        };

    for (source, destination) in &plan.directories {
        emit(
            BatchPhase::CreatingDirectories,
            Some(destination),
            completed_bytes,
            report.copied_files.len(),
            report.created_directories.len(),
        );

        let result = check_cancel(cancel)
            .and_then(|()| validate_parent(source))
            .and_then(|()| validate_destination(destination))
            .and_then(|()| fs::create_dir(destination));

        match result {
            Ok(()) => {
                report.created_directories.push(destination.clone());
            }

            Err(error) => {
                report.failure = Some(BatchFailure {
                    path: destination.clone(),
                    error,
                });

                return report;
            }
        }
    }

    for file in &plan.files {
        let result = execute_copy_with_progress(file, cancel, |event| {
            let finished = usize::from(event.phase == CopyPhase::Completed);

            emit(
                BatchPhase::File(event.phase),
                Some(&file.destination),
                completed_bytes + u128::from(event.bytes_copied),
                report.copied_files.len() + finished,
                report.created_directories.len(),
            );
        });

        match result {
            Ok(result) => {
                completed_bytes += u128::from(result.bytes_copied);

                report.copied_files.push(result);
            }

            Err(error) => {
                report.failure = Some(BatchFailure {
                    path: file.destination.clone(),
                    error,
                });

                return report;
            }
        }
    }

    emit(
        BatchPhase::Completed,
        None,
        completed_bytes,
        report.copied_files.len(),
        report.created_directories.len(),
    );

    report
}

mod tracked_batch {
    use super::{BatchPlan, plan_batch_copy};
    use crate::core::journal::{Journal, OperationKind, OperationOutcome};
    use crate::core::moving::{MoveDecision, MoveOutcome, MovePlan, plan_move};
    use crate::core::operations::{
        ConflictPolicy, CopyCancelled, CopyProgress, CopyResult, validate_destination,
        validate_parent,
    };
    use crate::core::tracked::{TrackedOperation, tracked_copy_with_progress, tracked_move};
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Debug)]
    pub enum BatchStop {
        Cancelled { path: PathBuf },
        DirectoryFailed { path: PathBuf, error: io::Error },
        JournalStartFailed { path: PathBuf, error: io::Error },
        JournalFinishFailed { path: PathBuf, message: String },
        FileFailed { path: PathBuf },
        SourceRetained { path: PathBuf },
    }

    #[derive(Debug)]
    pub struct TrackedBatchReport<T> {
        pub files: Vec<TrackedOperation<T>>,
        pub created_directories: Vec<PathBuf>,
        pub directory_operation_ids: Vec<String>,
        pub stop: Option<BatchStop>,
    }

    impl<T> Default for TrackedBatchReport<T> {
        fn default() -> Self {
            Self {
                files: Vec::new(),
                created_directories: Vec::new(),
                directory_operation_ids: Vec::new(),
                stop: None,
            }
        }
    }

    impl<T> TrackedBatchReport<T> {
        pub fn completed(&self) -> bool {
            self.stop.is_none()
        }

        pub fn cancelled(&self) -> bool {
            matches!(self.stop, Some(BatchStop::Cancelled { .. }))
        }

        pub fn successful_files(&self) -> usize {
            self.files.iter().filter(|file| file.succeeded()).count()
        }
    }

    pub fn execute_tracked_batch_copy(
        journal: &Journal,
        plan: &BatchPlan,
        cancel: &AtomicBool,
        mut on_progress: impl FnMut(&Path, CopyProgress),
    ) -> TrackedBatchReport<CopyResult> {
        let mut report = TrackedBatchReport::default();

        for (source, destination) in &plan.directories {
            if cancel.load(Ordering::Relaxed) {
                report.stop = Some(BatchStop::Cancelled {
                    path: destination.clone(),
                });
                return report;
            }

            let id =
                match journal.begin(OperationKind::CreateDirectory, source, Some(destination), 0) {
                    Ok(id) => id,
                    Err(error) => {
                        report.stop = Some(BatchStop::JournalStartFailed {
                            path: destination.clone(),
                            error,
                        });
                        return report;
                    }
                };

            let result = validate_parent(source)
                .and_then(|()| validate_destination(destination))
                .and_then(|()| fs::create_dir(destination));

            let (outcome, message) = match &result {
                Ok(()) => {
                    report.created_directories.push(destination.clone());

                    (OperationOutcome::Completed, None)
                }

                Err(error) => (OperationOutcome::Failed, Some(error.to_string())),
            };

            let recorded = journal.finish(&id, outcome, None, message);

            report.directory_operation_ids.push(id);

            if let Err(error) = recorded {
                report.stop = Some(BatchStop::JournalFinishFailed {
                    path: destination.clone(),
                    message: error.to_string(),
                });
                return report;
            }

            if let Err(error) = result {
                report.stop = Some(BatchStop::DirectoryFailed {
                    path: destination.clone(),
                    error,
                });
                return report;
            }
        }

        for file in &plan.files {
            if cancel.load(Ordering::Relaxed) {
                report.stop = Some(BatchStop::Cancelled {
                    path: file.destination.clone(),
                });
                return report;
            }

            let tracked = match tracked_copy_with_progress(journal, file, cancel, |event| {
                on_progress(&file.destination, event)
            }) {
                Ok(tracked) => tracked,
                Err(error) => {
                    report.stop = Some(BatchStop::JournalStartFailed {
                        path: file.destination.clone(),
                        error,
                    });
                    return report;
                }
            };

            let stop = if let Some(error) = &tracked.journal_error {
                Some(BatchStop::JournalFinishFailed {
                    path: file.destination.clone(),
                    message: error.to_string(),
                })
            } else {
                match &tracked.result {
                    Ok(_) => None,

                    Err(error)
                        if error
                            .get_ref()
                            .is_some_and(|inner| inner.is::<CopyCancelled>()) =>
                    {
                        Some(BatchStop::Cancelled {
                            path: file.destination.clone(),
                        })
                    }

                    Err(_) => Some(BatchStop::FileFailed {
                        path: file.destination.clone(),
                    }),
                }
            };

            report.files.push(tracked);

            if stop.is_some() {
                report.stop = stop;
                return report;
            }
        }

        report
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct BatchMovePlan {
        files: Vec<MovePlan>,
    }

    impl BatchMovePlan {
        pub fn file_count(&self) -> usize {
            self.files.len()
        }

        pub fn total_bytes(&self) -> u128 {
            self.files.iter().map(|file| u128::from(file.bytes())).sum()
        }
    }

    pub fn plan_batch_move(sources: &[PathBuf], destination: &Path) -> io::Result<BatchMovePlan> {
        let copy_plan = plan_batch_copy(sources, destination)?;

        let mut files = Vec::new();

        for file in &copy_plan.files {
            let decision = plan_move(&file.source, &file.destination, ConflictPolicy::Reject)?;

            match decision {
                MoveDecision::Planned(plan) => {
                    files.push(plan);
                }

                MoveDecision::Skipped { .. } => {
                    return Err(io::Error::other("Unexpected skipped batch move"));
                }
            }
        }

        Ok(BatchMovePlan { files })
    }

    pub fn execute_tracked_batch_move(
        journal: &Journal,
        plan: &BatchMovePlan,
        cancel: &AtomicBool,
    ) -> TrackedBatchReport<MoveOutcome> {
        let mut report = TrackedBatchReport::default();

        for file in &plan.files {
            let path = file.destination().to_path_buf();

            if cancel.load(Ordering::Relaxed) {
                report.stop = Some(BatchStop::Cancelled { path });
                return report;
            }

            let tracked = match tracked_move(journal, file) {
                Ok(tracked) => tracked,
                Err(error) => {
                    report.stop = Some(BatchStop::JournalStartFailed { path, error });
                    return report;
                }
            };

            let stop = if let Some(error) = &tracked.journal_error {
                Some(BatchStop::JournalFinishFailed {
                    path,
                    message: error.to_string(),
                })
            } else {
                match &tracked.result {
                    Ok(MoveOutcome::Moved(_)) => None,

                    Ok(MoveOutcome::SourceRetained(_)) => Some(BatchStop::SourceRetained { path }),

                    Err(_) => Some(BatchStop::FileFailed { path }),
                }
            };

            report.files.push(tracked);

            if stop.is_some() {
                report.stop = stop;
                return report;
            }
        }

        report
    }
}

pub use tracked_batch::{
    BatchMovePlan, BatchStop, TrackedBatchReport, execute_tracked_batch_copy,
    execute_tracked_batch_move, plan_batch_move,
};
