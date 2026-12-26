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

mod volume;

pub use volume::{
    SpaceScope, VolumeDescriptor, VolumeInfo, VolumeKind, VolumeSpace, list_volumes, probe_volume,
};

#[cfg(windows)]
pub(crate) use volume::usb_volume_labels;
#[cfg(windows)]
pub(crate) use volume::windows_attributes_require_skip;

mod directory;

pub use directory::{
    CategoryUsage, DirectoryFilter, DirectoryReport, DirectoryUsage, FileSort, analyze_directory,
    analyze_directory_with_options,
};

mod treemap;

pub use treemap::{
    MAX_TREEMAP_TILES, TreemapItem, TreemapKind, TreemapRect, TreemapReport, TreemapTile,
    build_treemap,
};

mod advanced_duplicates;

pub use advanced_duplicates::{
    AdvancedDuplicateReport, DuplicateCopy, ExactDuplicateGroup, find_advanced_duplicates,
};

mod duplicate_management;

pub use duplicate_management::{
    DuplicateFilter, DuplicateSelection, DuplicateSelectionSummary, query_duplicate_groups,
    recommend_duplicate_keep,
};

mod similar_photos;
pub(crate) use similar_photos::{image_reader, validate_dimensions};

pub use similar_photos::{
    MAX_PHOTO_DISTANCE, PhotoFingerprint, PhotoIssue, PhotoMatch, PhotoSearchLimits,
    PhotoSearchStop, SimilarPhotoReport, find_similar_photos, find_similar_photos_with_options,
    photo_hamming_distance,
};

mod photo_comparison;

pub use photo_comparison::{
    MAX_PREVIEW_DIMENSION, PhotoComparison, PhotoComparisonSide, PhotoPreview, PhotoSideChoice,
    compare_photo_match,
};

mod passport;

pub use passport::{PassportEvent, PassportObservation, PassportRecord, PassportStore};

mod guardian;

pub use guardian::{
    GuardianAssessment, GuardianCandidate, GuardianContent, GuardianFileState, GuardianFinding,
    GuardianStatus, MAX_GUARDIAN_CANDIDATES, assess_last_copy,
};

mod family;

pub use family::{
    FamilyAssociation, FamilyContentGroup, FileFamilyReport, MAX_FAMILY_PASSPORTS,
    build_file_family,
};

mod cleanup_simulator;

pub use cleanup_simulator::{
    CleanupGroupPreview, CleanupPlanStatus, CleanupPreview, MAX_CLEANUP_PATHS,
    simulate_duplicate_cleanup,
};

mod safe_cleanup;

pub use safe_cleanup::{
    CLEANUP_MESSAGE, CleanupExecutionItem, CleanupExecutionReport, CleanupExecutionStatus,
    execute_duplicate_cleanup, restore_cleanup_move,
};

mod health;

pub use health::{
    AssessmentUnavailable, CapacityAssessment, DuplicateAssessment, MAX_DUPLICATE_PERCENT,
    ScoreLevel, StorageScore, TARGET_FREE_PERCENT, assess_capacity_health, assess_duplicate_health,
};

mod recommendations;

pub use recommendations::{RecommendationKind, StorageAdvice, build_storage_advice};
