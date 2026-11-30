use std::num::NonZeroUsize;

/// Resource limits for a single storage scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanLimits {
    pub max_visited_entries: NonZeroUsize,
    pub max_recorded_issues: NonZeroUsize,
}

impl Default for ScanLimits {
    fn default() -> Self {
        Self {
            max_visited_entries: NonZeroUsize::new(1_000_000).unwrap(),
            max_recorded_issues: NonZeroUsize::new(1024).unwrap(),
        }
    }
}

/// Describes why a scan stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanCompletion {
    Finished,
    Cancelled,
    EntryLimitReached,
}

/// Progress counters without an assumed total file count.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ScanProgress {
    pub visited_entries: u64,
    pub discovered_files: u64,
    pub discovered_directories: u64,
    pub logical_bytes: u128,
    pub skipped_entries: u64,
    pub errors: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_limits_are_bounded() {
        let limits = ScanLimits::default();

        assert_eq!(limits.max_visited_entries.get(), 1_000_000);
        assert_eq!(limits.max_recorded_issues.get(), 1024);
    }

    #[test]
    fn initial_progress_is_empty() {
        let progress = ScanProgress::default();

        assert_eq!(progress.visited_entries, 0);
        assert_eq!(progress.discovered_files, 0);
        assert_eq!(progress.discovered_directories, 0);
        assert_eq!(progress.logical_bytes, 0);
        assert_eq!(progress.skipped_entries, 0);
        assert_eq!(progress.errors, 0);
    }
}
