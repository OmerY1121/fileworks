use super::{AdvancedDuplicateReport, DuplicateCopy, ExactDuplicateGroup};
use std::collections::{BTreeSet, HashSet};
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::time::SystemTime;

const MAX_PAGE_SIZE: usize = 1000;

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

#[derive(Debug, Clone, Default)]
pub struct DuplicateFilter {
    pub min_bytes: Option<u64>,
    pub max_bytes: Option<u64>,
    pub within: Option<PathBuf>,
    pub modified_before: Option<SystemTime>,
}

impl DuplicateFilter {
    fn validate(&self) -> io::Result<()> {
        if self
            .min_bytes
            .zip(self.max_bytes)
            .is_some_and(|(min, max)| min > max)
        {
            return Err(invalid("Invalid duplicate size range"));
        }

        Ok(())
    }

    fn matches(&self, group: &ExactDuplicateGroup) -> bool {
        if self.min_bytes.is_some_and(|min| group.size < min)
            || self.max_bytes.is_some_and(|max| group.size > max)
        {
            return false;
        }

        group.copies.iter().any(|copy| {
            let folder_matches = self
                .within
                .as_ref()
                .is_none_or(|folder| copy.paths.iter().any(|path| path.starts_with(folder)));

            let date_matches = self
                .modified_before
                .is_none_or(|cutoff| copy.modified.is_some_and(|date| date < cutoff));

            folder_matches && date_matches
        })
    }
}

/// Returns group indices without modifying the source report.
pub fn query_duplicate_groups(
    report: &AdvancedDuplicateReport,
    filter: &DuplicateFilter,
    offset: usize,
    limit: usize,
) -> io::Result<Vec<usize>> {
    filter.validate()?;

    if limit == 0 || limit > MAX_PAGE_SIZE {
        return Err(invalid("Invalid duplicate page size"));
    }

    let mut groups: Vec<_> = report
        .groups
        .iter()
        .enumerate()
        .filter(|(_, group)| filter.matches(group))
        .map(|(index, _)| index)
        .collect();

    groups.sort_unstable_by(|&a, &b| {
        report.groups[b]
            .redundant_logical_bytes()
            .cmp(&report.groups[a].redundant_logical_bytes())
            .then_with(|| a.cmp(&b))
    });

    Ok(groups.into_iter().skip(offset).take(limit).collect())
}

fn is_preferred(copy: &DuplicateCopy, preferred_directory: Option<&Path>) -> bool {
    preferred_directory.is_some_and(|folder| copy.paths.iter().any(|path| path.starts_with(folder)))
}

/// A recommendation, not proof that a file is the original.
///
/// Prefer a user-selected directory, then preserve the copy
/// with more known aliases, then the oldest known modification
/// time. Use path ordering to resolve ties.
pub fn recommend_duplicate_keep(
    group: &ExactDuplicateGroup,
    preferred_directory: Option<&Path>,
) -> Option<usize> {
    group
        .copies
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            is_preferred(b, preferred_directory)
                .cmp(&is_preferred(a, preferred_directory))
                .then_with(|| b.paths.len().cmp(&a.paths.len()))
                .then_with(|| a.modified.is_none().cmp(&b.modified.is_none()))
                .then_with(|| a.modified.cmp(&b.modified))
                .then_with(|| a.paths.cmp(&b.paths))
        })
        .map(|(index, _)| index)
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DuplicateSelectionSummary {
    pub selected_groups: usize,
    pub selected_copies: usize,
    pub selected_paths: usize,
    pub potential_logical_bytes: u128,
    pub source_scan_complete: bool,
}

/// An in-memory selection only. This type cannot delete files.
pub struct DuplicateSelection<'a> {
    report: &'a AdvancedDuplicateReport,
    selected: BTreeSet<(usize, usize)>,
}

impl<'a> DuplicateSelection<'a> {
    pub fn new(report: &'a AdvancedDuplicateReport) -> io::Result<Self> {
        let mut identities = HashSet::new();
        let mut paths = HashSet::new();

        for group in &report.groups {
            if group.copies.len() < 2 {
                return Err(invalid("Duplicate group requires independent copies"));
            }

            for copy in &group.copies {
                if copy.paths.is_empty() || !identities.insert(&copy.identity) {
                    return Err(invalid("Invalid duplicate copy identity"));
                }

                for path in &copy.paths {
                    if !paths.insert(path) {
                        return Err(invalid("Duplicate path in source report"));
                    }
                }
            }
        }

        Ok(Self {
            report,
            selected: BTreeSet::new(),
        })
    }

    fn group(&self, index: usize) -> io::Result<&ExactDuplicateGroup> {
        self.report
            .groups
            .get(index)
            .ok_or_else(|| invalid("Unknown duplicate group"))
    }

    fn validate_copy(&self, group: usize, copy: usize) -> io::Result<usize> {
        let count = self.group(group)?.copies.len();

        if copy >= count {
            return Err(invalid("Unknown duplicate copy"));
        }

        Ok(count)
    }

    pub fn is_selected(&self, group: usize, copy: usize) -> bool {
        self.selected.contains(&(group, copy))
    }

    pub fn set_copy(&mut self, group: usize, copy: usize, selected: bool) -> io::Result<()> {
        let count = self.validate_copy(group, copy)?;
        let key = (group, copy);

        if !selected {
            self.selected.remove(&key);
            return Ok(());
        }

        if self.selected.contains(&key) {
            return Ok(());
        }

        let already_selected = self
            .selected
            .range((group, 0)..=(group, usize::MAX))
            .count();

        if already_selected >= count - 1 {
            return Err(invalid("At least one independent copy must remain"));
        }

        self.selected.insert(key);

        Ok(())
    }

    /// Replace a group's selection, preserving the chosen copy.
    pub fn select_all_except(&mut self, group: usize, keep: usize) -> io::Result<()> {
        let count = self.validate_copy(group, keep)?;

        self.selected.retain(|(g, _)| *g != group);

        for copy in 0..count {
            if copy != keep {
                self.selected.insert((group, copy));
            }
        }

        Ok(())
    }

    /// Explicit bulk-selection action.
    /// No files are modified or removed.
    pub fn select_recommended(&mut self, preferred_directory: Option<&Path>) {
        self.selected.clear();

        for (index, group) in self.report.groups.iter().enumerate() {
            if let Some(keep) = recommend_duplicate_keep(group, preferred_directory) {
                for copy in 0..group.copies.len() {
                    if copy != keep {
                        self.selected.insert((index, copy));
                    }
                }
            }
        }
    }

    pub fn clear_group(&mut self, group: usize) -> io::Result<()> {
        self.group(group)?;

        self.selected.retain(|(g, _)| *g != group);

        Ok(())
    }

    pub fn clear(&mut self) {
        self.selected.clear();
    }

    /// Includes all known paths of selected independent copies.
    pub fn selected_paths(&self) -> Vec<&Path> {
        self.selected
            .iter()
            .flat_map(|&(group, copy)| {
                self.report.groups[group].copies[copy]
                    .paths
                    .iter()
                    .map(PathBuf::as_path)
            })
            .collect()
    }

    pub fn summary(&self) -> DuplicateSelectionSummary {
        let mut summary = DuplicateSelectionSummary {
            source_scan_complete: self.report.complete,
            ..Default::default()
        };

        let mut previous_group = None;

        for &(group, copy) in &self.selected {
            if previous_group != Some(group) {
                summary.selected_groups += 1;
                previous_group = Some(group);
            }

            let entry = &self.report.groups[group];

            summary.selected_copies += 1;
            summary.selected_paths += entry.copies[copy].paths.len();

            summary.potential_logical_bytes += u128::from(entry.size);
        }

        summary
    }
}
