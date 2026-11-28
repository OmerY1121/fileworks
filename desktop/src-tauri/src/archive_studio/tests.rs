use super::*;

#[test]
fn parses_create_archive_request() {
    let request: ArchiveRequest = serde_json::from_value(json!({
        "operation": "create",
        "sources": ["data.txt"],
        "destination": "backup.zip",
        "format": "zip",
        "compression": "balanced"
    }))
    .unwrap();

    assert!(matches!(request, ArchiveRequest::Create { .. }));
}

#[test]
fn rejects_unknown_operation() {
    let request = serde_json::from_value::<ArchiveRequest>(json!({
        "operation": "unknown"
    }));

    assert!(request.is_err());
}

#[test]
fn rejects_unknown_request_fields() {
    let request = serde_json::from_value::<ArchiveRequest>(json!({
        "operation": "inspect",
        "source": "backup.zip",
        "unexpected": true
    }));

    assert!(request.is_err());
}

#[test]
fn rejects_unknown_compression_level() {
    let request = serde_json::from_value::<ArchiveRequest>(json!({
        "operation": "create",
        "sources": ["data.txt"],
        "destination": "backup.zip",
        "format": "zip",
        "compression": "unknown"
    }));

    assert!(request.is_err());
}

#[test]
fn rejects_invalid_job_identifiers() {
    for id in ["", "../job", "invalid job", "job/1"] {
        assert!(JobGuard::register(id.to_owned(), OperationControl::new(None, None),).is_err());
    }
}

#[test]
fn rejects_duplicate_active_jobs() {
    let id = "test-duplicate-job".to_owned();

    let guard = JobGuard::register(id.clone(), OperationControl::new(None, None)).unwrap();

    assert!(JobGuard::register(id.clone(), OperationControl::new(None, None),).is_err());

    drop(guard);

    assert!(!jobs().contains_key(&id));
}

#[test]
fn removes_finished_jobs_from_registry() {
    let id = "test-cleanup-job".to_owned();

    {
        let _guard = JobGuard::register(id.clone(), OperationControl::new(None, None)).unwrap();

        assert!(jobs().contains_key(&id));
    }

    assert!(!jobs().contains_key(&id));
}

#[test]
fn serializes_progress_information() {
    let control = OperationControl::new(Some(100), Some(1));

    let result = progress_json(control.snapshot());

    assert_eq!(result["status"], "pending");
    assert_eq!(result["total_bytes"], 100);
    assert_eq!(result["processed_bytes"], 0);
    assert_eq!(result["total_entries"], 1);
    assert_eq!(result["percentage"], 0.0);
}

#[test]
fn preserves_unknown_progress_totals() {
    let control = OperationControl::new(None, None);

    let result = progress_json(control.snapshot());

    assert!(result["total_bytes"].is_null());
    assert!(result["percentage"].is_null());
    assert!(result["remaining_seconds"].is_null());
}

#[test]
fn formats_sha256_as_lowercase_hex() {
    let hash = [0xab; 32];

    let result = hash_hex(&hash);

    assert_eq!(result.len(), 64);
    assert_eq!(result, "ab".repeat(32));
}

#[test]
fn rejects_empty_archive_sources() {
    let result = run_request(ArchiveRequest::Create {
        sources: vec![],
        destination: PathBuf::from("output.zip"),
        format: StudioFormat::Zip,
        compression: StudioCompression::Balanced,
    });

    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn rejects_multiple_gzip_sources() {
    let result = run_request(ArchiveRequest::Create {
        sources: vec![PathBuf::from("first.txt"), PathBuf::from("second.txt")],
        destination: PathBuf::from("output.gz"),
        format: StudioFormat::Gzip,
        compression: StudioCompression::Balanced,
    });

    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn rejects_compressed_plain_tar_requests() {
    let result = run_request(ArchiveRequest::Create {
        sources: vec![PathBuf::from("first.txt")],
        destination: PathBuf::from("output.tar"),
        format: StudioFormat::Tar,
        compression: StudioCompression::Maximum,
    });

    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidInput);
}

fn advanced_request(value: Value) -> io::Result<Value> {
    let request: ArchiveRequest = serde_json::from_value(value).unwrap();

    run_request(request)
}

fn advanced_fixture(root: &Path, name: &str, payload: &[u8]) -> PathBuf {
    let directory = root.join(name);

    std::fs::create_dir(&directory).unwrap();

    let source = directory.join("data.txt");
    let archive = directory.join("archive.zip");

    std::fs::write(&source, payload).unwrap();

    create_zip(
        &[source],
        &archive,
        CompressionLevel::Balanced,
        ArchiveLimits::default(),
    )
    .unwrap();

    archive
}

#[test]
fn parses_all_advanced_archive_requests() {
    for value in [
        json!({
            "operation": "diff",
            "left": "left.zip",
            "right": "right.zip"
        }),
        json!({
            "operation": "diff",
            "left": "left.zip",
            "right": "right.zip",
            "deep": true
        }),
        json!({
            "operation": "manifest_create",
            "source": "archive.zip"
        }),
        json!({
            "operation": "manifest_verify",
            "source": "archive.zip",
            "manifest": "manifest.json"
        }),
        json!({
            "operation": "xray",
            "source": "archive.zip",
            "verify": true
        }),
        json!({
            "operation": "simulate",
            "source": "archive.zip",
            "destination": "output"
        }),
        json!({
            "operation": "advise",
            "sources": ["data.txt"],
            "goal": "smallest_size"
        }),
    ] {
        assert!(serde_json::from_value::<ArchiveRequest>(value).is_ok());
    }
}

#[test]
fn rejects_invalid_advanced_requests() {
    for value in [
        json!({
            "operation": "advise",
            "sources": ["data.txt"],
            "goal": "unknown"
        }),
        json!({
            "operation": "diff",
            "left": "archive.zip"
        }),
        json!({
            "operation": "xray",
            "source": "archive.zip",
            "verify": "yes"
        }),
        json!({
            "operation": "simulate",
            "source": "archive.zip",
            "destination": "output",
            "overwrite": true
        }),
    ] {
        assert!(serde_json::from_value::<ArchiveRequest>(value).is_err());
    }
}

#[test]
fn advanced_backend_reports_archive_differences() {
    let fixture = tempfile::tempdir().unwrap();

    let left = advanced_fixture(fixture.path(), "left", b"abc");

    let right = advanced_fixture(fixture.path(), "right", b"xyz");

    for deep in [false, true] {
        let result = advanced_request(json!({
            "operation": "diff",
            "left": left,
            "right": right,
            "deep": deep
        }))
        .unwrap();

        assert_eq!(result["deep"], deep);
        assert_eq!(result["changed"], 1);
        assert_eq!(result["added"], 0);
        assert_eq!(result["removed"], 0);
        assert_eq!(result["has_differences"], true);

        assert_eq!(result["entries"][0]["name"], "data.txt");

        assert_eq!(
            result["entries"][0]["kind"],
            if deep {
                "ContentChanged"
            } else {
                "ChecksumChanged"
            }
        );
    }
}

#[test]
fn advanced_backend_reports_matching_content() {
    let fixture = tempfile::tempdir().unwrap();

    let archive = advanced_fixture(fixture.path(), "original", b"FileWorks");

    let result = advanced_request(json!({
        "operation": "diff",
        "left": archive,
        "right": archive,
        "deep": true
    }))
    .unwrap();

    assert_eq!(result["has_differences"], false);
    assert_eq!(result["content_matches"], 1);
    assert_eq!(result["changed"], 0);
}

#[test]
fn advanced_backend_supports_manifest_roundtrip() {
    let fixture = tempfile::tempdir().unwrap();

    let original = advanced_fixture(fixture.path(), "original", b"abc");

    let modified = advanced_fixture(fixture.path(), "modified", b"xyz");

    let result = advanced_request(json!({
        "operation": "manifest_create",
        "source": original
    }))
    .unwrap();

    let manifest = PathBuf::from(result["destination"].as_str().unwrap());

    assert!(manifest.exists());
    assert_eq!(result["algorithm"], "SHA-256");

    let verified = advanced_request(json!({
        "operation": "manifest_verify",
        "source": original,
        "manifest": manifest
    }))
    .unwrap();

    assert_eq!(verified["verified"], true);
    assert_eq!(verified["counts"]["verified"], 1);

    let changed = advanced_request(json!({
        "operation": "manifest_verify",
        "source": modified,
        "manifest": manifest
    }))
    .unwrap();

    assert_eq!(changed["verified"], false);
    assert_eq!(changed["counts"]["modified"], 1);
}

#[test]
fn advanced_backend_preserves_existing_manifests() {
    let fixture = tempfile::tempdir().unwrap();

    let archive = advanced_fixture(fixture.path(), "original", b"abc");

    let destination = fixture.path().join("manifest.json");

    std::fs::write(&destination, b"ORIGINAL").unwrap();

    let result = advanced_request(json!({
        "operation": "manifest_create",
        "source": archive,
        "destination": destination
    }));

    assert!(result.is_err());

    assert_eq!(std::fs::read(destination).unwrap(), b"ORIGINAL");
}

#[test]
fn advanced_backend_supports_xray_verification() {
    let fixture = tempfile::tempdir().unwrap();

    let archive = advanced_fixture(fixture.path(), "original", b"abc");

    for verify in [false, true] {
        let result = advanced_request(json!({
            "operation": "xray",
            "source": archive,
            "verify": verify
        }))
        .unwrap();

        assert_eq!(
            result["archive"]["integrity"],
            if verify {
                "ChecksumVerified"
            } else {
                "NotChecked"
            }
        );

        assert_eq!(result["heuristic_only"], true);
        assert_eq!(result["antivirus_scan"], false);
        assert!(result["findings"].is_array());
    }
}

#[test]
fn advanced_backend_simulation_preserves_destination() {
    let fixture = tempfile::tempdir().unwrap();

    let archive = advanced_fixture(fixture.path(), "original", b"abc");

    let destination = fixture.path().join("output");

    let request = json!({
        "operation": "simulate",
        "source": archive,
        "destination": destination
    });

    let result = advanced_request(request.clone()).unwrap();

    assert_eq!(result["read_only"], true);
    assert_eq!(result["planned_files"], 1);
    assert_eq!(result["space"]["required_bytes"], 3);
    assert!(!destination.exists());

    std::fs::write(&destination, b"ORIGINAL").unwrap();

    let result = advanced_request(request).unwrap();

    assert_eq!(result["destination_status"], "ExistingFile");

    assert_eq!(result["can_attempt_extraction"], false);

    assert_eq!(std::fs::read(destination).unwrap(), b"ORIGINAL");
}

#[test]
fn advanced_backend_supports_all_advisor_goals() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("data.txt");

    std::fs::write(&source, vec![0_u8; 4096]).unwrap();

    for (goal, expected_format) in [
        ("compatibility", "zip"),
        ("speed", "zip"),
        ("smallest_size", "gz"),
        ("unix_compatibility", "tar.gz"),
    ] {
        let result = advanced_request(json!({
            "operation": "advise",
            "sources": [source],
            "goal": goal
        }))
        .unwrap();

        assert_eq!(result["format"], expected_format);
        assert_eq!(result["original_bytes"], 4096);
        assert_eq!(result["sampled_files"], 1);
        assert_eq!(result["estimate_only"], true);
    }
}

#[test]
fn advanced_backend_handles_missing_archives() {
    let fixture = tempfile::tempdir().unwrap();

    let missing = fixture.path().join("missing.zip");

    let result = advanced_request(json!({
        "operation": "xray",
        "source": missing
    }));

    assert!(result.is_err());
}

fn recorded_archive_request(
    root: &Path,
    request: Value,
) -> (io::Result<Value>, history::RecordState) {
    let request: ArchiveRequest = serde_json::from_value(request).unwrap();

    let control = OperationControl::new(None, None);

    let mut record = history::RecordState::default();

    let result = control.run(|| history::run_recorded(root, request, &mut record));

    (result, record)
}

#[test]
fn records_completed_archive_creation() {
    use fileworks::core::journal::{Journal, OperationKind, OperationOutcome};

    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("data.txt");
    let archive = fixture.path().join("archive.zip");
    let root = fixture.path().join("journal");

    std::fs::write(&source, b"FileWorks").unwrap();

    let (result, record) = recorded_archive_request(
        &root,
        json!({
            "operation": "create",
            "sources": [source],
            "destination": archive,
            "format": "zip",
            "compression": "balanced"
        }),
    );

    assert!(result.is_ok());
    assert!(archive.exists());
    assert!(record.warning.is_none());

    let journal = Journal::open(root).unwrap();
    let entry = journal.get(&record.id.unwrap()).unwrap();

    assert_eq!(entry.start.kind, OperationKind::ArchiveCreate);
    assert_eq!(entry.start.archive_inputs, vec![source]);
    assert_eq!(entry.start.destination, Some(archive));

    assert_eq!(entry.finish.unwrap().outcome, OperationOutcome::Completed);
}

#[test]
fn records_archive_processing_failures() {
    use fileworks::core::journal::{Journal, OperationOutcome};

    let fixture = tempfile::tempdir().unwrap();

    let root = fixture.path().join("journal");
    let archive = fixture.path().join("invalid.zip");

    std::fs::write(&archive, b"Invalid archive").unwrap();

    let (result, record) = recorded_archive_request(
        &root,
        json!({
            "operation": "inspect",
            "source": archive
        }),
    );

    assert!(result.is_err());

    let journal = Journal::open(root).unwrap();
    let entry = journal.get(&record.id.unwrap()).unwrap();

    let finish = entry.finish.unwrap();

    assert_eq!(finish.outcome, OperationOutcome::Failed);
    assert!(finish.message.is_some());
}

#[test]
fn records_comparison_differences_as_completed_analysis() {
    use fileworks::core::journal::{Journal, OperationKind, OperationOutcome};

    let fixture = tempfile::tempdir().unwrap();

    let root = fixture.path().join("journal");

    let left = advanced_fixture(fixture.path(), "left", b"abc");

    let right = advanced_fixture(fixture.path(), "right", b"xyz");

    let (result, record) = recorded_archive_request(
        &root,
        json!({
            "operation": "diff",
            "left": left,
            "right": right,
            "deep": true
        }),
    );

    assert_eq!(result.unwrap()["has_differences"], true);

    let journal = Journal::open(root).unwrap();
    let entry = journal.get(&record.id.unwrap()).unwrap();

    assert_eq!(entry.start.kind, OperationKind::ArchiveDiff);
    assert_eq!(entry.start.archive_inputs, vec![left, right]);

    let finish = entry.finish.unwrap();

    assert_eq!(finish.outcome, OperationOutcome::Completed);

    assert!(finish.message.unwrap().contains("differences detected"));
}

#[test]
fn prevents_archive_operations_on_the_journal() {
    let fixture = tempfile::tempdir().unwrap();

    let root = fixture.path().join("journal");

    std::fs::create_dir(&root).unwrap();

    let source = fixture.path().join("source.txt");

    std::fs::write(&source, b"data").unwrap();

    let (result, record) = recorded_archive_request(
        &root,
        json!({
            "operation": "create",
            "sources": [source],
            "destination": root.join("archive.zip"),
            "format": "zip",
            "compression": "balanced"
        }),
    );

    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);

    assert!(record.id.is_none());
    assert!(!root.join("archive.zip").exists());
    assert_eq!(std::fs::read_dir(root).unwrap().count(), 0);
}

#[test]
fn records_automatic_manifest_destination() {
    use fileworks::core::journal::{Journal, OperationKind};

    let fixture = tempfile::tempdir().unwrap();

    let root = fixture.path().join("journal");

    let archive = advanced_fixture(fixture.path(), "original", b"abc");

    let (result, record) = recorded_archive_request(
        &root,
        json!({
            "operation": "manifest_create",
            "source": archive
        }),
    );

    let result = result.unwrap();

    let destination = PathBuf::from(result["destination"].as_str().unwrap());

    let journal = Journal::open(root).unwrap();
    let entry = journal.get(&record.id.unwrap()).unwrap();

    assert_eq!(entry.start.kind, OperationKind::ArchiveManifestCreate);

    let recorded_destination = entry
        .start
        .destination
        .expect("Manifest destination must be recorded");

    let expected_destination = fixture
        .path()
        .join("original")
        .join("archive.zip.fwmanifest.json");

    assert!(expected_destination.is_file());
    assert!(recorded_destination.is_file());
    assert!(destination.is_file());

    let expected = std::fs::canonicalize(&expected_destination).unwrap();

    assert_eq!(
        std::fs::canonicalize(&recorded_destination).unwrap(),
        expected
    );

    assert_eq!(std::fs::canonicalize(&destination).unwrap(), expected);

    assert!(record.warning.is_none());

    assert_eq!(
        entry.finish.unwrap().outcome,
        fileworks::core::journal::OperationOutcome::Completed
    );
}

mod archive_lifecycle_tests {
    use super::*;

    use fileworks::core::journal::{Journal, OperationKind, OperationOutcome};

    use fileworks::core::recovery::{
        ArchivePathState, acknowledge_archive, inspect_archive_unresolved,
    };

    #[test]
    fn archive_lifecycle_preserves_complete_persistent_history() {
        let fixture = tempfile::tempdir().unwrap();

        let root = fixture.path().join("journal");
        let source = fixture.path().join("data.txt");
        let archive = fixture.path().join("backup.zip");
        let manifest = fixture.path().join("backup.json");
        let output = fixture.path().join("extracted");

        let payload = b"FileWorks archive lifecycle";

        std::fs::write(&source, payload).unwrap();

        let requests = [
            (
                OperationKind::ArchiveCreate,
                json!({
                    "operation": "create",
                    "sources": [source],
                    "destination": archive,
                    "format": "zip",
                    "compression": "balanced"
                }),
            ),
            (
                OperationKind::ArchiveInspect,
                json!({
                    "operation": "inspect",
                    "source": archive
                }),
            ),
            (
                OperationKind::ArchiveManifestCreate,
                json!({
                    "operation": "manifest_create",
                    "source": archive,
                    "destination": manifest
                }),
            ),
            (
                OperationKind::ArchiveManifestVerify,
                json!({
                    "operation": "manifest_verify",
                    "source": archive,
                    "manifest": manifest
                }),
            ),
            (
                OperationKind::ArchiveExtract,
                json!({
                    "operation": "extract",
                    "source": archive,
                    "destination": output
                }),
            ),
        ];

        let mut records = Vec::new();

        for (kind, request) in requests {
            let (result, record) = recorded_archive_request(&root, request);

            let data = result.unwrap();

            assert!(record.warning.is_none());

            if kind == OperationKind::ArchiveManifestVerify {
                assert_eq!(data["verified"], true);
            }

            records.push((record.id.unwrap(), kind));
        }

        // Reopen persistent storage rather than keeping an
        // in-memory copy of operation records.
        let journal = Journal::open(&root).unwrap();

        assert_eq!(journal.entries().unwrap().len(), 5);
        assert!(journal.unresolved().unwrap().is_empty());

        for (id, kind) in records {
            let entry = journal.get(&id).unwrap();

            assert_eq!(entry.start.kind, kind);

            assert_eq!(entry.finish.unwrap().outcome, OperationOutcome::Completed);
        }

        assert_eq!(std::fs::read(&source).unwrap(), payload);

        assert_eq!(std::fs::read(output.join("data.txt")).unwrap(), payload);

        assert!(archive.is_file());
        assert!(manifest.is_file());
    }

    #[test]
    fn archive_lifecycle_records_failures_without_overwriting() {
        let fixture = tempfile::tempdir().unwrap();

        let root = fixture.path().join("journal");
        let source = fixture.path().join("data.txt");
        let destination = fixture.path().join("backup.zip");

        std::fs::write(&source, b"source").unwrap();

        std::fs::write(&destination, b"EXISTING DESTINATION").unwrap();

        let (result, record) = recorded_archive_request(
            &root,
            json!({
                "operation": "create",
                "sources": [source],
                "destination": destination,
                "format": "zip",
                "compression": "balanced"
            }),
        );

        assert!(result.is_err());
        assert!(record.warning.is_none());

        let journal = Journal::open(&root).unwrap();

        let entry = journal.get(&record.id.unwrap()).unwrap();

        assert_eq!(entry.finish.unwrap().outcome, OperationOutcome::Failed);

        assert!(journal.unresolved().unwrap().is_empty());

        assert_eq!(std::fs::read(source).unwrap(), b"source");

        assert_eq!(std::fs::read(destination).unwrap(), b"EXISTING DESTINATION");
    }

    #[test]
    fn archive_lifecycle_recovers_unconfirmed_records_safely() {
        let fixture = tempfile::tempdir().unwrap();

        let root = fixture.path().join("journal");
        let source = fixture.path().join("data.txt");
        let old_output = fixture.path().join("old.zip");
        let new_output = fixture.path().join("new.zip");

        std::fs::write(&source, b"source").unwrap();

        std::fs::write(&old_output, b"UNVERIFIED OUTPUT").unwrap();

        let interrupted_id = {
            let journal = Journal::open(&root).unwrap();

            journal
                .begin_archive(
                    OperationKind::ArchiveCreate,
                    std::slice::from_ref(&source),
                    Some(&old_output),
                )
                .unwrap()

            // Intentionally leave the start record unfinished.
        };

        let journal = Journal::open(&root).unwrap();

        assert_eq!(journal.unresolved().unwrap().len(), 1);

        let report = inspect_archive_unresolved(&journal, &interrupted_id).unwrap();

        assert!(!report.completion_verified);

        assert!(matches!(
            report.destination.unwrap().state,
            ArchivePathState::File { .. }
        ));

        acknowledge_archive(&journal, &interrupted_id).unwrap();

        assert!(journal.unresolved().unwrap().is_empty());

        let entry = journal.get(&interrupted_id).unwrap();

        assert_eq!(entry.finish.unwrap().outcome, OperationOutcome::Unconfirmed);

        let (result, record) = recorded_archive_request(
            &root,
            json!({
                "operation": "create",
                "sources": [source],
                "destination": new_output,
                "format": "zip",
                "compression": "balanced"
            }),
        );

        assert!(result.is_ok());
        assert!(record.warning.is_none());
        assert!(new_output.exists());

        assert_eq!(std::fs::read(old_output).unwrap(), b"UNVERIFIED OUTPUT");

        assert_eq!(std::fs::read(source).unwrap(), b"source");

        let journal = Journal::open(&root).unwrap();

        assert_eq!(journal.entries().unwrap().len(), 2);
        assert!(journal.unresolved().unwrap().is_empty());
    }

    #[test]
    fn archive_lifecycle_prevents_execution_after_early_cancel() {
        let fixture = tempfile::tempdir().unwrap();

        let root = fixture.path().join("journal");
        let source = fixture.path().join("data.txt");
        let destination = fixture.path().join("backup.zip");

        std::fs::write(&source, b"source").unwrap();

        Journal::open(&root).unwrap();

        let request: ArchiveRequest = serde_json::from_value(json!({
            "operation": "create",
            "sources": [source],
            "destination": destination,
            "format": "zip",
            "compression": "balanced"
        }))
        .unwrap();

        let control = OperationControl::new(None, None);
        let mut record = history::RecordState::default();

        control.cancel();

        let result = control.run(|| history::run_recorded(&root, request, &mut record));

        assert!(result.is_err());
        assert!(record.id.is_none());
        assert!(!destination.exists());

        assert_eq!(std::fs::read(source).unwrap(), b"source");

        let journal = Journal::open(&root).unwrap();

        assert!(journal.entries().unwrap().is_empty());
    }
}

mod archive_security_tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn rejects_symbolically_linked_journal_directory() {
        use std::os::unix::fs::symlink;

        let fixture = tempfile::tempdir().unwrap();

        let real_journal = fixture.path().join("real-journal");
        let linked_journal = fixture.path().join("linked-journal");
        let source = fixture.path().join("source.txt");
        let destination = fixture.path().join("backup.zip");

        std::fs::create_dir(&real_journal).unwrap();
        std::fs::write(&source, b"protected source").unwrap();

        symlink(&real_journal, &linked_journal).unwrap();

        let (result, record) = recorded_archive_request(
            &linked_journal,
            json!({
                "operation": "create",
                "sources": [source],
                "destination": destination,
                "format": "zip",
                "compression": "balanced"
            }),
        );

        assert!(result.is_err());
        assert!(record.id.is_none());
        assert!(!destination.exists());

        assert_eq!(std::fs::read_dir(&real_journal).unwrap().count(), 0);

        assert_eq!(std::fs::read(source).unwrap(), b"protected source");
    }

    #[test]
    fn rejects_relative_archive_paths_without_side_effects() {
        let fixture = tempfile::tempdir().unwrap();

        let root = fixture.path().join("journal");
        let destination = fixture.path().join("backup.zip");

        let (result, record) = recorded_archive_request(
            &root,
            json!({
                "operation": "create",
                "sources": ["relative-source.txt"],
                "destination": destination,
                "format": "zip",
                "compression": "balanced"
            }),
        );

        assert!(result.is_err());
        assert!(record.id.is_none());
        assert!(!destination.exists());
        assert!(!root.exists());
    }

    #[test]
    fn rejects_unknown_archive_request_fields_and_operations() {
        for request in [
            json!({
                "operation": "delete",
                "source": "data.zip"
            }),
            json!({
                "operation": "inspect",
                "source": "data.zip",
                "overwrite": true
            }),
            json!({
                "operation": "constructor",
                "source": "data.zip"
            }),
        ] {
            assert!(serde_json::from_value::<ArchiveRequest>(request).is_err());
        }
    }
}

#[test]
fn preserves_large_report_arrays_without_truncation() {
    let rows: Vec<Value> = (0..10_000)
        .map(|index| {
            json!({
                "index": index,
                "name": format!("file-{index}.txt")
            })
        })
        .collect();

    let result = with_json_fields(
        json!({
            "files": rows.len(),
            "integrity": "StructureOnly"
        }),
        [("entries", Value::Array(rows))],
    );

    let entries = result["entries"].as_array().unwrap();

    assert_eq!(entries.len(), 10_000);
    assert_eq!(entries[0]["name"], "file-0.txt");
    assert_eq!(entries[9_999]["name"], "file-9999.txt");

    assert_eq!(result["files"], 10_000);
    assert_eq!(result["integrity"], "StructureOnly");
}
