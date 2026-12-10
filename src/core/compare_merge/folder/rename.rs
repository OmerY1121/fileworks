//! Candidate detection only. Identical bytes or identity do not prove rename history.
use super::{ObservedEntry, Tree, check_directory_chain};
use crate::core::compare_merge::{
    CompareContext, CompareError, CompareMode, CompareResult, FileSnapshot,
};
use crate::core::identity::FileIdentity;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum RenameEvidence {
    SameFileIdentity,
    SameBlake3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum RenameKind {
    Rename,
    Move,
    MoveAndRename,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct RenameMatch {
    pub left_path: PathBuf,
    pub right_path: PathBuf,
    pub evidence: RenameEvidence,
    pub kind: RenameKind,
}

/// A group, not a Cartesian product of possible pairs. Visible identity aliases
/// are flagged even if just one unmatched path exists on either side.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct RenameAmbiguity {
    pub left_paths: Vec<PathBuf>,
    pub right_paths: Vec<PathBuf>,
    pub evidence: RenameEvidence,
    pub has_visible_aliases: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
pub struct RenameReport {
    pub matches: Vec<RenameMatch>,
    pub ambiguous: Vec<RenameAmbiguity>,
    pub unmatched_left: Vec<PathBuf>,
    pub unmatched_right: Vec<PathBuf>,
}

struct Candidate<'a> {
    path: &'a Path,
    snapshot: &'a FileSnapshot,
    has_alias: bool,
    handled: bool,
}

#[derive(Default)]
struct Group {
    left: Vec<usize>,
    right: Vec<usize>,
}

fn candidates<'a>(
    tree: &'a Tree,
    other: &Tree,
    context: &CompareContext,
) -> CompareResult<Vec<Candidate<'a>>> {
    let mut counts: HashMap<&FileIdentity, usize> = HashMap::new();
    for entry in tree.entries.values() {
        context.check_cancelled()?;
        if let ObservedEntry::File(file) = entry {
            *counts.entry(file.identity()).or_default() += 1;
        }
    }
    let mut other_retained = HashSet::new();
    for (path, entry) in &other.entries {
        context.check_cancelled()?;
        if let ObservedEntry::File(file) = entry
            && tree.entries.contains_key(path)
        {
            other_retained.insert(file.identity());
        }
    }
    let mut result = Vec::new();
    for (path, entry) in &tree.entries {
        context.check_cancelled()?;
        if let ObservedEntry::File(file) = entry {
            // Existing paths, including type conflicts, are not rename candidates.
            if !other.entries.contains_key(path) {
                result.push(Candidate {
                    path,
                    snapshot: file,
                    has_alias: counts.get(file.identity()).copied().unwrap_or(0) > 1
                        || other_retained.contains(file.identity()),
                    handled: false,
                });
            }
        }
    }
    Ok(result)
}

fn kind(left: &Path, right: &Path) -> RenameKind {
    if left.parent() == right.parent() {
        RenameKind::Rename
    } else if left.file_name() == right.file_name() {
        RenameKind::Move
    } else {
        RenameKind::MoveAndRename
    }
}

fn emit_group(
    group: Group,
    left: &mut [Candidate<'_>],
    right: &mut [Candidate<'_>],
    evidence: RenameEvidence,
    report: &mut RenameReport,
    context: &mut CompareContext,
) -> CompareResult<()> {
    if group.left.is_empty() || group.right.is_empty() {
        return Ok(());
    }
    let mut aliases = false;
    for &index in &group.left {
        context.record_difference()?;
        left[index].handled = true;
        aliases |= left[index].has_alias;
    }
    for &index in &group.right {
        context.record_difference()?;
        right[index].handled = true;
        aliases |= right[index].has_alias;
    }
    if group.left.len() == 1 && group.right.len() == 1 && !aliases {
        let a = left[group.left[0]].path;
        let b = right[group.right[0]].path;
        report.matches.push(RenameMatch {
            left_path: a.to_path_buf(),
            right_path: b.to_path_buf(),
            evidence,
            kind: kind(a, b),
        });
    } else {
        report.ambiguous.push(RenameAmbiguity {
            left_paths: group
                .left
                .iter()
                .map(|&i| left[i].path.to_path_buf())
                .collect(),
            right_paths: group
                .right
                .iter()
                .map(|&i| right[i].path.to_path_buf())
                .collect(),
            evidence,
            has_visible_aliases: aliases,
        });
    }
    Ok(())
}

fn hash_candidate(
    candidate: &Candidate<'_>,
    context: &mut CompareContext,
) -> CompareResult<String> {
    let file = candidate.snapshot;
    let parent = file
        .path()
        .parent()
        .ok_or(CompareError::InvalidInput("Missing parent"))?;
    check_directory_chain(parent, context)?;
    Ok(file.fingerprint(context)?.hash)
}

/// Detect possible renames between complete, freshly observed directory trees.
/// Exact relative paths take precedence. Identity is stronger evidence than a
/// hash, but neither proves historical moves. Metadata mode never reads payloads.
/// In content mode only unmatched files with a matching size are hashed, once
/// per candidate path. No writes, fuzzy matches or automatic conflict resolution.
/// Errors and cancellation discard the report rather than return partial matches.
pub fn detect_renames(
    left_root: impl AsRef<Path>,
    right_root: impl AsRef<Path>,
    context: &mut CompareContext,
) -> CompareResult<RenameReport> {
    let left_tree = Tree::capture(left_root.as_ref(), context)?;
    let right_tree = Tree::capture(right_root.as_ref(), context)?;
    let mut left = candidates(&left_tree, &right_tree, context)?;
    let mut right = candidates(&right_tree, &left_tree, context)?;
    let mut report = RenameReport::default();

    let mut identities: HashMap<FileIdentity, Group> = HashMap::new();
    for (i, entry) in left.iter().enumerate() {
        context.check_cancelled()?;
        identities
            .entry(entry.snapshot.identity().clone())
            .or_default()
            .left
            .push(i);
    }
    for (i, entry) in right.iter().enumerate() {
        context.check_cancelled()?;
        if let Some(group) = identities.get_mut(entry.snapshot.identity()) {
            group.right.push(i);
        }
    }
    for group in identities.into_values() {
        context.check_cancelled()?;
        emit_group(
            group,
            &mut left,
            &mut right,
            RenameEvidence::SameFileIdentity,
            &mut report,
            context,
        )?;
    }

    if context.options().mode == CompareMode::Content {
        let mut sizes: BTreeMap<u64, Group> = BTreeMap::new();
        for (i, entry) in left.iter().enumerate() {
            context.check_cancelled()?;
            if !entry.handled {
                sizes
                    .entry(entry.snapshot.bytes())
                    .or_default()
                    .left
                    .push(i);
            }
        }
        for (i, entry) in right.iter().enumerate() {
            context.check_cancelled()?;
            if !entry.handled
                && let Some(group) = sizes.get_mut(&entry.snapshot.bytes())
            {
                group.right.push(i);
            }
        }
        for group in sizes.into_values() {
            context.check_cancelled()?;
            if group.right.is_empty() {
                continue;
            }
            let mut hashes: BTreeMap<String, Group> = BTreeMap::new();
            for i in group.left {
                let hash = hash_candidate(&left[i], context)?;
                hashes.entry(hash).or_default().left.push(i);
            }
            for i in group.right {
                let hash = hash_candidate(&right[i], context)?;
                if let Some(matches) = hashes.get_mut(&hash) {
                    matches.right.push(i);
                }
            }
            for matches in hashes.into_values() {
                context.check_cancelled()?;
                emit_group(
                    matches,
                    &mut left,
                    &mut right,
                    RenameEvidence::SameBlake3,
                    &mut report,
                    context,
                )?;
            }
        }
    }
    for (entries, output) in [
        (&left, &mut report.unmatched_left),
        (&right, &mut report.unmatched_right),
    ] {
        for entry in entries {
            context.check_cancelled()?;
            if !entry.handled {
                context.record_difference()?;
                output.push(entry.path.to_path_buf());
            }
        }
    }
    report.matches.sort_unstable_by(|a, b| {
        a.left_path
            .cmp(&b.left_path)
            .then(a.right_path.cmp(&b.right_path))
    });
    report.ambiguous.sort_unstable_by(|a, b| {
        a.left_paths
            .cmp(&b.left_paths)
            .then(a.right_paths.cmp(&b.right_paths))
    });
    left_tree.verify(context)?;
    right_tree.verify(context)?;
    context.check_cancelled()?;
    Ok(report)
}
