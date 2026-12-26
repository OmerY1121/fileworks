//! Explicit recovery of one schema-2 entry. Never open a manifest-supplied path.
use super::super::placement::same_volume;
use super::super::{MergeCheckpoint, RecoveryReport, recovery::inspect_journal};
use super::{
    CompareContext, CompareError, CompareResult, DirectorySnapshot, Event, FileFingerprint,
    FileIdentity, FileSnapshot, Manifest, OriginalRecoveryOutcome, Path, Volume,
    canonical_directory, disjoint, invalid, read_state, restore_inner,
};

impl Manifest {
    // Validate the recorded topology without visiting the listed directories.
    // Only the independently supplied central and selected directories are opened.
    pub(super) fn checked_volumes(
        &self,
        central: &Path,
        identity: &FileIdentity,
        ctx: &CompareContext,
    ) -> CompareResult<&[Volume]> {
        let volumes = self.volumes.as_deref().ok_or_else(invalid)?;
        let first = volumes.first().ok_or_else(invalid)?;
        if self.schema != 2
            || self.state != "prepared_not_executed"
            || self.entries.len() > ctx.options().limits.max_entries()
            || volumes.len() > 32
            || first.directory != central
            || &first.identity != identity
        {
            return Err(invalid());
        }
        for (i, volume) in volumes.iter().enumerate() {
            ctx.check_cancelled()?;
            super::super::super::super::super::snapshot::validate_path(&volume.directory)?;
            for prior in &volumes[..i] {
                disjoint(&prior.directory, &volume.directory)?;
                if same_volume(&prior.identity, &volume.identity) {
                    return Err(invalid());
                }
            }
        }
        for (i, entry) in self.entries.iter().enumerate() {
            ctx.check_cancelled()?;
            let location = volumes
                .get(entry.retention_volume.ok_or_else(invalid)?)
                .ok_or_else(invalid)?;
            let destructive = entry.expected_destination.is_some();
            match entry.operation.as_str() {
                "copy_file" if entry.expected_source.is_some() => {}
                "delete_file" if destructive && entry.expected_source.is_none() => {}
                "create_directory" | "write_new_utf8"
                    if !destructive && entry.expected_source.is_none() => {}
                _ => return Err(invalid()),
            }
            if let Some(original) = &entry.expected_destination {
                let name = format!("backup-{i:08}.bin");
                if entry.backup.as_deref() != Some(name.as_str())
                    || !same_volume(&original.identity, &location.identity)
                    || !same_volume(
                        entry.expected_parent.as_ref().ok_or_else(invalid)?,
                        &location.identity,
                    )
                {
                    return Err(invalid());
                }
            } else if entry.expected_parent.is_some() || entry.backup.is_some() {
                return Err(invalid());
            }
        }
        Ok(volumes)
    }
}

impl MergeCheckpoint {
    /// Read only the caller-selected central checkpoint. Journal status is
    /// evidence, never approval to touch any other volume or destination.
    pub fn inspect_multi_volume(
        central: &Path,
        ctx: &mut CompareContext,
    ) -> CompareResult<RecoveryReport> {
        let central = canonical_directory(central, ctx)?;
        let before = DirectorySnapshot::capture(&central, ctx)?;
        let manifest: Manifest =
            serde_json::from_slice(&read_state(&central.join("manifest.json"), ctx)?)
                .map_err(std::io::Error::other)?;
        manifest.checked_volumes(&central, &before.identity, ctx)?;
        let report = inspect_journal(&central, ctx)?;
        before.verify(&central, ctx)?;
        Ok(report)
    }

    /// Recover an interrupted replacement or deletion into an empty destination.
    /// Independently approve the exact private checkpoint directories and target.
    /// Use only while all writers are stopped. Records are not authenticated.
    pub fn restore_multi_volume_original(
        central: &Path,
        retention: &Path,
        index: usize,
        destination: &Path,
        ctx: &mut CompareContext,
    ) -> CompareResult<OriginalRecoveryOutcome> {
        restore_inner(central, index, destination, false, Some(retention), ctx)
    }

    /// Explicitly allow retaining a matching published replacement before
    /// restoring one original. Same trust and exclusivity requirements as above.
    /// Never marks the entire transaction recovered.
    pub fn restore_multi_volume_preserving_replacement(
        central: &Path,
        retention: &Path,
        index: usize,
        destination: &Path,
        ctx: &mut CompareContext,
    ) -> CompareResult<OriginalRecoveryOutcome> {
        restore_inner(central, index, destination, true, Some(retention), ctx)
    }
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Phase {
    #[default]
    Pending,
    Retaining,
    Retained,
    Copying,
    Publishing,
    Created,
    MovingReplacement,
    MovedReplacement,
    Restoring,
    Restored,
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Run {
    #[default]
    Active,
    Incomplete,
    Completed,
    RollingBack,
}

#[derive(Default)]
pub(super) struct Progress {
    phase: Phase,
    run: Run,
    replacement_move_recorded: bool,
}

impl Progress {
    // Track the selected path independently of other entries. A completed run
    // cannot be reopened by an unrelated record or a forged trailing failure.
    pub(super) fn observe(
        &mut self,
        event: &Event,
        destination: &Path,
        retained: &Path,
        published: Option<&FileFingerprint>,
    ) -> CompareResult<()> {
        use Phase::*;
        let name = event.event.as_str();
        let selected = event.path.as_deref() == Some(destination);
        match name {
            "started" if event.path.is_none() => return Ok(()),
            "completed" | "incomplete" if self.run == Run::Active && event.path.is_none() => {
                self.run = if name == "completed" {
                    Run::Completed
                } else {
                    Run::Incomplete
                };
                return Ok(());
            }
            "started" | "completed" | "incomplete" | "rollback_completed" => return Err(invalid()),
            _ if event.path.is_none() => return Err(invalid()),
            "undo_intent"
            | "restore_original_intent"
            | "undone"
            | "recovery_retain_output_intent"
            | "recovery_retain_replacement_intent" => {}
            _ if self.run != Run::Active => return Err(invalid()),
            _ => {}
        }
        if !selected {
            return Ok(());
        }
        if self.run == Run::Completed {
            match (self.phase, name) {
                (Created, "undo_intent") | (Retained, "restore_original_intent") => {
                    self.run = Run::RollingBack;
                }
                _ => return Err(invalid()),
            }
        }
        self.phase = match (self.phase, name) {
            (Pending, "retain_original_intent") => Retaining,
            (Retaining, "original_retained") => Retained,
            (Retained, "intent") => Copying,
            (Copying, "publish_intent") => Publishing,
            (Publishing, "created") => Created,
            (Publishing | Created, "undo_intent") => {
                let path = retained.with_extension("replacement.bin");
                if published.is_none()
                    || event.expected.as_ref() != published
                    || event.retained.as_deref() != Some(path.as_path())
                {
                    return Err(invalid());
                }
                MovingReplacement
            }
            (Publishing | Created | MovingReplacement, "recovery_retain_replacement_intent") => {
                MovingReplacement
            }
            (MovingReplacement, "undone") => MovedReplacement,
            (
                Retaining | Retained | Copying | Publishing | Created | MovingReplacement
                | MovedReplacement | Restoring,
                "restore_original_intent",
            ) => Restoring,
            (Restoring, "undone") => Restored,
            _ => return Err(invalid()),
        };
        if self.phase == MovingReplacement {
            self.replacement_move_recorded = true;
        }
        Ok(())
    }

    // If publication was confirmed, an empty target is only expected after
    // an undo intent. Verify the moved replacement before resuming a rollback.
    pub(super) fn check_files(
        &self,
        replacement_present: bool,
        retained: &Path,
        index: usize,
        published: Option<&FileFingerprint>,
        ctx: &mut CompareContext,
    ) -> CompareResult<()> {
        use Phase::*;
        if self.phase == Restored {
            return Err(invalid());
        }
        if replacement_present {
            return if matches!(self.phase, Publishing | Created | MovingReplacement) {
                Ok(())
            } else {
                Err(invalid())
            };
        }
        if self.phase == Created {
            return Err(invalid());
        }
        if self.replacement_move_recorded {
            let live = retained.with_extension("replacement.bin");
            let restart = retained.with_file_name(format!("recovery-replacement-{index:08}.bin"));
            let saved = match (super::missing(&live)?, super::missing(&restart)?) {
                (false, true) => live,
                (true, false) => restart,
                _ => return Err(invalid()),
            };
            if FileSnapshot::capture(saved, ctx)?.fingerprint(ctx)?
                != *published.ok_or_else(invalid)?
            {
                return Err(CompareError::SnapshotChanged);
            }
        }
        Ok(())
    }

    pub(super) fn interrupted(&self) -> bool {
        self.run != Run::Completed && self.phase != Phase::Pending
    }
}
