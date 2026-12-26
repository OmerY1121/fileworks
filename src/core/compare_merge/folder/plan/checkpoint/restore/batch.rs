//! Offline recovery. The caller must own the checkpoint, exclude concurrent
//! writers and supply an independent list of approved targets and storage.
use super::super::MergeCheckpoint;
use super::{
    CompareContext, CompareError, CompareResult, Event, FileSnapshot, Manifest,
    OriginalRecoveryOutcome, Pass, Path, PathBuf, canonical_directory, invalid, read_state,
    restore_checked,
};
use std::collections::{HashMap, HashSet};

impl MergeCheckpoint {
    /// Restore all interrupted original-retention moves in reverse journal order.
    /// Each pair is (destination, exact retention directory), in approved plan
    /// order. Never construct the approval list from an untrusted journal.
    /// One explicit approval covers preserving all verified replacements.
    ///
    /// Results are indexed by plan entry. None means no original was processed:
    /// review new files/directories separately. This never marks a full rollback.
    /// On error, some moves may have completed. Retry with a fresh context.
    pub fn recover_batch_preserving_replacements(
        central: &Path,
        approved: &[(PathBuf, PathBuf)],
        ctx: &mut CompareContext,
    ) -> CompareResult<Vec<Option<OriginalRecoveryOutcome>>> {
        let central = canonical_directory(central, ctx)?;
        if approved.is_empty() || approved.len() > ctx.options().limits.max_entries() {
            return Err(invalid());
        }
        let manifest_path = central.join("manifest.json");
        let journal_path = central.join("execution.jsonl");
        let plan = FileSnapshot::capture(&manifest_path, ctx)?;
        let log = FileSnapshot::capture(&journal_path, ctx)?;
        let manifest: Manifest = serde_json::from_slice(&read_state(&manifest_path, ctx)?)
            .map_err(std::io::Error::other)?;
        if manifest.entries.len() != approved.len() || manifest.state != "prepared_not_executed" {
            return Err(invalid());
        }
        let volumes = match manifest.schema {
            1 if manifest.volumes.is_none() => None,
            2 => {
                let id = super::DirectorySnapshot::capture(&central, ctx)?.identity;
                Some(manifest.checked_volumes(&central, &id, ctx)?)
            }
            _ => return Err(invalid()),
        };
        let mut indices = HashMap::new();
        for (i, (entry, (target, storage))) in manifest.entries.iter().zip(approved).enumerate() {
            ctx.check_cancelled()?;
            let expected = match (volumes, entry.retention_volume) {
                (None, None) => &central,
                (Some(list), Some(slot)) => &list.get(slot).ok_or_else(invalid)?.directory,
                _ => return Err(invalid()),
            };
            if target != &entry.destination
                || storage != expected
                || indices.insert(target.as_path(), i).is_some()
            {
                return Err(invalid());
            }
        }
        let bytes = read_state(&journal_path, ctx)?;
        if !bytes.ends_with(b"\n") {
            return Err(invalid());
        }
        let mut order = Vec::new();
        let mut seen = HashSet::new();
        for (n, line) in bytes.split_inclusive(|b| *b == b'\n').enumerate() {
            ctx.check_cancelled()?;
            if n >= ctx.options().limits.max_entries() {
                return Err(CompareError::LimitExceeded("Batch journal limit exceeded"));
            }
            let event: Event = serde_json::from_slice(line).map_err(std::io::Error::other)?;
            if (n == 0) != (event.event == "started") {
                return Err(invalid());
            }
            match event.event.as_str() {
                "started" | "incomplete" | "completed" if event.path.is_none() => continue,
                "retain_original_intent"
                | "original_retained"
                | "intent"
                | "publish_intent"
                | "created"
                | "undo_intent"
                | "restore_original_intent"
                | "undone"
                | "recovery_retain_output_intent"
                | "recovery_retain_replacement_intent" => {}
                _ => return Err(invalid()),
            }
            let path = event.path.as_deref().ok_or_else(invalid)?;
            let i = *indices.get(path).ok_or_else(invalid)?;
            if event.event == "retain_original_intent" {
                if !seen.insert(i) || manifest.entries[i].expected_destination.is_none() {
                    return Err(invalid());
                }
                order.push(i);
            }
        }
        if order.is_empty() {
            return Err(invalid());
        }
        // Single-entry validation rereads the state with bounded, charged I/O.
        // Cap replay work independently of the byte budget.
        if order.len() > 256 || bytes.len().saturating_mul(order.len()) > 64 * 1024 * 1024 {
            return Err(CompareError::LimitExceeded("Batch replay limit exceeded"));
        }
        drop(bytes);
        for &i in order.iter().rev() {
            plan.verify(ctx)?;
            log.verify(ctx)?;
            let (target, storage) = &approved[i];
            let _ = restore_checked(
                &central,
                i,
                target,
                true,
                volumes.map(|_| storage.as_path()),
                Pass::Preflight,
                ctx,
            )?;
        }
        log.verify(ctx)?;
        let mut outcomes = vec![None; approved.len()];
        for &i in order.iter().rev() {
            ctx.check_cancelled()?;
            plan.verify(ctx)?;
            let (target, storage) = &approved[i];
            outcomes[i] = restore_checked(
                &central,
                i,
                target,
                true,
                volumes.map(|_| storage.as_path()),
                Pass::Apply,
                ctx,
            )?;
        }
        Ok(outcomes)
    }
}
