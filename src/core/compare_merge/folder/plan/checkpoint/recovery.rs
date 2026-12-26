//! Read-only crash inspection. A journal is evidence, never executable authority.
use super::super::super::check_directory_chain;
use super::super::super::state_io::read_state;
use crate::core::compare_merge::{CompareContext, CompareError, CompareResult};
use serde::Serialize;
use std::{fs, path::Path};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum RecoveryStatus {
    PreparedOnly,
    ExecutionRecordedComplete,
    RollbackRecordedComplete,
    NeedsManualReview,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecoveryReport {
    pub status: RecoveryStatus,
    pub records: usize,
    pub malformed_or_unknown_record: bool,
    pub retained_originals_recorded: usize,
}
/// Inspect one explicitly selected, trusted checkpoint while execution is stopped.
/// Does not follow any paths from the manifest/journal, nor restore or remove files.
/// A completed record is not proof of present filesystem integrity.
pub fn inspect_merge_checkpoint(
    directory: impl AsRef<Path>,
    ctx: &mut CompareContext,
) -> CompareResult<RecoveryReport> {
    let directory = directory.as_ref();
    check_directory_chain(directory, ctx)?;
    let manifest = read_state(&directory.join("manifest.json"), ctx)?;
    let value: serde_json::Value =
        serde_json::from_slice(&manifest).map_err(std::io::Error::other)?;
    if value["schema"].as_u64() != Some(1)
        || value["state"].as_str() != Some("prepared_not_executed")
        || !value["entries"].is_array()
    {
        return Err(CompareError::InvalidInput(
            "Unsupported checkpoint manifest",
        ));
    }
    inspect_journal(directory, ctx)
}

pub(super) fn inspect_journal(
    directory: &Path,
    ctx: &mut CompareContext,
) -> CompareResult<RecoveryReport> {
    let journal_path = directory.join("execution.jsonl");
    let mut report = RecoveryReport {
        status: RecoveryStatus::NeedsManualReview,
        records: 0,
        malformed_or_unknown_record: false,
        retained_originals_recorded: 0,
    };
    match fs::symlink_metadata(&journal_path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            report.status = RecoveryStatus::PreparedOnly;
            return Ok(report);
        }
        Err(e) => return Err(e.into()),
        Ok(_) => {}
    }
    let journal = read_state(&journal_path, ctx)?;
    if !journal.ends_with(b"\n") {
        report.malformed_or_unknown_record = true;
    }
    let mut last = None;
    for line in journal.split_inclusive(|b| *b == b'\n') {
        ctx.check_cancelled()?;
        if report.records >= ctx.options().limits.max_entries() {
            return Err(CompareError::LimitExceeded("Journal record limit exceeded"));
        }
        report.records += 1;
        let event = serde_json::from_slice::<serde_json::Value>(line).ok();
        let event = event.as_ref().and_then(|v| v["event"].as_str());
        if report.records == 1 && event != Some("started")
            || report.records > 1 && event == Some("started")
        {
            report.malformed_or_unknown_record = true;
        }
        last = match event {
            Some("completed") => Some(RecoveryStatus::ExecutionRecordedComplete),
            Some("rollback_completed") => Some(RecoveryStatus::RollbackRecordedComplete),
            Some("original_retained") => {
                report.retained_originals_recorded += 1;
                None
            }
            Some(
                "started"
                | "intent"
                | "created"
                | "publish_intent"
                | "recovery_retain_output_intent"
                | "recovery_retain_replacement_intent"
                | "incomplete"
                | "undo_intent"
                | "undone"
                | "retain_original_intent"
                | "restore_original_intent",
            ) => None,
            _ => {
                report.malformed_or_unknown_record = true;
                None
            }
        };
    }
    if !report.malformed_or_unknown_record
        && let Some(status) = last
    {
        report.status = status;
    }
    Ok(report)
}
