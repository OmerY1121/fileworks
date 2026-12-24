//! Read-only comparison foundation. No merge or synchronization writes are authorized here.

mod bridge;
mod control;
mod file;
mod folder;
mod image;
mod snapshot;
mod structured;
mod text;

pub use self::image::{
    ImageCompareOptions, ImageComparison, ImageMetadata, ImageMetadataChanges, PixelDifference,
    compare_images,
};

pub use control::{
    CompareContext, CompareError, CompareLimits, CompareMode, CompareOptions, CompareOutcome,
    CompareProgress, CompareResult,
};
pub use snapshot::FileSnapshot;
pub use structured::{
    CsvCompareOptions, CsvComparison, CsvRowDifference, CsvRowId, JsonComparison, JsonDifference,
    StructuredChange, compare_csv_files, compare_json_files,
};

pub use file::{
    BinaryComparison, DifferenceRange, FileComparison, compare_binary_files, compare_files,
};

pub use folder::{
    FolderComparison, FolderEntryComparison, FolderEntryKind, FolderEntryOutcome, FolderPage,
    FolderSort, FolderSummary, compare_folders,
};

pub use text::{
    TextCompareOptions, TextComparison, TextDetail, TextEdit, TextEncoding, TextWhitespace,
    compare_text_files,
};

pub use folder::{
    RenameAmbiguity, RenameEvidence, RenameKind, RenameMatch, RenameReport, detect_renames,
};

pub use text::{
    MergeChoice, MergeChunk, MergeConflict, MergePreview, MergeResolution, merge_text_files,
};

pub use folder::{
    MultiCandidate, MultiConflictPolicy, MultiEntryKind, MultiMergeEntry, MultiMergeOptions,
    MultiMergePreview, MultiMergeSummary, MultiProposal, preview_multi_merge,
};

pub use folder::{
    SyncAction, SyncBaseline, SyncChange, SyncConflict, SyncEntry, SyncMode, SyncOptions,
    SyncPreview, SyncSide, SyncState, SyncSummary, capture_sync_baseline, preview_folder_sync,
};

pub use folder::{
    ApprovedMergePlan, MergePlanDraft, PlannedMergeOperation, prepare_multi_plan,
    prepare_sync_plan, prepare_text_plan,
};

pub use folder::{MergeCheckpoint, prepare_merge_checkpoint, prepare_multi_volume_checkpoint};

pub use folder::{MergeExecution, execute_merge_checkpoint};

pub use bridge::{CompareRequest, MAX_REQUEST_BYTES, run_comparison};

pub use folder::execute_merge_checkpoint_preserving_originals;

pub use folder::{
    RecoveryReport, RecoveryStatus, inspect_merge_checkpoint, load_sync_baseline,
    save_sync_baseline,
};

pub use folder::{
    OriginalRecoveryOutcome, restore_original_preserving_replacement, restore_retained_original,
};
