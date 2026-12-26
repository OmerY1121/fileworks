//! Retain an independently selected, verified new output following an interruption.
use super::*;
use crate::core::compare_merge::MergeCheckpoint;

enum Expected {
    File(FileFingerprint),
    EmptyDirectory(FileIdentity),
}
impl Expected {
    fn verify(&self, path: &Path, ctx: &mut CompareContext) -> CompareResult<()> {
        match self {
            Self::File(expected)
                if FileSnapshot::capture(path, ctx)?.fingerprint(ctx)? == *expected =>
            {
                Ok(())
            }
            Self::EmptyDirectory(id)
                if DirectorySnapshot::capture(path, ctx)?.identity == *id
                    && fs::read_dir(path)?.next().is_none() =>
            {
                Ok(())
            }
            _ => Err(CompareError::SnapshotChanged),
        }
    }
}
impl MergeCheckpoint {
    /// For a quiescent filesystem and independently approved private directories.
    /// Preserve the complete object on the same volume, never recursively remove it.
    pub fn retain_interrupted_output(
        central: &Path,
        retention: &Path,
        index: usize,
        destination: &Path,
        ctx: &mut CompareContext,
    ) -> CompareResult<PathBuf> {
        require_content(ctx)?;
        let central = canonical_directory(central, ctx)?;
        let retention = canonical_directory(retention, ctx)?;
        super::super::super::super::super::snapshot::validate_path(destination)?;
        let parent = destination.parent().ok_or_else(invalid)?;
        if canonical_directory(parent, ctx)? != parent {
            return Err(invalid());
        }
        disjoint(&central, parent)?;
        disjoint(&retention, parent)?;
        let central_id = DirectorySnapshot::capture(&central, ctx)?;
        let retention_id = DirectorySnapshot::capture(&retention, ctx)?;
        let parent_id = DirectorySnapshot::capture(parent, ctx)?;
        let manifest_path = central.join("manifest.json");
        let manifest_snapshot = FileSnapshot::capture(&manifest_path, ctx)?;
        let manifest: Manifest = serde_json::from_slice(&read_state(&manifest_path, ctx)?)
            .map_err(std::io::Error::other)?;
        let volumes = manifest.checked_volumes(&central, &central_id.identity, ctx)?;
        let entry = manifest.entries.get(index).ok_or_else(invalid)?;
        let volume = volumes
            .get(entry.retention_volume.ok_or_else(invalid)?)
            .ok_or_else(invalid)?;
        if entry.destination != destination
            || entry.expected_destination.is_some()
            || volume.directory != retention
            || volume.identity != retention_id.identity
            || !super::super::placement::same_volume(&volume.identity, &parent_id.identity)
            || manifest
                .entries
                .iter()
                .filter(|e| e.destination == destination)
                .count()
                != 1
        {
            return Err(invalid());
        }
        let journal_path = central.join("execution.jsonl");
        let journal_snapshot = FileSnapshot::capture(&journal_path, ctx)?;
        let data = read_state(&journal_path, ctx)?;
        if !data.ends_with(b"\n") {
            return Err(invalid());
        }
        let mut expected = None;
        let mut intent = false;
        let mut incomplete = false;
        let mut recovery_intent = false;
        for (i, line) in data.split_inclusive(|b| *b == b'\n').enumerate() {
            ctx.check_cancelled()?;
            if i >= ctx.options().limits.max_entries() {
                return Err(invalid());
            }
            let event: Event = serde_json::from_slice(line).map_err(std::io::Error::other)?;
            if (i == 0) != (event.event == "started") {
                return Err(invalid());
            }
            if event.event == "recovery_retain_output_intent" {
                if event.path.as_deref() == Some(destination) {
                    if expected.is_none() || recovery_intent {
                        return Err(invalid());
                    }
                    recovery_intent = true;
                }
                incomplete = true;
                continue;
            }
            if incomplete {
                return Err(invalid());
            }
            match event.event.as_str() {
                "started" => continue,
                "incomplete" => {
                    incomplete = true;
                    continue;
                }
                "intent"
                | "publish_intent"
                | "created"
                | "retain_original_intent"
                | "original_retained" => {}
                _ => return Err(invalid()),
            }
            if event.path.as_deref() != Some(destination) {
                continue;
            }
            match event.event.as_str() {
                "intent" if !intent => intent = true,
                "publish_intent"
                    if intent
                        && expected.is_none()
                        && event.expected_parent.as_ref() == Some(&parent_id.identity) =>
                {
                    let fingerprint = event.expected.ok_or_else(invalid)?;
                    match entry.operation.as_str() {
                        "copy_file"
                            if entry.expected_source.as_ref().is_some_and(|s| {
                                s.hash == fingerprint.hash && s.bytes == fingerprint.bytes
                            }) => {}
                        "write_new_utf8"
                            if entry.new_utf8_hash.as_ref() == Some(&fingerprint.hash) => {}
                        _ => return Err(invalid()),
                    }
                    expected = Some(Expected::File(fingerprint));
                }
                "created"
                    if intent
                        && entry.operation == "create_directory"
                        && expected.is_none()
                        && event.expected_parent.as_ref() == Some(&parent_id.identity) =>
                {
                    expected = Some(Expected::EmptyDirectory(
                        event.directory_identity.ok_or_else(invalid)?,
                    ));
                }
                "created" if matches!(expected, Some(Expected::File(_))) => {}
                _ => return Err(invalid()),
            }
        }
        let expected = expected.ok_or_else(invalid)?;
        let saved = retention.join(format!("interrupted-output-{index:08}"));
        manifest_snapshot.verify(ctx)?;
        journal_snapshot.verify(ctx)?;
        central_id.verify(&central, ctx)?;
        retention_id.verify(&retention, ctx)?;
        parent_id.verify(parent, ctx)?;
        if missing(destination)? {
            if !recovery_intent {
                return Err(invalid());
            }
            missing_target(destination, ctx)?;
            expected.verify(&saved, ctx)?;
            return Ok(saved);
        }
        expected.verify(destination, ctx)?;
        missing_target(&saved, ctx)?;
        let mut journal = open_journal(&journal_path, &journal_snapshot)?;
        if !recovery_intent {
            append(&mut journal, "recovery_retain_output_intent", destination)?;
        }
        ctx.check_cancelled()?;
        retention_id.verify(&retention, ctx)?;
        parent_id.verify(parent, ctx)?;
        expected.verify(destination, ctx)?;
        crate::core::moving::rename_no_replace(destination, &saved)?;
        super::super::execution::sync_directory(parent)?;
        super::super::execution::sync_directory(&retention)?;
        expected.verify(&saved, ctx)?;
        Ok(saved)
    }
}
