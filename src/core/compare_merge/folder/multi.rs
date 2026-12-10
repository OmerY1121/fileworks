//! Read-only union preview. A preview is not authorization to write or discard files.
use super::{FolderEntryKind, ObservedEntry, Tree, check_directory_chain};
use crate::core::compare_merge::{
    CompareContext, CompareError, CompareMode, CompareResult, FileSnapshot,
};
use crate::core::identity::FileFingerprint;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

const MAX_SOURCES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MultiConflictPolicy {
    #[default]
    Manual,
    /// Explicit opt-in: lowest source index wins file-content conflicts only.
    PreferFirstSource,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MultiMergeOptions {
    pub policy: MultiConflictPolicy,
    /// Explicit per-path source indices override priority. Only valid for file conflicts.
    pub choices: BTreeMap<PathBuf, usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum MultiEntryKind {
    UniqueFile,
    IdenticalFiles,
    ContentConflict,
    Directory,
    TypeConflict,
    UnverifiedFiles,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct MultiCandidate {
    pub source_index: usize,
    pub kind: FolderEntryKind,
    pub file: Option<FileSnapshot>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum MultiProposal {
    CreateDirectory,
    CopyFile {
        source_index: usize,
        fingerprint: FileFingerprint,
    },
    Unresolved,
    BlockedByAncestor,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct MultiMergeEntry {
    pub relative_path: PathBuf,
    pub candidates: Vec<MultiCandidate>,
    pub kind: MultiEntryKind,
    pub proposal: MultiProposal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub struct MultiMergeSummary {
    pub proposed_files: usize,
    pub proposed_directories: usize,
    pub proposed_bytes: u64,
    pub unresolved: usize,
    pub blocked: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct MultiMergePreview {
    pub sources: Vec<PathBuf>,
    pub entries: Vec<MultiMergeEntry>,
    pub summary: MultiMergeSummary,
}

impl MultiMergePreview {
    /// No unresolved source conflicts. This does NOT validate a destination or authorize writes.
    pub fn source_conflicts_resolved(&self) -> bool {
        self.summary.unresolved == 0 && self.summary.blocked == 0
    }
}

// Conservative cross-platform check, not an authoritative NTFS name comparison.
// Actual destination validation (including filesystem-specific aliases) is required before execution.
pub(super) fn portable_key(path: &Path) -> CompareResult<String> {
    let mut key = String::new();
    for component in path.components() {
        let std::path::Component::Normal(name) = component else {
            return Err(CompareError::InvalidInput("Invalid relative merge path"));
        };
        let name = name
            .to_str()
            .ok_or(CompareError::InvalidInput("Non-Unicode merge path"))?;
        if name.ends_with('.')
            || name.ends_with(' ')
            || name
                .chars()
                .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
        {
            return Err(CompareError::InvalidInput("Non-portable merge path"));
        }
        let upper = name.to_uppercase();
        let stem = upper.split('.').next().unwrap_or("").trim_end_matches(' ');
        if matches!(stem, "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
            || ["COM", "LPT"].iter().any(|prefix| {
                stem.strip_prefix(*prefix).is_some_and(|suffix| {
                    matches!(
                        suffix,
                        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                    )
                })
            })
        {
            return Err(CompareError::InvalidInput("Reserved Windows merge name"));
        }
        key.push('/');
        key.push_str(&upper);
    }
    if key.is_empty() {
        return Err(CompareError::InvalidInput("Empty merge path"));
    }
    Ok(key)
}

fn fingerprint(
    file: &FileSnapshot,
    context: &mut CompareContext,
) -> CompareResult<FileFingerprint> {
    check_directory_chain(
        file.path()
            .parent()
            .ok_or(CompareError::InvalidInput("Missing parent"))?,
        context,
    )?;
    file.fingerprint(context)
}

/// Inventories 2–32 distinct, non-overlapping source trees once. No target is touched.
/// All input files selected for a proposed copy receive a BLAKE3 fingerprint.
/// Unresolved file conflicts, type conflicts and descendants of type conflicts are retained.
/// Scan errors, unsafe names and limit failures abort the whole preview.
pub fn preview_multi_merge(
    sources: &[PathBuf],
    options: &MultiMergeOptions,
    context: &mut CompareContext,
) -> CompareResult<MultiMergePreview> {
    context.check_cancelled()?;
    if !(2..=MAX_SOURCES).contains(&sources.len()) || context.options().mode != CompareMode::Content
    {
        return Err(CompareError::InvalidInput(
            "Multi-source merge requires 2–32 sources and content mode",
        ));
    }
    if options.choices.len() > context.options().limits.max_differences() {
        return Err(CompareError::LimitExceeded("Too many merge choices"));
    }
    for (i, root) in sources.iter().enumerate() {
        for other in &sources[..i] {
            if root.starts_with(other) || other.starts_with(root) {
                return Err(CompareError::InvalidInput("Overlapping merge sources"));
            }
        }
    }
    let mut trees = Vec::with_capacity(sources.len());
    let mut roots = HashSet::new();
    for source in sources {
        let tree = Tree::capture(source, context)?;
        if !roots.insert(tree.root_snapshot.identity.clone()) {
            return Err(CompareError::InvalidInput(
                "Duplicate merge source identity",
            ));
        }
        trees.push(tree);
    }
    let mut grouped: BTreeMap<&Path, Vec<(usize, &ObservedEntry)>> = BTreeMap::new();
    for (i, tree) in trees.iter().enumerate() {
        for (path, entry) in &tree.entries {
            context.check_cancelled()?;
            if let ObservedEntry::Directory(dir) = entry
                && roots.contains(&dir.identity)
            {
                return Err(CompareError::InvalidInput("Nested merge source identity"));
            }
            grouped.entry(path.as_path()).or_default().push((i, entry));
        }
    }
    let mut aliases = BTreeMap::new();
    for &path in grouped.keys() {
        context.check_cancelled()?;
        if aliases.insert(portable_key(path)?, path).is_some() {
            return Err(CompareError::InvalidInput(
                "Case-alias collision in merge sources",
            ));
        }
    }
    drop(aliases);
    let mut used_choices = 0;
    let mut blockers = BTreeSet::new();
    let mut entries = Vec::with_capacity(grouped.len());
    let mut summary = MultiMergeSummary::default();
    for (path, group) in grouped {
        context.check_cancelled()?;
        let candidates = group
            .iter()
            .map(|(index, entry)| MultiCandidate {
                source_index: *index,
                kind: entry.kind(),
                file: match entry {
                    ObservedEntry::File(file) => Some(file.clone()),
                    _ => None,
                },
            })
            .collect::<Vec<_>>();
        let has_file = candidates.iter().any(|c| c.file.is_some());
        let has_dir = candidates.iter().any(|c| c.file.is_none());
        let blocked = path.ancestors().skip(1).any(|p| blockers.contains(p));
        let choice = options.choices.get(path).copied();
        let mut hashes = BTreeMap::new();
        let kind = if has_file && has_dir {
            blockers.insert(path.to_path_buf());
            MultiEntryKind::TypeConflict
        } else if has_dir {
            MultiEntryKind::Directory
        } else if candidates.len() == 1 {
            MultiEntryKind::UniqueFile
        } else {
            let first = candidates[0].file.as_ref().expect("file candidate").bytes();
            if blocked {
                MultiEntryKind::UnverifiedFiles
            } else if candidates
                .iter()
                .any(|c| c.file.as_ref().expect("file candidate").bytes() != first)
            {
                MultiEntryKind::ContentConflict
            } else {
                // Same size is only a filter; content equality requires hashing each candidate.
                for c in &candidates {
                    hashes.insert(
                        c.source_index,
                        fingerprint(c.file.as_ref().expect("file candidate"), context)?,
                    );
                }
                let first_hash = &hashes[&candidates[0].source_index].hash;
                if hashes.values().all(|f| &f.hash == first_hash) {
                    MultiEntryKind::IdenticalFiles
                } else {
                    MultiEntryKind::ContentConflict
                }
            }
        };
        if matches!(
            kind,
            MultiEntryKind::ContentConflict | MultiEntryKind::TypeConflict
        ) {
            context.record_difference()?;
        }
        if choice.is_some() {
            if blocked
                || kind != MultiEntryKind::ContentConflict
                || !candidates.iter().any(|c| Some(c.source_index) == choice)
            {
                return Err(CompareError::InvalidInput("Invalid merge conflict choice"));
            }
            used_choices += 1;
        }
        let proposal = if blocked {
            summary.blocked += 1;
            MultiProposal::BlockedByAncestor
        } else {
            match kind {
                MultiEntryKind::Directory => {
                    summary.proposed_directories += 1;
                    MultiProposal::CreateDirectory
                }
                MultiEntryKind::TypeConflict => {
                    summary.unresolved += 1;
                    MultiProposal::Unresolved
                }
                _ => {
                    let selected = if kind != MultiEntryKind::ContentConflict
                        || options.policy == MultiConflictPolicy::PreferFirstSource
                    {
                        Some(choice.unwrap_or(candidates[0].source_index))
                    } else {
                        choice
                    };
                    if let Some(source_index) = selected {
                        let file = candidates
                            .iter()
                            .find(|c| c.source_index == source_index)
                            .and_then(|c| c.file.as_ref())
                            .ok_or(CompareError::InvalidInput("Missing selected merge file"))?;
                        let fingerprint = match hashes.remove(&source_index) {
                            Some(hash) => hash,
                            None => fingerprint(file, context)?,
                        };
                        summary.proposed_files += 1;
                        summary.proposed_bytes =
                            summary
                                .proposed_bytes
                                .checked_add(file.bytes())
                                .ok_or(CompareError::LimitExceeded("Merge byte total overflow"))?;
                        MultiProposal::CopyFile {
                            source_index,
                            fingerprint,
                        }
                    } else {
                        summary.unresolved += 1;
                        MultiProposal::Unresolved
                    }
                }
            }
        };
        entries.push(MultiMergeEntry {
            relative_path: path.to_path_buf(),
            candidates,
            kind,
            proposal,
        });
    }
    if used_choices != options.choices.len() {
        return Err(CompareError::InvalidInput("Unknown merge choice path"));
    }
    for tree in &trees {
        tree.verify(context)?;
    }
    context.check_cancelled()?;
    Ok(MultiMergePreview {
        sources: sources.to_vec(),
        entries,
        summary,
    })
}
