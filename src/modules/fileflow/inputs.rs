//! Trigger intake, bounded direct-folder polling and file metadata predicates.
use super::{Condition, Trigger, Workflow, WorkflowError, engine::ExecutionGraph, relative_path};
use crate::core::{
    hashing::{open_checked, verify_checked},
    operations::validate_parent,
    scanner::{ScanOptions, scan_with_control},
    storage::{ScanCancellation, ScanCompletion, ScanLimits},
};
use std::{
    collections::BTreeMap,
    io,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Manual,
    Created(PathBuf),
    Modified(PathBuf),
    UsbConnected { volume_label: String },
    Interval,
}

impl Workflow {
    /// Translate a host-observed event into a run candidate. A matching event
    /// supplies no file-operation authority.
    pub fn graph_for_event(
        &self,
        event: &Event,
    ) -> Result<Option<ExecutionGraph<'_>>, WorkflowError> {
        let matching = match (&self.trigger, event) {
            (Trigger::Manual {}, Event::Manual) | (Trigger::Interval { .. }, Event::Interval) => {
                true
            }
            (Trigger::FileCreated { folder }, Event::Created(path))
            | (Trigger::FileModified { folder }, Event::Modified(path)) => {
                let path = portable_path(path)?;
                path.parent() == Some(super::watch_path(folder)?.as_path())
            }
            (
                Trigger::UsbConnected { volume_label },
                Event::UsbConnected {
                    volume_label: actual,
                },
            ) => volume_label == actual,
            _ => false,
        };
        if matching {
            ExecutionGraph::from_workflow(self).map(Some)
        } else {
            Ok(None)
        }
    }
}

/// Monotonic interval timer. Missed ticks coalesce into a single event.
#[derive(Debug)]
pub struct IntervalTimer {
    period: Duration,
    last_dispatch: Instant,
}

/// Windows snapshot observer for newly mounted, USB-backed drive letters.
#[cfg(windows)]
pub struct UsbWatcher {
    seen: std::collections::BTreeSet<(PathBuf, u32)>,
}

#[cfg(windows)]
impl UsbWatcher {
    pub fn new() -> Result<Self, WorkflowError> {
        let seen = crate::core::storage::usb_volume_labels()
            .map_err(WorkflowError::Io)?
            .into_iter()
            .map(|(path, serial, _)| (path, serial))
            .collect();
        Ok(Self { seen })
    }

    pub fn poll(&mut self) -> Result<Vec<Event>, WorkflowError> {
        let mut current = std::collections::BTreeSet::new();
        let mut events = Vec::new();
        for (path, serial, volume_label) in
            crate::core::storage::usb_volume_labels().map_err(WorkflowError::Io)?
        {
            let key = (path, serial);
            if !self.seen.contains(&key) {
                events.push(Event::UsbConnected { volume_label });
            }
            current.insert(key);
        }
        self.seen = current;
        Ok(events)
    }
}

impl IntervalTimer {
    pub fn new(seconds: u32, now: Instant) -> Result<Self, WorkflowError> {
        if seconds == 0 {
            return Err(WorkflowError::Invalid("An interval must be positive"));
        }
        Ok(Self {
            period: Duration::from_secs(seconds.into()),
            last_dispatch: now,
        })
    }

    pub fn poll(&mut self, now: Instant) -> Option<Event> {
        if now.saturating_duration_since(self.last_dispatch) < self.period {
            return None;
        }
        self.last_dispatch = now;
        Some(Event::Interval)
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Stamp {
    bytes: u64,
    created: Option<SystemTime>,
    modified: Option<SystemTime>,
}

#[derive(Debug)]
pub struct FolderWatcher {
    root: PathBuf,
    folder: PathBuf,
    baseline: BTreeMap<PathBuf, Stamp>,
    entry_limit: NonZeroUsize,
}

impl FolderWatcher {
    /// Take an initial snapshot of direct children. Existing files do not emit
    /// events on startup. The maximum snapshot size is 4096 visited entries.
    pub fn new(
        root: &Path,
        folder: &str,
        entry_limit: NonZeroUsize,
    ) -> Result<Self, WorkflowError> {
        let folder = super::watch_path(folder)?;
        if entry_limit.get() > 4096 {
            return Err(WorkflowError::LimitExceeded(
                "Workflow watch limit exceeds 4096 entries",
            ));
        }
        let baseline = folder_snapshot(root, &folder, entry_limit)?;
        Ok(Self {
            root: root.into(),
            folder,
            baseline,
            entry_limit,
        })
    }

    /// Replace the baseline only after a complete poll. Removed files produce no event.
    pub fn poll(&mut self) -> Result<Vec<Event>, WorkflowError> {
        let snapshot = folder_snapshot(&self.root, &self.folder, self.entry_limit)?;
        let events = snapshot
            .iter()
            .filter_map(|(path, stamp)| match self.baseline.get(path) {
                None => Some(Event::Created(path.clone())),
                Some(old) if old != stamp => Some(Event::Modified(path.clone())),
                Some(_) => None,
            })
            .collect();
        self.baseline = snapshot;
        Ok(events)
    }
}

fn folder_snapshot(
    root: &Path,
    folder: &Path,
    entry_limit: NonZeroUsize,
) -> Result<BTreeMap<PathBuf, Stamp>, WorkflowError> {
    let directory = root.join(folder);
    check_directory(&directory)?;
    let result = scan_with_control(
        &directory,
        &ScanOptions {
            max_depth: Some(0),
            ..ScanOptions::default()
        },
        ScanLimits {
            max_visited_entries: entry_limit,
            max_recorded_issues: NonZeroUsize::MIN,
        },
        &ScanCancellation::default(),
        |_| {},
    )
    .map_err(WorkflowError::Io)?;
    if result.completion == ScanCompletion::EntryLimitReached {
        return Err(WorkflowError::LimitExceeded(
            "Workflow watch entry limit reached",
        ));
    }
    if result.completion != ScanCompletion::Finished || result.progress.errors != 0 {
        return Err(WorkflowError::Io(io::Error::other(
            "Workflow watch scan incomplete",
        )));
    }
    check_directory(&directory)?;
    let mut snapshot = BTreeMap::new();
    for entry in result.result.files {
        let relative = entry
            .path
            .strip_prefix(root)
            .map_err(|_| WorkflowError::Invalid("Workflow watch entry is outside the root"))?;
        if let Ok(relative) = portable_path(relative) {
            snapshot.insert(
                relative,
                Stamp {
                    bytes: entry.size,
                    created: entry.metadata.created,
                    modified: entry.metadata.modified,
                },
            );
        }
    }
    Ok(snapshot)
}

/// Metadata captured from an observed regular file. Predicates do not reopen it.
#[derive(Debug)]
pub struct FileFacts {
    path: PathBuf,
    bytes: u64,
    modified: Option<SystemTime>,
}

impl FileFacts {
    pub fn capture(root: &Path, relative: &Path) -> Result<Self, WorkflowError> {
        let path = portable_path(relative)?;
        let source = root.join(&path);
        check_directory(
            source
                .parent()
                .ok_or(WorkflowError::Invalid("Missing workflow source root"))?,
        )?;
        let (file, metadata) = open_checked(&source).map_err(WorkflowError::Io)?;
        verify_checked(&source, &file, &metadata).map_err(WorkflowError::Io)?;
        Ok(Self {
            path,
            bytes: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }

    /// Exact component prefixes and case-sensitive name fragments. Extensions
    /// compare without ASCII case distinctions. Size endpoints are inclusive.
    pub fn matches(&self, condition: &Condition) -> Result<bool, WorkflowError> {
        Ok(match condition {
            Condition::Extension { value } => self
                .path
                .extension()
                .and_then(|part| part.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case(value)),
            Condition::NameContains { value } => self
                .path
                .file_name()
                .and_then(|part| part.to_str())
                .is_some_and(|name| name.contains(value)),
            Condition::PathPrefix { path } => self.path.starts_with(relative_path(path)?),
            Condition::Size {
                min_bytes,
                max_bytes,
            } => (*min_bytes..=*max_bytes).contains(&self.bytes),
            Condition::ModifiedAfter { unix_seconds } => self
                .modified
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .is_some_and(|elapsed| elapsed > Duration::from_secs(*unix_seconds)),
        })
    }
}

pub(super) fn check_directory(path: &Path) -> Result<(), WorkflowError> {
    if !path.is_absolute()
        || path
            .components()
            .any(|part| part == std::path::Component::ParentDir)
    {
        return Err(WorkflowError::Invalid(
            "Expected an absolute workflow root without traversal",
        ));
    }
    validate_parent(path).map_err(WorkflowError::Io)
}

fn portable_path(path: &Path) -> Result<PathBuf, WorkflowError> {
    // Scanner paths use native separators. Imported strings are validated separately.
    let text = path
        .to_str()
        .ok_or(WorkflowError::Invalid("Expected a Unicode workflow path"))?;
    #[cfg(windows)]
    let text = &text.replace('\\', "/");
    relative_path(text)
}
