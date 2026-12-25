//! Read-only recursive comparison by exact relative path. No merge authorization.

mod rename;
pub use rename::{
    RenameAmbiguity, RenameEvidence, RenameKind, RenameMatch, RenameReport, detect_renames,
};

use super::file::compare_snapshots;
use super::snapshot::validate_path;
use super::{
    CompareContext, CompareError, CompareMode, CompareOutcome, CompareResult, FileSnapshot,
};
use crate::core::identity::{FileIdentity, identity_from_handle};
use std::collections::BTreeMap;
use std::fs::{self, Metadata, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const MAX_DEPTH: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum FolderEntryKind {
    File,
    Directory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum FolderEntryOutcome {
    LeftOnly,
    RightOnly,
    TypeMismatch,
    BothDirectories,
    MetadataMatchUnverified,
    IdenticalContent,
    Different,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FolderEntryComparison {
    pub relative_path: PathBuf,
    pub left_kind: Option<FolderEntryKind>,
    pub right_kind: Option<FolderEntryKind>,
    pub left_bytes: Option<u64>,
    pub right_bytes: Option<u64>,
    pub outcome: FolderEntryOutcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub struct FolderSummary {
    pub left_only: usize,
    pub right_only: usize,
    pub type_mismatches: usize,
    pub both_directories: usize,
    pub metadata_matches: usize,
    pub identical_files: usize,
    pub different_files: usize,
}

impl FolderSummary {
    fn record(&mut self, outcome: FolderEntryOutcome) {
        match outcome {
            FolderEntryOutcome::LeftOnly => self.left_only += 1,
            FolderEntryOutcome::RightOnly => self.right_only += 1,
            FolderEntryOutcome::TypeMismatch => self.type_mismatches += 1,
            FolderEntryOutcome::BothDirectories => self.both_directories += 1,
            FolderEntryOutcome::MetadataMatchUnverified => self.metadata_matches += 1,
            FolderEntryOutcome::IdenticalContent => self.identical_files += 1,
            FolderEntryOutcome::Different => self.different_files += 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FolderComparison {
    pub left_root: PathBuf,
    pub right_root: PathBuf,
    pub mode: CompareMode,
    pub entries: Vec<FolderEntryComparison>,
    pub summary: FolderSummary,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DirectorySnapshot {
    identity: FileIdentity,
    modified: SystemTime,
}

fn check_supported(metadata: &Metadata) -> CompareResult<()> {
    if metadata.file_type().is_symlink() || (!metadata.is_dir() && !metadata.is_file()) {
        return Err(CompareError::InvalidInput(
            "Unsupported folder comparison entry",
        ));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if crate::core::storage::windows_attributes_require_skip(metadata.file_attributes()) {
            return Err(CompareError::InvalidInput("Offline or reparse-point entry"));
        }
    }
    Ok(())
}

// Check ancestor components too: a safe final name is not enough. This is
// best-effort validation, not race-free handle-relative traversal.
fn check_directory_chain(path: &Path, context: &CompareContext) -> CompareResult<()> {
    validate_path(path)?;
    for ancestor in path.ancestors() {
        if !ancestor.is_absolute() {
            break;
        }
        context.check_cancelled()?;
        let metadata = fs::symlink_metadata(ancestor)?;
        check_supported(&metadata)?;
        if !metadata.is_dir() {
            return Err(CompareError::InvalidInput("Expected a directory"));
        }
    }
    Ok(())
}

impl DirectorySnapshot {
    fn capture(path: &Path, context: &CompareContext) -> CompareResult<Self> {
        check_directory_chain(path, context)?;
        let before = fs::symlink_metadata(path)?;
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT
            options.custom_flags(0x0200_0000 | 0x0020_0000);
        }
        let handle = options.open(path)?;
        let metadata = handle.metadata()?;
        check_supported(&metadata)?;
        if !metadata.is_dir() || before.modified()? != metadata.modified()? {
            return Err(CompareError::SnapshotChanged);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if before.dev() != metadata.dev() || before.ino() != metadata.ino() {
                return Err(CompareError::SnapshotChanged);
            }
        }
        let identity = identity_from_handle(&handle)?;
        let modified = metadata.modified()?;
        check_directory_chain(path, context)?;
        if fs::symlink_metadata(path)?.modified()? != modified {
            return Err(CompareError::SnapshotChanged);
        }
        Ok(Self { identity, modified })
    }

    fn verify(&self, path: &Path, context: &CompareContext) -> CompareResult<()> {
        if *self != Self::capture(path, context)? {
            return Err(CompareError::SnapshotChanged);
        }
        Ok(())
    }
}

#[derive(Debug)]
enum ObservedEntry {
    File(FileSnapshot),
    Directory(DirectorySnapshot),
}

impl ObservedEntry {
    fn kind(&self) -> FolderEntryKind {
        match self {
            Self::File(_) => FolderEntryKind::File,
            Self::Directory(_) => FolderEntryKind::Directory,
        }
    }

    fn bytes(&self) -> Option<u64> {
        match self {
            Self::File(file) => Some(file.bytes()),
            Self::Directory(_) => None,
        }
    }
}

struct Tree {
    root: PathBuf,
    root_snapshot: DirectorySnapshot,
    entries: BTreeMap<PathBuf, ObservedEntry>,
}

impl Tree {
    fn capture(root: &Path, context: &mut CompareContext) -> CompareResult<Self> {
        context.record_entry()?;
        let root_snapshot = DirectorySnapshot::capture(root, context)?;
        let mut tree = Self {
            root: root.to_path_buf(),
            root_snapshot,
            entries: BTreeMap::new(),
        };
        tree.walk(Path::new(""), 0, context)?;
        Ok(tree)
    }

    fn walk(
        &mut self,
        relative: &Path,
        depth: usize,
        context: &mut CompareContext,
    ) -> CompareResult<()> {
        context.check_cancelled()?;
        let dir = self.root.join(relative);
        check_directory_chain(&dir, context)?;
        for item in fs::read_dir(&dir)? {
            context.check_cancelled()?;
            let item = item?;
            if depth >= MAX_DEPTH {
                return Err(CompareError::LimitExceeded(
                    "Folder comparison depth limit exceeded",
                ));
            }
            let key = relative.join(item.file_name());
            let path = self.root.join(&key);
            validate_path(&path)?;
            check_directory_chain(&dir, context)?;
            let metadata = fs::symlink_metadata(&path)?;
            check_supported(&metadata)?;
            let entry = if metadata.is_dir() {
                context.record_entry()?;
                ObservedEntry::Directory(DirectorySnapshot::capture(&path, context)?)
            } else {
                ObservedEntry::File(FileSnapshot::capture(&path, context)?)
            };
            let is_dir = entry.kind() == FolderEntryKind::Directory;
            if self.entries.insert(key.clone(), entry).is_some() {
                return Err(CompareError::SnapshotChanged);
            }
            if is_dir {
                self.walk(&key, depth + 1, context)?;
            }
        }
        // Detect ordinary directory changes during enumeration.
        if relative.as_os_str().is_empty() {
            self.root_snapshot.verify(&self.root, context)?;
        } else if let Some(ObservedEntry::Directory(snapshot)) = self.entries.get(relative) {
            snapshot.verify(&dir, context)?;
        } else {
            return Err(CompareError::SnapshotChanged);
        }
        Ok(())
    }

    fn verify(&self, context: &CompareContext) -> CompareResult<()> {
        self.root_snapshot.verify(&self.root, context)?;
        for (relative, entry) in &self.entries {
            context.check_cancelled()?;
            match entry {
                ObservedEntry::File(file) => {
                    let parent = file
                        .path()
                        .parent()
                        .ok_or(CompareError::InvalidInput("Missing parent"))?;
                    check_directory_chain(parent, context)?;
                    file.verify(context)?;
                }
                ObservedEntry::Directory(dir) => dir.verify(&self.root.join(relative), context)?,
            }
        }
        self.root_snapshot.verify(&self.root, context)
    }
}

fn compare_entry(
    relative: &Path,
    left: Option<&ObservedEntry>,
    right: Option<&ObservedEntry>,
    context: &mut CompareContext,
) -> CompareResult<FolderEntryComparison> {
    use FolderEntryOutcome as Outcome;
    context.check_cancelled()?;
    let outcome = match (left, right) {
        (Some(ObservedEntry::File(a)), Some(ObservedEntry::File(b))) => {
            for file in [a, b] {
                let parent = file
                    .path()
                    .parent()
                    .ok_or(CompareError::InvalidInput("Missing parent"))?;
                check_directory_chain(parent, context)?;
            }
            // Folder reports only need an outcome. The final tree checks still
            // verify both snapshots even when the lengths prove a difference.
            if a.bytes() != b.bytes() {
                context.record_difference()?;
                Outcome::Different
            } else {
                match compare_snapshots(a.clone(), b.clone(), context)?.outcome {
                    CompareOutcome::MetadataMatchUnverified => Outcome::MetadataMatchUnverified,
                    CompareOutcome::IdenticalContent => Outcome::IdenticalContent,
                    CompareOutcome::Different => Outcome::Different,
                }
            }
        }
        (Some(ObservedEntry::Directory(_)), Some(ObservedEntry::Directory(_))) => {
            Outcome::BothDirectories
        }
        (Some(_), Some(_)) => {
            context.record_difference()?;
            Outcome::TypeMismatch
        }
        (Some(_), None) => {
            context.record_difference()?;
            Outcome::LeftOnly
        }
        (None, Some(_)) => {
            context.record_difference()?;
            Outcome::RightOnly
        }
        (None, None) => return Err(CompareError::InvalidInput("Missing comparison entries")),
    };
    Ok(FolderEntryComparison {
        relative_path: relative.to_path_buf(),
        left_kind: left.map(ObservedEntry::kind),
        right_kind: right.map(ObservedEntry::kind),
        left_bytes: left.and_then(ObservedEntry::bytes),
        right_bytes: right.and_then(ObservedEntry::bytes),
        outcome,
    })
}

/// Compares the union of exact relative paths, including empty directories.
/// Roots count against the shared entry limit but are not output entries.
/// Unsupported entries, IO errors, cancellation and exceeded limits fail the
/// entire operation. No partial result, mutation or synchronization is allowed.
/// This is an observed tree, not an atomic filesystem snapshot.
pub fn compare_folders(
    left: impl AsRef<Path>,
    right: impl AsRef<Path>,
    context: &mut CompareContext,
) -> CompareResult<FolderComparison> {
    let left = Tree::capture(left.as_ref(), context)?;
    let right = Tree::capture(right.as_ref(), context)?;
    let mut entries = Vec::new();
    let mut summary = FolderSummary::default();
    // Merge the two ordered inventories without allocating a third key index.
    let mut a = left.entries.iter().peekable();
    let mut b = right.entries.iter().peekable();
    loop {
        context.check_cancelled()?;
        let entry = match (a.peek(), b.peek()) {
            (Some((ak, _)), Some((bk, _))) if ak == bk => {
                let (key, av) = a.next().expect("peeked left entry");
                let (_, bv) = b.next().expect("peeked right entry");
                compare_entry(key, Some(av), Some(bv), context)?
            }
            (Some((ak, _)), Some((bk, _))) if ak < bk => {
                let (key, av) = a.next().expect("peeked left entry");
                compare_entry(key, Some(av), None, context)?
            }
            (Some(_), None) => {
                let (key, av) = a.next().expect("peeked left entry");
                compare_entry(key, Some(av), None, context)?
            }
            (_, Some(_)) => {
                let (key, bv) = b.next().expect("peeked right entry");
                compare_entry(key, None, Some(bv), context)?
            }
            (None, None) => break,
        };
        summary.record(entry.outcome);
        entries.push(entry);
    }
    left.verify(context)?;
    right.verify(context)?;
    context.check_cancelled()?;
    Ok(FolderComparison {
        left_root: left.root,
        right_root: right.root,
        mode: context.options().mode,
        entries,
        summary,
    })
}

/// Filtering and ordering of a completed, read-only comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FolderSort {
    #[default]
    PathAscending,
    PathDescending,
    LeftSizeDescending,
    RightSizeDescending,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderPage<'a> {
    pub total_matches: usize,
    pub offset: usize,
    pub entries: Vec<&'a FolderEntryComparison>,
}

impl FolderComparison {
    /// Filters by outcome and optional relative path prefix (whole components).
    /// Stable ordering uses exact paths as tie-breakers. Summary is unchanged.
    pub fn page(
        &self,
        outcome: Option<FolderEntryOutcome>,
        prefix: Option<&Path>,
        sort: FolderSort,
        offset: usize,
        limit: usize,
    ) -> CompareResult<FolderPage<'_>> {
        if !(1..=1000).contains(&limit) {
            return Err(CompareError::InvalidInput("Invalid folder page limit"));
        }
        if let Some(prefix) = prefix
            && prefix
                .components()
                .any(|part| !matches!(part, std::path::Component::Normal(_)))
        {
            return Err(CompareError::InvalidInput("Invalid relative folder prefix"));
        }
        // The normal BTreeMap traversal already emits exact path order.
        // Public reports can be rearranged, so check before using that order.
        if matches!(sort, FolderSort::PathAscending | FolderSort::PathDescending)
            && self
                .entries
                .is_sorted_by(|a, b| a.relative_path <= b.relative_path)
        {
            let mut total_matches = 0;
            let mut entries = Vec::new();
            let mut ordered = self.entries.iter();
            let descending = sort == FolderSort::PathDescending;
            while let Some(entry) = if descending {
                ordered.next_back()
            } else {
                ordered.next()
            } {
                if outcome.is_none_or(|value| entry.outcome == value)
                    && prefix.is_none_or(|path| entry.relative_path.starts_with(path))
                {
                    if total_matches >= offset && entries.len() < limit {
                        entries.push(entry);
                    }
                    total_matches += 1;
                }
            }
            return Ok(FolderPage {
                total_matches,
                offset,
                entries,
            });
        }
        let mut matches: Vec<_> = self
            .entries
            .iter()
            .filter(|entry| {
                outcome.is_none_or(|value| entry.outcome == value)
                    && prefix.is_none_or(|path| entry.relative_path.starts_with(path))
            })
            .collect();
        matches.sort_unstable_by(|a, b| {
            let path_order = a.relative_path.cmp(&b.relative_path);
            match sort {
                FolderSort::PathAscending => path_order,
                FolderSort::PathDescending => path_order.reverse(),
                FolderSort::LeftSizeDescending => b.left_bytes.cmp(&a.left_bytes).then(path_order),
                FolderSort::RightSizeDescending => {
                    b.right_bytes.cmp(&a.right_bytes).then(path_order)
                }
            }
        });
        let total_matches = matches.len();
        let entries = matches.into_iter().skip(offset).take(limit).collect();
        Ok(FolderPage {
            total_matches,
            offset,
            entries,
        })
    }
}

mod multi;
pub use multi::{
    MultiCandidate, MultiConflictPolicy, MultiEntryKind, MultiMergeEntry, MultiMergeOptions,
    MultiMergePreview, MultiMergeSummary, MultiProposal, preview_multi_merge,
};

mod sync;
pub use sync::{
    SyncAction, SyncBaseline, SyncChange, SyncConflict, SyncEntry, SyncMode, SyncOptions,
    SyncPreview, SyncSide, SyncState, SyncSummary, capture_sync_baseline, preview_folder_sync,
};

mod plan;
pub use plan::{
    ApprovedMergePlan, MergePlanDraft, PlannedMergeOperation, prepare_multi_plan,
    prepare_sync_plan, prepare_text_plan,
};

pub use plan::{MergeCheckpoint, prepare_merge_checkpoint, prepare_multi_volume_checkpoint};

pub use plan::{MergeExecution, execute_merge_checkpoint};

pub use plan::execute_merge_checkpoint_preserving_originals;

mod state_io;
pub use plan::{RecoveryReport, RecoveryStatus, inspect_merge_checkpoint};
pub use sync::{load_sync_baseline, save_sync_baseline};

pub use plan::{
    OriginalRecoveryOutcome, restore_original_preserving_replacement, restore_retained_original,
};
