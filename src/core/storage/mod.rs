//! Local storage analysis and safe cleanup infrastructure.

mod control;
mod model;

pub use control::ScanCancellation;
pub use model::{ScanCompletion, ScanLimits, ScanProgress};

pub use super::scanner::{ControlledScanResult, scan_with_control};

mod allocation;
mod metadata;

pub use allocation::{AllocationSummary, summarize_allocations};

pub use metadata::{
    FileCategory, StorageFileMetadata, classify_file, inspect_scanned_file, read_storage_metadata,
};

mod index;

pub use index::{
    IndexChanges, IndexObservation, IndexRecord, IndexRefresh, IndexResult, StorageIndex,
};
