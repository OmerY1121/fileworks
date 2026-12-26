use crate::core::storage::ScanCancellation;
use std::fmt;
use std::io;

const MAX_ENTRIES: usize = 1_000_000;
const MAX_DIFFERENCES: usize = 100_000;
const MAX_READ_BYTES: u64 = crate::core::STREAM_BYTE_RANGE;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub enum CompareMode {
    Metadata,
    #[default]
    Content,
}

/// Matching metadata alone must never be presented as verified content equality.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum CompareOutcome {
    MetadataMatchUnverified,
    IdenticalContent,
    Different,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompareLimits {
    max_entries: usize,
    max_differences: usize,
    max_read_bytes: u64,
}

impl CompareLimits {
    pub fn new(entries: usize, differences: usize, read_bytes: u64) -> CompareResult<Self> {
        if !(1..=MAX_ENTRIES).contains(&entries)
            || !(1..=MAX_DIFFERENCES).contains(&differences)
            || !(1..=MAX_READ_BYTES).contains(&read_bytes)
        {
            return Err(CompareError::InvalidInput("Invalid comparison limits"));
        }
        Ok(Self {
            max_entries: entries,
            max_differences: differences,
            max_read_bytes: read_bytes,
        })
    }

    pub fn max_entries(&self) -> usize {
        self.max_entries
    }

    pub fn max_differences(&self) -> usize {
        self.max_differences
    }

    pub fn max_read_bytes(&self) -> u64 {
        self.max_read_bytes
    }
}

impl Default for CompareLimits {
    fn default() -> Self {
        Self {
            max_entries: 100_000,
            max_differences: 10_000,
            max_read_bytes: MAX_READ_BYTES,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CompareOptions {
    pub mode: CompareMode,
    pub limits: CompareLimits,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub struct CompareProgress {
    pub entries_seen: usize,
    pub differences_recorded: usize,
    pub bytes_read: u64,
}

#[derive(Debug)]
pub enum CompareError {
    InvalidInput(&'static str),
    LimitExceeded(&'static str),
    Cancelled,
    SnapshotChanged,
    Io(io::Error),
}

impl fmt::Display for CompareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput(message) | Self::LimitExceeded(message) => f.write_str(message),
            Self::Cancelled => f.write_str("Comparison cancelled"),
            Self::SnapshotChanged => f.write_str("File snapshot changed"),
            Self::Io(error) => fmt::Display::fmt(error, f),
        }
    }
}

impl std::error::Error for CompareError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for CompareError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

pub type CompareResult<T> = Result<T, CompareError>;

/// Per-operation counters. Failed or cancelled work still consumes its budget.
/// Use a separate context for each independent operation.
#[derive(Debug)]
pub struct CompareContext {
    options: CompareOptions,
    cancellation: ScanCancellation,
    progress: CompareProgress,
}

impl CompareContext {
    pub fn new(options: CompareOptions, cancellation: ScanCancellation) -> Self {
        Self {
            options,
            cancellation,
            progress: CompareProgress::default(),
        }
    }

    pub(crate) fn cancellation(&self) -> &ScanCancellation {
        &self.cancellation
    }

    pub fn options(&self) -> CompareOptions {
        self.options
    }

    pub fn progress(&self) -> CompareProgress {
        self.progress
    }

    pub fn check_cancelled(&self) -> CompareResult<()> {
        if self.cancellation.is_cancelled() {
            return Err(CompareError::Cancelled);
        }
        Ok(())
    }

    pub fn record_entry(&mut self) -> CompareResult<()> {
        self.check_cancelled()?;
        if self.progress.entries_seen >= self.options.limits.max_entries {
            return Err(CompareError::LimitExceeded(
                "Comparison entry limit exceeded",
            ));
        }
        self.progress.entries_seen += 1;
        Ok(())
    }

    pub fn record_difference(&mut self) -> CompareResult<()> {
        self.check_cancelled()?;
        if self.progress.differences_recorded >= self.options.limits.max_differences {
            return Err(CompareError::LimitExceeded(
                "Comparison difference limit exceeded",
            ));
        }
        self.progress.differences_recorded += 1;
        Ok(())
    }

    pub fn require_read_budget(&self, bytes: u64) -> CompareResult<()> {
        self.check_cancelled()?;
        if bytes > self.options.limits.max_read_bytes - self.progress.bytes_read {
            return Err(CompareError::LimitExceeded(
                "Comparison read limit exceeded",
            ));
        }
        Ok(())
    }

    /// Record actual bytes read, including bytes consumed by unsuccessful work.
    pub(super) fn account_read(&mut self, bytes: u64) -> CompareResult<()> {
        // Count already-consumed bytes even if cancellation arrived during the read.
        if bytes > self.options.limits.max_read_bytes - self.progress.bytes_read {
            return Err(CompareError::LimitExceeded(
                "Comparison read limit exceeded",
            ));
        }
        self.progress.bytes_read += bytes;
        self.check_cancelled()
    }
}
