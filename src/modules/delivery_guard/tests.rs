use super::*;

fn mapping(source: &str, output: &str) -> DeliveryMapping {
    DeliveryMapping {
        source: source.into(),
        output: output.into(),
    }
}

struct Fixture {
    _temp: tempfile::TempDir,
    source: PathBuf,
    destination: PathBuf,
    cancelled: AtomicBool,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let source = root.join("source");
        let destination = root.join("destination");
        fs::create_dir(&source).unwrap();
        fs::create_dir(&destination).unwrap();
        Self {
            _temp: temp,
            source,
            destination,
            cancelled: AtomicBool::new(false),
        }
    }

    fn write(&self, relative: &str, bytes: impl AsRef<[u8]>) {
        let path = self.source.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    fn review(&self, contract: &DeliveryContract) -> io::Result<DeliveryReview> {
        review_delivery(contract, &self.source, &self.destination, &self.cancelled)
    }
}

fn contract(mappings: Vec<DeliveryMapping>) -> DeliveryContract {
    DeliveryContract::new(mappings, vec![], FindingPolicy::default()).unwrap()
}

#[test]
fn contract_round_trips_with_explicit_exclusion_and_rule() {
    let contract = DeliveryContract::new(
        vec![
            mapping("Rapor.txt", "Özet.txt"),
            mapping(".env", "private.txt"),
        ],
        vec![".env".into()],
        FindingPolicy::Block,
    )
    .unwrap();
    assert_eq!(
        DeliveryContract::from_json(&contract.to_json().unwrap()).unwrap(),
        contract
    );
}

#[test]
fn malformed_oversize_and_future_documents_fail() {
    let json = String::from_utf8(contract(vec![mapping("a", "a")]).to_json().unwrap()).unwrap();
    for malformed in [
        "{".to_owned(),
        json.replace("\"version\":1", "\"version\":2"),
        json.replacen('{', "{\"extra\":1,", 1),
        " ".repeat(2 * 1024 * 1024 + 1),
    ] {
        assert!(DeliveryContract::from_json(malformed.as_bytes()).is_err());
    }
}

#[test]
fn unsafe_paths_and_colliding_destinations_fail() {
    for output in [
        "x/../a", "a//b", "C:/a", "a:b", "AUX.txt", "a.", "/a", "a\\b",
    ] {
        assert!(
            DeliveryContract::new(vec![mapping("a", output)], vec![], FindingPolicy::Block)
                .is_err()
        );
    }
    for (first, second) in [("Docs/a", "docs/b"), ("a", "A"), ("a/b", "A"), ("a", "a/b")] {
        assert!(
            DeliveryContract::new(
                vec![mapping("first", first), mapping("second", second)],
                vec![],
                FindingPolicy::Block,
            )
            .is_err()
        );
    }
}

#[test]
fn review_hashes_full_content_and_excludes_source_before_opening() {
    let fixture = Fixture::new();
    let bytes = vec![b'x'; INSPECTION_BYTES + 1];
    fixture.write("Rapor.txt", &bytes);
    let contract = DeliveryContract::new(
        vec![
            mapping("Rapor.txt", "Özet.txt"),
            mapping("missing.txt", "skip.txt"),
        ],
        vec!["missing.txt".into()],
        FindingPolicy::Block,
    )
    .unwrap();
    let review = fixture.review(&contract).unwrap();
    let [entry] = review.manifest() else {
        panic!("expected one manifest entry")
    };
    assert_eq!(entry.output, "Özet.txt");
    assert_eq!(entry.blake3, blake3::hash(&bytes).to_hex().to_string());
    assert_eq!(entry.bytes, bytes.len() as u64);
    assert_eq!(entry.content_coverage, ContentCoverage::Utf8Prefix);
    assert_eq!(fs::read_dir(&fixture.destination).unwrap().count(), 0);
    let first = review
        .approve(
            ReviewAcknowledgement {
                findings: false,
                incomplete_scan: true,
            },
            &fixture.cancelled,
        )
        .unwrap();
    first.revalidate(&fixture.cancelled).unwrap();
}

#[test]
fn same_size_source_edit_invalidates_review() {
    let fixture = Fixture::new();
    let contract = contract(vec![mapping("source.txt", "output.txt")]);
    fixture.write("source.txt", b"old");
    let review = fixture.review(&contract).unwrap();
    fixture.write("source.txt", b"new");
    assert!(
        review
            .approve(ReviewAcknowledgement::default(), &fixture.cancelled)
            .is_err()
    );
}

#[test]
fn approval_rejects_replaced_destination_or_occupied_output() {
    let fixture = Fixture::new();
    let contract = contract(vec![mapping("source.txt", "output.txt")]);
    fixture.write("source.txt", b"text");
    let approved = fixture
        .review(&contract)
        .unwrap()
        .approve(ReviewAcknowledgement::default(), &fixture.cancelled)
        .unwrap();
    fs::write(fixture.destination.join("output.txt"), b"existing").unwrap();
    assert_eq!(
        approved.revalidate(&fixture.cancelled).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    fs::rename(
        &fixture.destination,
        fixture.destination.with_extension("previous"),
    )
    .unwrap();
    fs::create_dir(&fixture.destination).unwrap();
    assert!(approved.revalidate(&fixture.cancelled).is_err());
}

#[test]
fn leak_findings_show_rule_and_path_without_matched_values() {
    let fixture = Fixture::new();
    fixture.write(
        ".hidden/.env",
        b"API_KEY=example-value\n-----BEGIN PRIVATE KEY-----",
    );
    let mappings = vec![mapping(".hidden/.env", "out.tmp")];
    let contract = contract(mappings.clone());
    let review = fixture.review(&contract).unwrap();
    let findings: Vec<_> = review.manifest()[0]
        .findings
        .iter()
        .map(|item| item.kind)
        .collect();
    let expected = [
        FindingKind::HiddenPath,
        FindingKind::TemporaryFile,
        FindingKind::SensitiveFilename,
        FindingKind::CredentialAssignment,
        FindingKind::PrivateKeyMarker,
    ];
    assert_eq!(findings.len(), expected.len());
    assert!(expected.iter().all(|kind| findings.contains(kind)));
    assert!(
        !serde_json::to_string(review.manifest())
            .unwrap()
            .contains("example-value")
    );
    assert!(
        review
            .approve(ReviewAcknowledgement::default(), &fixture.cancelled)
            .is_err()
    );
    assert!(
        fixture
            .review(&contract)
            .unwrap()
            .approve(
                ReviewAcknowledgement {
                    findings: true,
                    incomplete_scan: true
                },
                &fixture.cancelled
            )
            .is_ok()
    );
    let blocked = DeliveryContract::new(mappings, vec![], FindingPolicy::Block).unwrap();
    assert!(
        fixture
            .review(&blocked)
            .unwrap()
            .approve(
                ReviewAcknowledgement {
                    findings: true,
                    incomplete_scan: true
                },
                &fixture.cancelled
            )
            .is_err()
    );
}

#[test]
fn gltf_dependencies_resolve_against_recipient_layout() {
    let fixture = Fixture::new();
    fixture.write("scene.gltf", br#"{
        "asset":{"version":"2.0"},
        "buffers":[{"uri":"../data/buffer.bin"},{"uri":"data:application/octet-stream;base64,AA=="}],
        "images":[{"uri":"missing.png"},{"uri":"https://example.test/?token=private"},{"uri":"bad%20reference.png"}]
    }"#);
    fixture.write("buffer.bin", [0, 255]);
    let review = fixture
        .review(&contract(vec![
            mapping("scene.gltf", "models/scene.gltf"),
            mapping("buffer.bin", "data/buffer.bin"),
        ]))
        .unwrap();
    let entry = &review.manifest()[0];
    assert_eq!(entry.dependency_coverage, DependencyCoverage::Unresolved);
    assert_eq!(
        entry.findings,
        [
            Finding {
                kind: FindingKind::MissingDependency,
                dependency: Some("models/missing.png".into())
            },
            Finding {
                kind: FindingKind::ExternalDependency,
                dependency: None
            },
            Finding {
                kind: FindingKind::UnresolvedDependency,
                dependency: None
            },
        ]
    );
    assert_eq!(
        review.manifest()[1].content_coverage,
        ContentCoverage::NonUtf8OrBinary
    );
    assert!(
        !serde_json::to_string(entry)
            .unwrap()
            .contains("token=private")
    );
}

#[test]
fn removed_dependency_requires_new_review_and_is_reported() {
    let fixture = Fixture::new();
    fixture.write(
        "scene.gltf",
        br#"{"asset":{"version":"2.0"},"buffers":[{"uri":"buffer.bin"}]}"#,
    );
    fixture.write("buffer.bin", [0]);
    let mappings = vec![
        mapping("scene.gltf", "scene.gltf"),
        mapping("buffer.bin", "buffer.bin"),
    ];
    let original = fixture.review(&contract(mappings.clone())).unwrap();
    assert_eq!(
        original.manifest()[0].dependency_coverage,
        DependencyCoverage::Inspected
    );
    assert!(original.manifest()[0].findings.is_empty());
    let updated =
        DeliveryContract::new(mappings, vec!["buffer.bin".into()], FindingPolicy::Block).unwrap();
    let review = fixture.review(&updated).unwrap();
    assert_eq!(
        review.manifest()[0].findings[0].kind,
        FindingKind::MissingDependency
    );
    assert!(
        review
            .approve(
                ReviewAcknowledgement {
                    findings: true,
                    incomplete_scan: true
                },
                &fixture.cancelled
            )
            .is_err()
    );
}

#[test]
fn oversized_gltf_is_flagged_without_parsing_full_file() {
    let fixture = Fixture::new();
    fixture.write("scene.gltf", vec![b' '; INSPECTION_BYTES + 1]);
    let review = fixture
        .review(&contract(vec![mapping("scene.gltf", "scene.gltf")]))
        .unwrap();
    let entry = &review.manifest()[0];
    assert_eq!(entry.content_coverage, ContentCoverage::Utf8Prefix);
    assert_eq!(entry.dependency_coverage, DependencyCoverage::Unresolved);
    assert_eq!(entry.findings[0].kind, FindingKind::UnresolvedDependency);
}

#[test]
fn missing_input_and_cancellation_stop_review() {
    let fixture = Fixture::new();
    let contract = contract(vec![mapping("absent.txt", "copy.txt")]);
    let err = fixture.review(&contract).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::NotFound);
    assert!(err.to_string().contains("absent.txt"));

    fixture.cancelled.store(true, Ordering::Relaxed);
    assert_eq!(
        fixture.review(&contract).unwrap_err().to_string(),
        "Delivery operation cancelled"
    );
    let mut read = CancelledRead {
        reader: &b"text"[..],
        cancelled: &fixture.cancelled,
    };
    assert_eq!(
        read.read(&mut [0; 4]).unwrap_err().kind(),
        io::ErrorKind::Other
    );
}

#[test]
fn inspection_enforces_the_remaining_byte_budget() {
    let fixture = Fixture::new();
    fixture.write("source.txt", b"test");
    let root = Root::inspect(&fixture.source).unwrap();
    let entry = mapping("source.txt", "output.txt");
    let delivered = HashSet::from([entry.output.as_str()]);
    let error = inspect_file(&root, &entry, &delivered, 3, &fixture.cancelled).unwrap_err();
    assert_eq!(error.to_string(), "Delivery byte limit exceeded");
    assert!(inspect_file(&root, &entry, &delivered, 4, &fixture.cancelled).is_ok());
}

#[cfg(unix)]
#[test]
fn rejects_links_in_source_and_destination() {
    use std::os::unix::fs::symlink;

    let fixture = Fixture::new();
    fixture.write("real/text", "test");
    symlink(
        fixture.source.join("real"),
        fixture.source.join("source-link"),
    )
    .unwrap();
    symlink(
        fixture.source.join("real"),
        fixture.destination.join("output-link"),
    )
    .unwrap();
    assert!(
        fixture
            .review(&contract(vec![mapping("source-link/text", "text")]))
            .is_err()
    );
    assert!(
        fixture
            .review(&contract(vec![mapping("real/text", "output-link/text")]))
            .is_err()
    );
}

fn export(
    fixture: &Fixture,
    contract: &DeliveryContract,
    name: &str,
    journal: &crate::core::journal::Journal,
) -> PublishedDelivery {
    let tracked = DeliveryExport::prepare(fixture.review(contract).unwrap(), name)
        .unwrap()
        .approve_and_export(
            ReviewAcknowledgement {
                findings: false,
                incomplete_scan: true,
            },
            journal,
            &fixture.cancelled,
        )
        .unwrap();
    assert!(tracked.recorded());
    let output = tracked.result.unwrap();
    let record = journal.get(&tracked.operation_id).unwrap().finish.unwrap();
    assert_eq!(
        record.outcome,
        crate::core::journal::OperationOutcome::Completed
    );
    assert_eq!(record.hash.as_deref(), Some(output.receipt_id.as_str()));
    output
}

fn write_package(path: &Path, envelope: &package::Envelope, files: &[(&str, &[u8])]) {
    use std::io::Write;
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

    let mut zip = ZipWriter::new(fs::File::create(path).unwrap());
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    zip.start_file("deliveryguard.json", options).unwrap();
    zip.write_all(&serde_json::to_vec(envelope).unwrap())
        .unwrap();
    for (name, content) in files {
        zip.start_file(format!("files/{name}"), options).unwrap();
        zip.write_all(content).unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn unicode_delivery_round_trip_preserves_review_and_omits_local_metadata() {
    let fixture = Fixture::new();
    let journal = crate::core::journal::Journal::open(fixture.source.join("journal")).unwrap();
    fixture.write("local-private.pdf", b"sample");
    let contract = DeliveryContract::new(
        vec![
            mapping("local-private.pdf", "Belgeler/Özet.pdf"),
            mapping("secret-source", "secret"),
        ],
        vec!["secret-source".into()],
        FindingPolicy::Block,
    )
    .unwrap();

    let preview = fixture
        .review(&contract)
        .unwrap()
        .recipient_preview()
        .unwrap();
    let output = export(&fixture, &contract, "Teslimat.zip", &journal);
    let view = verify_delivery(&output.path, Some(&output.receipt_id), &fixture.cancelled).unwrap();
    assert!(view.verified());
    assert_eq!(view.receipt, preview);
    assert_eq!(view.receipt.files()[0].path, "Belgeler/Özet.pdf");
    let receipt = view.receipt.to_json().unwrap();
    assert_eq!(DeliveryReceipt::from_json(&receipt).unwrap(), preview);
    let json = String::from_utf8(receipt).unwrap();
    assert!(!json.contains("local-private.pdf"));
    assert!(!json.contains("secret-source"));
    assert!(verify_delivery(&output.path, Some(&"0".repeat(64)), &fixture.cancelled).is_err());
}

#[test]
fn recipient_reports_changed_missing_and_unexpected_entries() {
    let fixture = Fixture::new();
    fixture.write("a", b"a");
    fixture.write("b", b"b");
    let contract = contract(vec![mapping("a", "a"), mapping("b", "b")]);
    let receipt = fixture
        .review(&contract)
        .unwrap()
        .recipient_preview()
        .unwrap();
    let package = fixture.destination.join("tampered.zip");
    write_package(
        &package,
        &package::Envelope::new(receipt, None),
        &[("a", b"x"), ("c", b"c")],
    );

    let report = verify_delivery(&package, None, &fixture.cancelled).unwrap();
    assert!(!report.verified());
    assert_eq!(
        report.discrepancies,
        [
            FileDiscrepancy {
                path: "a".into(),
                issue: VerificationIssue::Changed
            },
            FileDiscrepancy {
                path: "b".into(),
                issue: VerificationIssue::Missing
            },
            FileDiscrepancy {
                path: "c".into(),
                issue: VerificationIssue::Unexpected
            },
        ]
    );
}

#[test]
fn receipt_import_and_package_verification_reject_unsafe_metadata() {
    let fixture = Fixture::new();
    fixture.write("a", b"a");
    let contract = contract(vec![mapping("a", "out")]);
    let receipt = fixture
        .review(&contract)
        .unwrap()
        .recipient_preview()
        .unwrap();
    let original = String::from_utf8(receipt.to_json().unwrap()).unwrap();
    for invalid in [
        "[".to_owned(),
        original.replace("\"version\":1", "\"version\":2"),
        original.replace("\"out\"", "\"../out\""),
        original.replace("\"bytes\":1", "\"bytes\":18446744073709551615"),
    ] {
        assert!(DeliveryReceipt::from_json(invalid.as_bytes()).is_err());
    }

    let path = fixture.destination.join("traversal.zip");
    write_package(
        &path,
        &package::Envelope::new(receipt, None),
        &[("../escape", b"x")],
    );
    assert!(verify_delivery(&path, None, &fixture.cancelled).is_err());
    assert!(!fixture.destination.join("escape").exists());
}

#[test]
fn occupied_zip_is_never_overwritten_and_failure_is_journaled() {
    let fixture = Fixture::new();
    let journal = crate::core::journal::Journal::open(fixture.source.join("journal")).unwrap();
    fixture.write("a", b"a");
    let contract = contract(vec![mapping("a", "out")]);
    let approved =
        DeliveryExport::prepare(fixture.review(&contract).unwrap(), "delivery.zip").unwrap();
    let path = fixture.destination.join("delivery.zip");
    fs::write(&path, b"existing").unwrap();
    let tracked = approved
        .approve_and_export(
            ReviewAcknowledgement::default(),
            &journal,
            &fixture.cancelled,
        )
        .unwrap();
    assert_eq!(
        tracked.result.unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert!(tracked.journal_error.is_none());
    assert_eq!(
        journal
            .get(&tracked.operation_id)
            .unwrap()
            .finish
            .unwrap()
            .outcome,
        crate::core::journal::OperationOutcome::Failed
    );
    assert_eq!(fs::read(&path).unwrap(), b"existing");
    assert_eq!(fs::read_dir(&fixture.destination).unwrap().count(), 1);
}

#[test]
fn cancelled_after_staging_data_has_no_final_zip_or_leftover_temp() {
    let fixture = Fixture::new();
    let journal = crate::core::journal::Journal::open(fixture.source.join("journal")).unwrap();
    fixture.write("a", b"a");
    let contract = contract(vec![mapping("a", "out")]);
    let review = fixture.review(&contract).unwrap();
    let receipt = review.recipient_preview().unwrap();
    let envelope = package::Envelope::new(receipt.clone(), None);
    let path = fixture.destination.join("cancelled.zip");
    let tracked = package::journaled_export(
        &journal,
        std::slice::from_ref(&fixture.source),
        &path,
        envelope.package_id(["out"]).unwrap(),
        &fixture.cancelled,
        || {
            package::publish_package(
                &path,
                &review.destination,
                &envelope,
                receipt.files(),
                |writer| {
                    writer.add(&receipt.files()[0], |out| out.write_all(b"a"))?;
                    fixture.cancelled.store(true, Ordering::Relaxed);
                    Ok(())
                },
                &fixture.cancelled,
            )
        },
    )
    .unwrap();
    assert!(tracked.result.is_err());
    assert!(tracked.journal_error.is_none());
    assert_eq!(
        journal
            .get(&tracked.operation_id)
            .unwrap()
            .finish
            .unwrap()
            .outcome,
        crate::core::journal::OperationOutcome::Cancelled
    );
    assert_eq!(fs::read_dir(&fixture.destination).unwrap().count(), 0);
    assert_eq!(fs::read(fixture.source.join("a")).unwrap(), b"a");
}

fn delta_fixture(
    fixture: &Fixture,
    journal: &crate::core::journal::Journal,
) -> (PublishedDelivery, PublishedDelivery) {
    fixture.write("same", b"same");
    fixture.write("change", b"before");
    fixture.write("remove", b"remove");
    let initial = contract(vec![
        mapping("same", "same"),
        mapping("change", "change"),
        mapping("remove", "remove"),
    ]);
    let base = export(fixture, &initial, "base.zip", journal);

    fixture.write("change", b"after");
    fixture.write("add", b"addition");
    let next = contract(vec![
        mapping("same", "same"),
        mapping("change", "change"),
        mapping("add", "add"),
    ]);
    let prepared = DeltaReview::prepare(
        fixture.review(&next).unwrap(),
        "delta.zip",
        &base.path,
        Some(&base.receipt_id),
        &fixture.cancelled,
    )
    .unwrap();
    assert_eq!(
        prepared
            .changes()
            .iter()
            .map(|item| (&*item.path, item.kind))
            .collect::<Vec<_>>(),
        [
            ("add", DeltaChangeKind::Added),
            ("change", DeltaChangeKind::Changed),
            ("remove", DeltaChangeKind::Removed),
        ]
    );
    let tracked = prepared
        .approve_and_export(
            ReviewAcknowledgement::default(),
            journal,
            &fixture.cancelled,
        )
        .unwrap();
    assert!(tracked.recorded());
    (base, tracked.result.unwrap())
}

#[test]
fn delta_rebuilds_full_delivery_without_modifying_inputs() {
    let fixture = Fixture::new();
    let journal = crate::core::journal::Journal::open(fixture.source.join("journal")).unwrap();
    let (base, delta) = delta_fixture(&fixture, &journal);
    let base_bytes = fs::read(&base.path).unwrap();
    let delta_bytes = fs::read(&delta.path).unwrap();
    let mut zip = zip::ZipArchive::new(io::Cursor::new(&delta_bytes)).unwrap();
    assert_eq!(zip.len(), 3);
    assert!(zip.by_name("files/same").is_err());
    assert!(zip.by_name("files/remove").is_err());

    let target_path = fixture.destination.join("applied.zip");
    let plan = DeltaApplication::review(&base.path, &delta.path, &target_path, &fixture.cancelled)
        .unwrap();
    assert_eq!(plan.target().id().unwrap(), delta.receipt_id);
    let applied = plan
        .apply(&journal, &fixture.cancelled)
        .unwrap()
        .result
        .unwrap();
    let verified =
        verify_delivery(&applied.path, Some(&delta.receipt_id), &fixture.cancelled).unwrap();
    assert!(verified.verified());
    assert_eq!(
        verified
            .receipt
            .files()
            .iter()
            .map(|file| file.path.as_str())
            .collect::<Vec<_>>(),
        ["add", "change", "same"]
    );
    assert_eq!(fs::read(&base.path).unwrap(), base_bytes);
    assert_eq!(fs::read(&delta.path).unwrap(), delta_bytes);
}

#[test]
fn delta_rejects_wrong_baseline_and_late_output_conflict() {
    let fixture = Fixture::new();
    let journal = crate::core::journal::Journal::open(fixture.source.join("journal")).unwrap();
    let (base, delta) = delta_fixture(&fixture, &journal);
    let different = export(
        &fixture,
        &contract(vec![mapping("same", "same")]),
        "other.zip",
        &journal,
    );
    let output = fixture.destination.join("result.zip");
    assert!(
        DeltaApplication::review(&different.path, &delta.path, &output, &fixture.cancelled)
            .is_err()
    );
    let plan =
        DeltaApplication::review(&base.path, &delta.path, &output, &fixture.cancelled).unwrap();
    fs::write(&output, b"existing").unwrap();
    assert!(
        plan.apply(&journal, &fixture.cancelled)
            .unwrap()
            .result
            .is_err()
    );
    assert_eq!(fs::read(&output).unwrap(), b"existing");
}

#[test]
fn delta_rechecks_removed_content_and_discards_late_corruption() {
    let fixture = Fixture::new();
    let journal = crate::core::journal::Journal::open(fixture.source.join("journal")).unwrap();
    let (base, delta) = delta_fixture(&fixture, &journal);
    let setup = || {
        let path = fixture.destination.join("result.zip");
        let plan =
            DeltaApplication::review(&base.path, &delta.path, &path, &fixture.cancelled).unwrap();
        (path, plan)
    };
    let (output, plan) = setup();
    let baseline = verify_delivery(&base.path, None, &fixture.cancelled)
        .unwrap()
        .receipt;
    let delta_zip = package::OpenPackage::open(&delta.path, &fixture.cancelled).unwrap();
    let envelope = delta_zip.package.envelope.clone();
    delta_zip.verify_handle().unwrap();
    write_package(
        &delta.path,
        &envelope,
        &[("add", b"bad-data"), ("change", b"after")],
    );
    assert!(
        plan.apply(&journal, &fixture.cancelled)
            .unwrap()
            .result
            .is_err()
    );
    assert!(!output.exists());
    assert_eq!(fs::read_dir(&fixture.destination).unwrap().count(), 2);

    write_package(
        &delta.path,
        &envelope,
        &[("add", b"addition"), ("change", b"after")],
    );
    let (output, plan) = setup();
    write_package(
        &base.path,
        &package::Envelope::new(baseline, None),
        &[
            ("same", b"same"),
            ("change", b"before"),
            ("remove", b"edited"),
        ],
    );
    assert!(plan.apply(&journal, &fixture.cancelled).is_err());
    assert!(!output.exists());
    assert_eq!(fs::read_dir(&fixture.destination).unwrap().count(), 2);
}

#[test]
fn interrupted_journal_is_reconciled_only_with_expected_verified_package() {
    use crate::core::journal::{Journal, OperationOutcome};

    let fixture = Fixture::new();
    let journal = Journal::open(fixture.source.join("journal")).unwrap();
    fixture.write("source", b"a");
    let receipt = fixture
        .review(&contract(vec![mapping("source", "out")]))
        .unwrap()
        .recipient_preview()
        .unwrap();
    let envelope = package::Envelope::new(receipt, None);
    let path = fixture.destination.join("retry.zip");
    let id = journal
        .begin_delivery_publication(
            std::slice::from_ref(&fixture.source),
            &path,
            envelope.package_id(["out"]).unwrap(),
        )
        .unwrap();
    assert!(
        recover_delivery_publication(&journal, &id, &fixture.cancelled)
            .unwrap()
            .is_none()
    );
    assert!(journal.get(&id).unwrap().unresolved());

    write_package(&path, &envelope, &[("out", b"x")]);
    assert!(recover_delivery_publication(&journal, &id, &fixture.cancelled).is_err());
    assert!(journal.get(&id).unwrap().unresolved());

    write_package(&path, &envelope, &[("out", b"a"), ("extra", b"x")]);
    assert!(recover_delivery_publication(&journal, &id, &fixture.cancelled).is_err());
    assert!(journal.get(&id).unwrap().unresolved());

    write_package(&path, &envelope, &[("out", b"a")]);
    let recovered = recover_delivery_publication(&journal, &id, &fixture.cancelled)
        .unwrap()
        .unwrap();
    assert_eq!(recovered.receipt_id, envelope.receipt.id().unwrap());
    assert_eq!(
        journal.get(&id).unwrap().finish.unwrap().outcome,
        OperationOutcome::Completed
    );
}

#[test]
fn incomplete_scan_requires_explicit_acknowledgement_even_without_findings() {
    let fixture = Fixture::new();
    fixture.write("image.bin", [0, 255]);
    let contract = contract(vec![mapping("image.bin", "image.bin")]);
    let review = fixture.review(&contract).unwrap();
    assert!(review.manifest()[0].incomplete_scan());
    assert!(review.manifest()[0].findings.is_empty());
    assert!(
        review
            .approve(
                ReviewAcknowledgement {
                    findings: true,
                    incomplete_scan: false
                },
                &fixture.cancelled
            )
            .is_err()
    );
    assert!(
        fixture
            .review(&contract)
            .unwrap()
            .approve(
                ReviewAcknowledgement {
                    findings: false,
                    incomplete_scan: true
                },
                &fixture.cancelled,
            )
            .is_ok()
    );
}

#[test]
fn office_pdf_and_jpeg_metadata_report_markers_without_values() {
    use std::io::Write;
    let fixture = Fixture::new();
    fixture.write(
        "file.pdf",
        b"%PDF-1.7 /Author (private value) /EmbeddedFile",
    );
    fixture.write("photo.jpg", b"\xff\xd8Exif\0\0private value");
    let path = fixture.source.join("file.docx");
    let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("word/comments.xml", options).unwrap();
    zip.write_all(b"private value").unwrap();
    zip.start_file("word/_rels/document.xml.rels", options)
        .unwrap();
    zip.write_all(
        br#"<Relationship TargetMode="External" Target="https://example.test/private"/>"#,
    )
    .unwrap();
    zip.finish().unwrap();

    let contract = contract(vec![
        mapping("file.pdf", "file.pdf"),
        mapping("photo.jpg", "photo.jpg"),
        mapping("file.docx", "file.docx"),
    ]);
    let review = fixture.review(&contract).unwrap();
    let entries = review.manifest();
    for entry in entries {
        assert!(entry.incomplete_scan());
        assert!(
            entry
                .findings
                .iter()
                .any(|finding| finding.kind == FindingKind::DocumentMetadata)
        );
    }
    assert!(
        entries[0]
            .findings
            .iter()
            .any(|finding| finding.kind == FindingKind::EmbeddedContent)
    );
    assert!(
        entries[2]
            .findings
            .iter()
            .any(|finding| finding.kind == FindingKind::ExternalDependency)
    );
    let report = serde_json::to_string(entries).unwrap();
    assert!(!report.contains("private value"));
    assert!(!report.contains("example.test/private"));
}

#[test]
fn detached_receipt_signature_requires_the_independent_sender_key() {
    use ed25519_dalek::{Signer, SigningKey};
    let fixture = Fixture::new();
    fixture.write("original", b"hello");
    let review = fixture
        .review(&contract(vec![mapping("original", "out")]))
        .unwrap();
    let receipt = review.recipient_preview().unwrap();
    let key = SigningKey::from_bytes(&[17; 32]);
    let other = SigningKey::from_bytes(&[18; 32]);
    let message = [
        b"FileWorks delivery receipt v1\0".as_slice(),
        &receipt.to_json().unwrap(),
    ]
    .concat();
    let hex = |bytes: &[u8]| {
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let signature = hex(&key.sign(&message).to_bytes());
    assert!(
        receipt
            .verify_sender_signature(&hex(&key.verifying_key().to_bytes()), &signature)
            .is_ok()
    );
    assert!(
        receipt
            .verify_sender_signature(&hex(&other.verifying_key().to_bytes()), &signature)
            .is_err()
    );
}

#[test]
fn crash_recovery_subprocess_fixture() {
    let Some(root) = std::env::var_os("FILEWORKS_DELIVERY_CRASH_FIXTURE") else {
        return;
    };
    let root = PathBuf::from(root);
    let source = root.join("source");
    let destination = root.join("destination");
    let journal = crate::core::journal::Journal::open(root.join("journal")).unwrap();
    let cancel = AtomicBool::new(false);
    let review = review_delivery(
        &contract(vec![mapping("one.txt", "one.txt")]),
        &source,
        &destination,
        &cancel,
    )
    .unwrap();
    let receipt = review.recipient_preview().unwrap();
    let envelope = package::Envelope::new(receipt.clone(), None);
    let target = destination.join("after-crash.zip");
    journal
        .begin_delivery_publication(
            &[source],
            &target,
            envelope.package_id(["one.txt"]).unwrap(),
        )
        .unwrap();
    package::publish_package(
        &target,
        &review.destination,
        &envelope,
        receipt.files(),
        |writer| writer.add(&receipt.files()[0], |out| out.write_all(b"one")),
        &cancel,
    )
    .unwrap();
    std::process::exit(71);
}

#[test]
fn process_exit_after_publish_can_be_reconciled_after_restart() {
    let fixture = Fixture::new();
    fixture.write("one.txt", b"one");
    let root = fixture.source.parent().unwrap();
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "modules::delivery_guard::tests::crash_recovery_subprocess_fixture",
        ])
        .env("FILEWORKS_DELIVERY_CRASH_FIXTURE", root)
        .output()
        .unwrap();
    assert_eq!(
        child.status.code(),
        Some(71),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr)
    );
    let journal = crate::core::journal::Journal::open(root.join("journal")).unwrap();
    let pending = journal.entries().unwrap();
    assert_eq!(pending.len(), 1);
    assert!(pending[0].unresolved());
    let recovered =
        recover_delivery_publication(&journal, &pending[0].start.id, &fixture.cancelled)
            .unwrap()
            .unwrap();
    assert_eq!(recovered.path, fixture.destination.join("after-crash.zip"));
}

#[test]
fn fileflow_copy_delivery_and_delta_integration() {
    use crate::core::{journal::Journal, storage::ScanCancellation};
    use crate::modules::fileflow::{
        Action, Trigger, Workflow, preview::preview_workflow, safety::ApprovalInbox,
    };
    let fixture = Fixture::new();
    let root = fixture.source.parent().unwrap();
    let inbox_dir = root.join("staging-input");
    fs::create_dir(&inbox_dir).unwrap();
    let journal = Journal::open(root.join("journal")).unwrap();
    let cancellation = ScanCancellation::new();
    let approval = ReviewAcknowledgement {
        findings: false,
        incomplete_scan: true,
    };
    let mib = std::env::var("FILEWORKS_INTEGRATION_SAMPLE_MIB")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|mib| (1..=32).contains(mib))
        .unwrap_or(1);
    let chunk = vec![b'a'; mib * 1024 * 1024];
    fs::write(inbox_dir.join("incoming.txt"), &chunk).unwrap();
    fixture.write("small.txt", b"baseline");
    let workflow = Workflow {
        name: "Stage delivery input".into(),
        trigger: Trigger::Manual {},
        conditions: vec![],
        actions: vec![Action::Copy {
            destination: "published.txt".into(),
        }],
    };
    let preview = preview_workflow(
        &workflow,
        &inbox_dir,
        "incoming.txt",
        &fixture.source,
        cancellation.clone(),
    )
    .unwrap();
    let mut inbox = ApprovalInbox::default();
    let id = inbox.submit_copy(&preview, chunk.len() as u64).unwrap();
    assert!(
        fixture
            .source
            .join("published.txt")
            .try_exists()
            .is_ok_and(|exists| !exists)
    );
    let copy = inbox
        .approve(id)
        .unwrap()
        .execute_with_cancellation(&journal, &cancellation)
        .unwrap();
    assert!(copy.recorded());
    let copy = copy.result.unwrap();
    assert_eq!(copy.bytes_copied, chunk.len() as u64);
    assert!(inbox.approve(id).is_err());
    drop(chunk);

    let contract = contract(vec![
        mapping("published.txt", "published.txt"),
        mapping("small.txt", "small.txt"),
    ]);
    let full = DeliveryExport::prepare(fixture.review(&contract).unwrap(), "first.zip")
        .unwrap()
        .approve_and_export(approval, &journal, &fixture.cancelled)
        .unwrap()
        .result
        .unwrap();
    fixture.write("small.txt", b"updated");
    let delta = DeltaReview::prepare(
        fixture.review(&contract).unwrap(),
        "patch.zip",
        &full.path,
        Some(&full.receipt_id),
        &fixture.cancelled,
    )
    .unwrap();
    assert_eq!(delta.changes().len(), 1);
    assert_eq!(delta.changes()[0].path, "small.txt");
    let delta = delta
        .approve_and_export(approval, &journal, &fixture.cancelled)
        .unwrap()
        .result
        .unwrap();
    let target = fixture.destination.join("final.zip");
    let update =
        DeltaApplication::review(&full.path, &delta.path, &target, &fixture.cancelled).unwrap();
    let result = update
        .apply(&journal, &fixture.cancelled)
        .unwrap()
        .result
        .unwrap();
    assert_eq!(result.receipt_id, delta.receipt_id);
    assert!(
        verify_delivery(&result.path, Some(&delta.receipt_id), &fixture.cancelled)
            .unwrap()
            .verified()
    );
    assert!(
        verify_delivery(&full.path, Some(&full.receipt_id), &fixture.cancelled)
            .unwrap()
            .verified()
    );
}
