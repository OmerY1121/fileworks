use super::{ArchiveRequest, run_request};
use fileonaut::core::archive::progress::{checkpoint, is_cancelled_error};

use fileonaut::core::archive::manifest::default_manifest_path;

use fileonaut::core::journal::{Journal, OperationKind, OperationOutcome};

use serde_json::Value;

use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Default)]
pub(super) struct RecordState {
    pub id: Option<String>,
    pub warning: Option<String>,
}

struct JournalRequest {
    kind: OperationKind,
    inputs: Vec<PathBuf>,
    destination: Option<PathBuf>,
}

fn describe(request: &ArchiveRequest) -> io::Result<JournalRequest> {
    use ArchiveRequest::*;
    use OperationKind::*;

    let (kind, inputs, destination) = match request {
        Create {
            sources,
            destination,
            ..
        } => (ArchiveCreate, sources.clone(), Some(destination.clone())),

        Extract {
            source,
            destination,
        } => (
            ArchiveExtract,
            vec![source.clone()],
            Some(destination.clone()),
        ),

        Inspect { source } => (ArchiveInspect, vec![source.clone()], None),

        Verify { source } => (ArchiveVerify, vec![source.clone()], None),

        Hash { source } => (ArchiveHash, vec![source.clone()], None),

        Diff { left, right, .. } => (ArchiveDiff, vec![left.clone(), right.clone()], None),

        Xray { source, .. } => (ArchiveXray, vec![source.clone()], None),

        ManifestCreate {
            source,
            destination,
        } => (
            ArchiveManifestCreate,
            vec![source.clone()],
            Some(match destination {
                Some(path) => path.clone(),
                None => default_manifest_path(source)?,
            }),
        ),

        ManifestVerify { source, manifest } => (
            ArchiveManifestVerify,
            vec![source.clone(), manifest.clone()],
            None,
        ),

        Simulate {
            source,
            destination,
        } => (
            ArchiveSimulate,
            vec![source.clone()],
            Some(destination.clone()),
        ),

        Advise { sources, .. } => (ArchiveAdvise, sources.clone(), None),
    };

    Ok(JournalRequest {
        kind,
        inputs,
        destination,
    })
}

fn validate_path(root: &Path, path: &Path) -> io::Result<()> {
    crate::protected_data::protect_reserved(root, path)
}

pub(super) fn protect_application_request(root: &Path, request: &ArchiveRequest) -> io::Result<()> {
    let description = describe(request)?;
    for input in &description.inputs {
        crate::protected_data::protect(root, input)?;
    }
    if let Some(destination) = &description.destination {
        crate::protected_data::protect(root, destination)?;
    }
    Ok(())
}

fn validate_paths(root: &Path, request: &JournalRequest) -> io::Result<()> {
    if request.inputs.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "At least one archive input is required",
        ));
    }

    for input in &request.inputs {
        validate_path(root, input)?;
    }

    if let Some(destination) = &request.destination {
        validate_path(root, destination)?;
    }

    Ok(())
}

fn completed_message(data: &Value) -> String {
    match data["operation"].as_str() {
        Some("diff") => {
            if data["has_differences"] == true {
                format!(
                    "Archive differences detected. Added: {}, removed: {}, changed: {}.",
                    data["added"], data["removed"], data["changed"],
                )
            } else if data["deep"] == true {
                "Deep comparison completed; compared contents match.".into()
            } else {
                "Quick comparison completed; no known differences. Content equality is unproven."
                    .into()
            }
        }

        Some("manifest_verify") => {
            if data["verified"] == true {
                "Archive matches the supplied manifest.".into()
            } else {
                "Manifest verification completed; differences detected.".into()
            }
        }

        Some("xray") => format!(
            "Heuristic analysis completed; {} finding groups. Not an antivirus scan.",
            data["finding_groups"]
        ),

        Some("simulate") => {
            if data["can_attempt_extraction"] == true {
                "Simulation completed; extraction can be attempted.".into()
            } else {
                "Simulation completed; extraction is currently blocked.".into()
            }
        }

        Some("advise") => format!(
            "Compression estimate completed. Format: {}, compression: {}.",
            data["format"], data["compression"]
        ),

        Some("inspect" | "verify") => format!(
            "Archive inspection completed. Integrity: {}.",
            data["archive"]["integrity"]
        ),

        Some("hash") => "SHA-256 content hashing completed.".into(),

        _ => "Archive operation completed.".into(),
    }
}

pub(super) fn run_recorded(
    journal_path: &Path,
    request: ArchiveRequest,
    record: &mut RecordState,
) -> io::Result<Value> {
    run_recorded_with(journal_path, request, record, run_request)
}

fn run_recorded_with(
    journal_path: &Path,
    request: ArchiveRequest,
    record: &mut RecordState,
    execute: impl FnOnce(ArchiveRequest) -> io::Result<Value>,
) -> io::Result<Value> {
    // Share the same lock as copy, move, rename and recovery.
    let _lock = crate::file_ops::OPERATION_LOCK
        .lock()
        .map_err(|_| io::Error::other("Operation engine lock unavailable"))?;

    checkpoint()?;

    let description = describe(&request)?;

    let root = crate::file_ops::resolve_future_path(journal_path)?;

    validate_paths(&root, &description)?;

    let journal = Journal::open(journal_path)?;

    let _process_guard = crate::process_lock::acquire(journal_path).map_err(io::Error::other)?;

    checkpoint()?;

    let id = journal.begin_archive(
        description.kind,
        &description.inputs,
        description.destination.as_deref(),
    )?;

    record.id = Some(id.clone());

    let result = execute(request);

    let (outcome, message) = match &result {
        Ok(data) => (OperationOutcome::Completed, completed_message(data)),

        Err(error) if is_cancelled_error(error) => (
            OperationOutcome::Cancelled,
            "Archive operation cancelled.".into(),
        ),

        Err(error) => (
            OperationOutcome::Failed,
            error.to_string().chars().take(2048).collect(),
        ),
    };

    if let Err(error) = journal.finish(&id, outcome, None, Some(message)) {
        record.warning = Some(format!(
            "Unable to finalize history record {id}: {error}. \
             Inspect the operation before retrying."
        ));
    }

    result
}

#[cfg(test)]
mod security_regressions {
    use super::*;
    use fileonaut::core::archive::progress::{OperationControl, OperationStatus};
    use serde_json::json;

    #[test]
    fn busy_journal_prevents_archive_execution() {
        let fixture = tempfile::tempdir().unwrap();

        let root = fixture.path().join("journal");
        let source = fixture.path().join("source.txt");
        let destination = fixture.path().join("backup.zip");

        std::fs::write(&source, b"protected source").unwrap();

        let _guard = crate::process_lock::acquire(&root).unwrap();

        let request: ArchiveRequest = serde_json::from_value(json!({
            "operation": "create",
            "sources": [source],
            "destination": destination,
            "format": "zip",
            "compression": "balanced"
        }))
        .unwrap();

        let control = OperationControl::new(None, None);
        let mut record = RecordState::default();

        let result = control.run(|| run_recorded(&root, request, &mut record));

        assert!(result.is_err());
        assert!(record.id.is_none());
        assert!(!destination.exists());

        let journal = Journal::open(&root).unwrap();

        assert!(journal.entries().unwrap().is_empty());

        assert_eq!(std::fs::read(source).unwrap(), b"protected source");
    }

    #[test]
    fn journal_and_progress_agree_on_cancellation() {
        let fixture = tempfile::tempdir().unwrap();

        let root = fixture.path().join("journal");
        let source = fixture.path().join("source.zip");

        std::fs::write(&source, b"test source").unwrap();

        let request: ArchiveRequest = serde_json::from_value(json!({
            "operation": "inspect",
            "source": source
        }))
        .unwrap();

        let control = OperationControl::new(None, None);
        let mut record = RecordState::default();

        let result = control.run(|| {
            run_recorded_with(&root, request, &mut record, |_| {
                control.cancel();
                checkpoint()?;
                Ok(json!({}))
            })
        });

        assert!(is_cancelled_error(&result.unwrap_err()));

        assert_eq!(control.snapshot().status, OperationStatus::Cancelled);

        let journal = Journal::open(&root).unwrap();
        let entry = journal.get(&record.id.unwrap()).unwrap();

        assert_eq!(entry.finish.unwrap().outcome, OperationOutcome::Cancelled);

        assert!(record.warning.is_none());

        assert_eq!(std::fs::read(source).unwrap(), b"test source");
    }
}

#[cfg(test)]
mod protected_data_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn archive_rejects_vault_destination() {
        let temp = tempfile::tempdir().unwrap();
        let journal = temp.path().join("journal");
        let request: ArchiveRequest = serde_json::from_value(json!({
            "operation": "extract", "source": temp.path().join("archive.zip"),
            "destination": temp.path().join("cleanup-recovery/output")
        }))
        .unwrap();
        assert_eq!(
            validate_paths(&journal, &describe(&request).unwrap())
                .unwrap_err()
                .kind(),
            io::ErrorKind::PermissionDenied
        );
    }

    #[test]
    fn archive_rejects_application_data_and_automatic_manifest_path() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("app");
        let request: ArchiveRequest = serde_json::from_value(json!({
            "operation": "manifest_create", "source": root.join("archive.zip")
        }))
        .unwrap();
        assert!(protect_application_request(&root, &request).is_err());
    }
}
