/// Full positive range of signed 64-bit file offsets. Streaming defaults
/// impose no product quota. Keep checked accounting and smaller caller budgets.
pub(crate) const STREAM_BYTE_RANGE: u64 = i64::MAX as u64;

pub mod metadata;
pub mod scanner;

pub mod hashing;

pub mod comparison;

pub mod duplicates;

pub mod operations;

pub mod moving;

pub mod batch;

pub mod journal;

pub mod tracked;

pub mod recovery;

pub mod undo;

pub mod identity;

pub mod overwrite;

pub mod overwrite_undo;

pub mod conflicts;

pub mod move_finalize;

pub mod directory_move;

pub mod archive;

pub mod storage;

pub mod compare_merge;

pub(crate) mod signed_metadata;
pub mod update;
