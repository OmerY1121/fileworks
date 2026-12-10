//! Read-only synchronization planning. A preview is never permission to write.
use super::multi::portable_key;
use super::{DirectorySnapshot, ObservedEntry, Tree, check_directory_chain};
use crate::core::compare_merge::{CompareContext, CompareError, CompareMode, CompareResult};
use crate::core::identity::{FileFingerprint, FileIdentity};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum SyncSide {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub enum SyncMode {
    /// Copy left to right, retain right-only entries; never delete in this mode.
    #[default]
    LeftToRight,
    /// Compare against a previously verified common state, if provided.
    Bidirectional,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub struct SyncOptions {
    pub mode: SyncMode,
    /// Only propagate a file deletion if the other side still equals the baseline.
    /// No directory deletion or one-way deletion is ever proposed.
    pub propagate_file_deletions: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum SyncState {
    Directory(FileIdentity),
    File(FileFingerprint),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Content {
    Directory,
    File { bytes: u64, hash: String },
}

impl SyncState {
    fn content(&self) -> Content {
        match self {
            Self::Directory(_) => Content::Directory,
            Self::File(f) => Content::File {
                bytes: f.bytes,
                hash: f.hash.clone(),
            },
        }
    }
    fn is_dir(&self) -> bool {
        matches!(self, Self::Directory(_))
    }
}

/// In-memory, verified common baseline, bound to both root identities and paths.
/// No baseline is created from an unresolved or unexecuted plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncBaseline {
    roots: [PathBuf; 2],
    identities: [FileIdentity; 2],
    entries: BTreeMap<PathBuf, Content>,
}
impl SyncBaseline {
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum SyncChange {
    Unknown,
    Unchanged,
    Added,
    Modified,
    Deleted,
    TypeChanged,
    Absent,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum SyncConflict {
    DifferentWithoutBaseline,
    BothChanged,
    DeleteVsChange,
    DeletionDisabled,
    DirectoryDeletion,
    TypeMismatch,
    BlockedByAncestor,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum SyncAction {
    NoChange,
    RetainRight,
    CreateDirectory { target: SyncSide },
    CopyFile { source: SyncSide, replace: bool },
    DeleteFile { target: SyncSide },
    Conflict(SyncConflict),
}
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SyncEntry {
    pub relative_path: PathBuf,
    pub left: Option<SyncState>,
    pub right: Option<SyncState>,
    pub left_change: SyncChange,
    pub right_change: SyncChange,
    pub action: SyncAction,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct SyncSummary {
    pub unchanged: usize,
    pub retained: usize,
    pub directories: usize,
    pub copies: usize,
    pub replacements: usize,
    pub deletions: usize,
    pub conflicts: usize,
    pub copy_bytes: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SyncPreview {
    pub roots: [PathBuf; 2],
    pub root_identities: [FileIdentity; 2],
    pub options: SyncOptions,
    pub entries: Vec<SyncEntry>,
    pub summary: SyncSummary,
}
impl SyncPreview {
    /// Conflict-free does not mean approved or safe to execute without revalidation.
    pub fn conflicts_resolved(&self) -> bool {
        self.summary.conflicts == 0
    }
}

fn capture_pair(left: &Path, right: &Path, ctx: &mut CompareContext) -> CompareResult<[Tree; 2]> {
    ctx.check_cancelled()?;
    if ctx.options().mode != CompareMode::Content
        || left.starts_with(right)
        || right.starts_with(left)
    {
        return Err(CompareError::InvalidInput(
            "Sync requires content mode and separate roots",
        ));
    }
    // Validate the original paths before resolving them: canonicalization must
    // not silently accept a link or reparse point. Use canonical paths for both
    // previews and persistent baselines, including ordinary Windows drive paths.
    let observed = [
        DirectorySnapshot::capture(left, ctx)?,
        DirectorySnapshot::capture(right, ctx)?,
    ];
    let canonical = [left.canonicalize()?, right.canonicalize()?];
    if canonical[0].starts_with(&canonical[1]) || canonical[1].starts_with(&canonical[0]) {
        return Err(CompareError::InvalidInput("Overlapping sync roots"));
    }
    let trees = [
        Tree::capture(&canonical[0], ctx)?,
        Tree::capture(&canonical[1], ctx)?,
    ];
    for ((tree, snapshot), original) in trees.iter().zip(&observed).zip([left, right]) {
        if tree.root_snapshot != *snapshot {
            return Err(CompareError::SnapshotChanged);
        }
        snapshot.verify(original, ctx)?;
    }
    // Reject aliased directories and hard-linked files conservatively, including
    // links across roots. A future executor must independently revalidate these.
    let mut identities = HashSet::new();
    for tree in &trees {
        if !identities.insert(tree.root_snapshot.identity.clone()) {
            return Err(CompareError::InvalidInput("Aliased sync roots"));
        }
        for entry in tree.entries.values() {
            ctx.check_cancelled()?;
            let identity = match entry {
                ObservedEntry::Directory(dir) => &dir.identity,
                ObservedEntry::File(file) => file.identity(),
            };
            if !identities.insert(identity.clone()) {
                return Err(CompareError::InvalidInput("Aliased sync entries"));
            }
        }
    }
    Ok(trees)
}
fn states(tree: &Tree, ctx: &mut CompareContext) -> CompareResult<BTreeMap<PathBuf, SyncState>> {
    let mut states = BTreeMap::new();
    for (path, entry) in &tree.entries {
        ctx.check_cancelled()?;
        let state = match entry {
            ObservedEntry::Directory(dir) => SyncState::Directory(dir.identity.clone()),
            ObservedEntry::File(file) => {
                check_directory_chain(
                    file.path()
                        .parent()
                        .ok_or(CompareError::InvalidInput("Missing parent"))?,
                    ctx,
                )?;
                SyncState::File(file.fingerprint(ctx)?)
            }
        };
        states.insert(path.clone(), state);
    }
    Ok(states)
}
fn validate_paths<'a>(
    paths: impl Iterator<Item = &'a PathBuf>,
    ctx: &CompareContext,
) -> CompareResult<()> {
    let mut aliases = HashSet::new();
    for path in paths {
        ctx.check_cancelled()?;
        if !aliases.insert(portable_key(path)?) {
            return Err(CompareError::InvalidInput(
                "Case-alias collision in sync paths",
            ));
        }
    }
    Ok(())
}
fn roots(trees: &[Tree; 2]) -> [PathBuf; 2] {
    [trees[0].root.clone(), trees[1].root.clone()]
}
fn root_ids(trees: &[Tree; 2]) -> [FileIdentity; 2] {
    [
        trees[0].root_snapshot.identity.clone(),
        trees[1].root_snapshot.identity.clone(),
    ]
}

/// Capture a common baseline only when both trees have identical paths, kinds and bytes.
pub fn capture_sync_baseline(
    left: impl AsRef<Path>,
    right: impl AsRef<Path>,
    ctx: &mut CompareContext,
) -> CompareResult<SyncBaseline> {
    let trees = capture_pair(left.as_ref(), right.as_ref(), ctx)?;
    validate_paths(trees[0].entries.keys(), ctx)?;
    if trees[0].entries.len() != trees[1].entries.len()
        || !trees[0].entries.keys().eq(trees[1].entries.keys())
    {
        return Err(CompareError::InvalidInput(
            "Sync baseline requires identical trees",
        ));
    }
    let left = states(&trees[0], ctx)?;
    let right = states(&trees[1], ctx)?;
    let mut entries = BTreeMap::new();
    for (path, state) in left {
        ctx.check_cancelled()?;
        let content = state.content();
        if right.get(&path).map(SyncState::content).as_ref() != Some(&content) {
            return Err(CompareError::InvalidInput(
                "Sync baseline requires identical content",
            ));
        }
        entries.insert(path, content);
    }
    for tree in &trees {
        tree.verify(ctx)?;
    }
    Ok(SyncBaseline {
        roots: roots(&trees),
        identities: root_ids(&trees),
        entries,
    })
}

fn classify(current: Option<&Content>, base: Option<&Content>, known: bool) -> SyncChange {
    use SyncChange::*;
    if !known {
        return Unknown;
    }
    match (current, base) {
        (None, None) => Absent,
        (None, Some(_)) => Deleted,
        (Some(_), None) => Added,
        (Some(a), Some(b)) if a == b => Unchanged,
        (Some(Content::Directory), Some(Content::File { .. }))
        | (Some(Content::File { .. }), Some(Content::Directory)) => TypeChanged,
        _ => Modified,
    }
}
fn copy(source: SyncSide, from: &SyncState, to: Option<&SyncState>) -> SyncAction {
    if from.is_dir() {
        SyncAction::CreateDirectory {
            target: if source == SyncSide::Left {
                SyncSide::Right
            } else {
                SyncSide::Left
            },
        }
    } else {
        SyncAction::CopyFile {
            source,
            replace: to.is_some(),
        }
    }
}
fn decide(
    left: Option<&SyncState>,
    right: Option<&SyncState>,
    lc: Option<&Content>,
    rc: Option<&Content>,
    base: Option<&Content>,
    known: bool,
    options: SyncOptions,
) -> SyncAction {
    use SyncAction::*;
    use SyncConflict as C;
    use SyncSide::*;
    if lc == rc {
        return NoChange;
    }
    if let (Some(l), Some(r)) = (left, right)
        && l.is_dir() != r.is_dir()
    {
        return Conflict(C::TypeMismatch);
    }
    if options.mode == SyncMode::LeftToRight {
        return match left {
            Some(l) => copy(Left, l, right),
            None => RetainRight,
        };
    }
    if !known || base.is_none() {
        return match (left, right) {
            (Some(l), None) => copy(Left, l, None),
            (None, Some(r)) => copy(Right, r, None),
            _ => Conflict(if known {
                C::BothChanged
            } else {
                C::DifferentWithoutBaseline
            }),
        };
    }
    // Directory deletion (or replacing a previously deleted directory) is never
    // propagated; its descendants must not be recreated or deleted implicitly.
    if (left.is_none() || right.is_none())
        && (matches!(base, Some(Content::Directory))
            || left.is_some_and(SyncState::is_dir)
            || right.is_some_and(SyncState::is_dir))
    {
        return Conflict(C::DirectoryDeletion);
    }
    match (lc == base, rc == base) {
        (true, false) => match right {
            Some(r) => copy(Right, r, left),
            None if options.propagate_file_deletions => DeleteFile { target: Left },
            None => Conflict(C::DeletionDisabled),
        },
        (false, true) => match left {
            Some(l) => copy(Left, l, right),
            None if options.propagate_file_deletions => DeleteFile { target: Right },
            None => Conflict(C::DeletionDisabled),
        },
        _ => Conflict(if left.is_none() || right.is_none() {
            C::DeleteVsChange
        } else {
            C::BothChanged
        }),
    }
}

/// No mutation. Scan, fingerprint and verification failures abort the whole preview.
/// Roots are not atomic snapshots; execution must revalidate every precondition.
pub fn preview_folder_sync(
    left: impl AsRef<Path>,
    right: impl AsRef<Path>,
    baseline: Option<&SyncBaseline>,
    options: SyncOptions,
    ctx: &mut CompareContext,
) -> CompareResult<SyncPreview> {
    if options.mode == SyncMode::LeftToRight
        && (baseline.is_some() || options.propagate_file_deletions)
    {
        return Err(CompareError::InvalidInput(
            "One-way sync cannot use a baseline or propagate deletions",
        ));
    }
    if options.propagate_file_deletions && baseline.is_none() {
        return Err(CompareError::InvalidInput(
            "Deletion propagation requires a baseline",
        ));
    }
    let trees = capture_pair(left.as_ref(), right.as_ref(), ctx)?;
    let roots = roots(&trees);
    let root_identities = root_ids(&trees);
    if let Some(b) = baseline
        && (b.roots != roots || b.identities != root_identities)
    {
        return Err(CompareError::InvalidInput(
            "Sync baseline belongs to different roots",
        ));
    }
    let mut paths = BTreeSet::new();
    for path in trees
        .iter()
        .flat_map(|t| t.entries.keys())
        .chain(baseline.into_iter().flat_map(|b| b.entries.keys()))
    {
        ctx.check_cancelled()?;
        paths.insert(path.clone());
        if paths.len() > ctx.options().limits.max_entries() {
            return Err(CompareError::LimitExceeded(
                "Sync union entry limit exceeded",
            ));
        }
    }
    validate_paths(paths.iter(), ctx)?;
    let mut left = states(&trees[0], ctx)?;
    let mut right = states(&trees[1], ctx)?;
    let mut blockers = BTreeSet::new();
    let mut entries = Vec::with_capacity(paths.len());
    let mut summary = SyncSummary::default();
    for path in paths {
        ctx.check_cancelled()?;
        let l = left.remove(&path);
        let r = right.remove(&path);
        let base = baseline.and_then(|b| b.entries.get(&path));
        let lc = l.as_ref().map(SyncState::content);
        let rc = r.as_ref().map(SyncState::content);
        let left_change = classify(lc.as_ref(), base, baseline.is_some());
        let right_change = classify(rc.as_ref(), base, baseline.is_some());
        let action = if path.ancestors().skip(1).any(|p| blockers.contains(p)) {
            SyncAction::Conflict(SyncConflict::BlockedByAncestor)
        } else {
            decide(
                l.as_ref(),
                r.as_ref(),
                lc.as_ref(),
                rc.as_ref(),
                base,
                baseline.is_some(),
                options,
            )
        };
        if matches!(action, SyncAction::Conflict(_))
            && (l.as_ref().is_some_and(SyncState::is_dir)
                || r.as_ref().is_some_and(SyncState::is_dir)
                || matches!(base, Some(Content::Directory)))
        {
            blockers.insert(path.clone());
        }
        if action != SyncAction::NoChange {
            ctx.record_difference()?;
        }
        match action {
            SyncAction::NoChange => summary.unchanged += 1,
            SyncAction::RetainRight => summary.retained += 1,
            SyncAction::CreateDirectory { .. } => summary.directories += 1,
            SyncAction::CopyFile { source, replace } => {
                let selected = if source == SyncSide::Left { &l } else { &r };
                let Some(SyncState::File(f)) = selected else {
                    return Err(CompareError::InvalidInput("Missing copy source"));
                };
                summary.copies += 1;
                if replace {
                    summary.replacements += 1;
                }
                summary.copy_bytes = summary
                    .copy_bytes
                    .checked_add(f.bytes)
                    .ok_or(CompareError::LimitExceeded("Sync byte count overflow"))?;
            }
            SyncAction::DeleteFile { .. } => summary.deletions += 1,
            SyncAction::Conflict(_) => summary.conflicts += 1,
        }
        entries.push(SyncEntry {
            relative_path: path,
            left: l,
            right: r,
            left_change,
            right_change,
            action,
        });
    }
    for tree in &trees {
        tree.verify(ctx)?;
    }
    Ok(SyncPreview {
        roots,
        root_identities,
        options,
        entries,
        summary,
    })
}

mod persistence;
pub use persistence::{load_sync_baseline, save_sync_baseline};

impl SyncBaseline {
    /// Root paths bound to this verified common baseline.
    pub fn root_paths(&self) -> &[PathBuf; 2] {
        &self.roots
    }
}
