use fileonaut::core::hashing::HashAlgorithm;
use fileonaut::core::scanner::ScanOptions;
use fileonaut::core::storage::{
    AssessmentUnavailable, CapacityAssessment, DuplicateAssessment, RecommendationKind,
    ScanCancellation, ScanLimits, SpaceScope, StorageAdvice, VolumeSpace, analyze_directory,
    assess_capacity_health, assess_duplicate_health, build_storage_advice,
    find_advanced_duplicates,
};
use serde_json::Value;
use std::fs;
use tempfile::tempdir;

fn capacity(free: u64) -> Result<CapacityAssessment, AssessmentUnavailable> {
    assess_capacity_health(&VolumeSpace {
        total_bytes: 1000,
        free_bytes: free,
        available_bytes: free,
        scope: SpaceScope::Filesystem,
    })
}

fn inventory(with_duplicates: bool) -> Result<DuplicateAssessment, AssessmentUnavailable> {
    let root = tempdir().unwrap();

    fs::write(root.path().join("private-a.txt"), b"hello").unwrap();

    let second: &[u8] = if with_duplicates {
        b"hello"
    } else {
        b"different"
    };

    fs::write(root.path().join("private-b.txt"), second).unwrap();

    let root = fs::canonicalize(root.path()).unwrap();
    let cancellation = ScanCancellation::new();

    let directory = analyze_directory(&root, ScanLimits::default(), &cancellation).unwrap();

    let duplicates = find_advanced_duplicates(
        &[root],
        &ScanOptions::default(),
        ScanLimits::default(),
        HashAlgorithm::Blake3,
        &cancellation,
    )
    .unwrap();

    assess_duplicate_health(&directory, &duplicates)
}

fn export(advice: &StorageAdvice) -> Value {
    serde_json::from_str(&advice.export_json().unwrap()).unwrap()
}

#[test]
fn low_capacity_generates_review_recommendation() {
    let advice = build_storage_advice(capacity(50), inventory(false));

    assert_eq!(
        advice.recommendations()[0],
        RecommendationKind::ReviewLowCapacity,
    );
}

#[test]
fn below_target_capacity_recommends_review() {
    let advice = build_storage_advice(capacity(180), inventory(false));

    assert_eq!(
        advice.recommendations()[0],
        RecommendationKind::ReviewAvailableSpace,
    );
}

#[test]
fn adequate_capacity_does_not_generate_low_space_warning() {
    let advice = build_storage_advice(capacity(200), inventory(false));

    assert_eq!(
        advice.recommendations()[0],
        RecommendationKind::CapacityAdequate,
    );
}

#[test]
fn exact_duplicates_generate_review_recommendation() {
    let advice = build_storage_advice(capacity(500), inventory(true));

    assert_eq!(
        advice.recommendations()[1],
        RecommendationKind::ReviewExactDuplicates,
    );

    assert_eq!(advice.duplicates.unwrap().redundant_logical_bytes, 5,);
}

#[test]
fn no_duplicates_does_not_generate_cleanup_recommendation() {
    let advice = build_storage_advice(capacity(500), inventory(false));

    assert_eq!(
        advice.recommendations()[1],
        RecommendationKind::NoKnownRedundancy,
    );
}

#[test]
fn unavailable_assessments_do_not_generate_false_scores() {
    let advice = build_storage_advice(
        Err(AssessmentUnavailable::QuotaAmbiguous),
        Err(AssessmentUnavailable::IncompleteInventory),
    );

    assert_eq!(
        advice.recommendations(),
        vec![
            RecommendationKind::CapacityAssessmentUnavailable,
            RecommendationKind::DuplicateAssessmentUnavailable,
        ],
    );

    let json = export(&advice);

    assert_eq!(json["capacity"]["available"], false);
    assert_eq!(json["duplicates"]["available"], false);
    assert!(json["capacity"].get("score").is_none());
    assert!(json["duplicates"].get("score").is_none());
}

#[test]
fn capacity_and_duplicate_assessments_remain_independent() {
    let advice = build_storage_advice(Err(AssessmentUnavailable::InvalidCapacity), inventory(true));

    assert_eq!(
        advice.recommendations(),
        vec![
            RecommendationKind::CapacityAssessmentUnavailable,
            RecommendationKind::ReviewExactDuplicates,
        ],
    );
}

#[test]
fn export_contains_versioned_schema_and_limitations() {
    let advice = build_storage_advice(capacity(500), inventory(true));

    let json = export(&advice);

    assert_eq!(json["schema_version"], 1);
    assert_eq!(json["report_type"], "fileworks_storage_assessment",);

    assert_eq!(json["limitations"]["hardware_health_assessment"], false,);

    assert_eq!(json["limitations"]["cleanup_authorization"], false,);

    assert_eq!(json["limitations"]["guaranteed_physical_savings"], false,);
}

#[test]
fn export_preserves_unavailable_reason_codes() {
    for (reason, expected) in [
        (AssessmentUnavailable::InvalidCapacity, "invalid_capacity"),
        (AssessmentUnavailable::QuotaAmbiguous, "quota_ambiguous"),
        (
            AssessmentUnavailable::IncompleteInventory,
            "incomplete_inventory",
        ),
        (AssessmentUnavailable::EmptyInventory, "empty_inventory"),
        (AssessmentUnavailable::ScopeMismatch, "scope_mismatch"),
        (
            AssessmentUnavailable::InconsistentInventory,
            "inconsistent_inventory",
        ),
    ] {
        let advice = build_storage_advice(Err(reason), Err(reason));

        let json = export(&advice);

        assert_eq!(json["capacity"]["reason"], expected);
        assert_eq!(json["duplicates"]["reason"], expected);
    }
}

#[test]
fn export_omits_private_paths_and_file_hashes() {
    let mut duplicates = inventory(true).unwrap();

    duplicates.root = duplicates.root.join("private-secret-directory");

    let advice = build_storage_advice(capacity(500), Ok(duplicates));

    let text = advice.export_json().unwrap();
    let json = export(&advice);

    assert!(!text.contains("private-secret-directory"));
    assert!(!text.contains("private-a.txt"));
    assert!(!text.contains("private-b.txt"));

    assert!(!text.contains(blake3::hash(b"hello").to_hex().as_str()));

    assert_eq!(json["privacy"]["includes_file_paths"], false,);

    assert_eq!(json["privacy"]["includes_file_hashes"], false,);
}

#[test]
fn export_preserves_large_integer_precision() {
    let capacity = assess_capacity_health(&VolumeSpace {
        total_bytes: u64::MAX,
        free_bytes: u64::MAX,
        available_bytes: u64::MAX,
        scope: SpaceScope::Filesystem,
    });

    // Synthetic large inventory to test serialization.
    let mut duplicates = inventory(true).unwrap();

    duplicates.inventory_logical_bytes = u128::from(u64::MAX) + 1;

    let advice = build_storage_advice(capacity, Ok(duplicates));

    let json = export(&advice);

    assert_eq!(json["capacity"]["total_bytes"], "18446744073709551615",);

    assert_eq!(
        json["duplicates"]["inventory_logical_bytes"],
        "18446744073709551616",
    );
}

#[test]
fn export_is_deterministic_and_preserves_report() {
    let advice = build_storage_advice(capacity(500), inventory(true));

    let before = advice.clone();

    assert_eq!(advice.export_json().unwrap(), advice.export_json().unwrap(),);

    assert_eq!(advice, before);
}

#[test]
fn unrequested_assessments_have_explicit_export_reason() {
    use fileonaut::core::storage::{AssessmentUnavailable, build_storage_advice};

    let advice = build_storage_advice(
        Err(AssessmentUnavailable::NotRequested),
        Err(AssessmentUnavailable::NotRequested),
    );

    let report: serde_json::Value = serde_json::from_str(&advice.export_json().unwrap()).unwrap();

    for section in ["capacity", "duplicates"] {
        assert_eq!(report[section]["available"], false);

        assert_eq!(report[section]["reason"], "not_requested");

        assert!(report[section].get("score").is_none());
    }
}

#[test]
fn unrequested_assessments_generate_no_recommendations() {
    use fileonaut::core::storage::{AssessmentUnavailable, build_storage_advice};

    let advice = build_storage_advice(
        Err(AssessmentUnavailable::NotRequested),
        Err(AssessmentUnavailable::NotRequested),
    );

    assert!(advice.recommendations().is_empty());

    let report: serde_json::Value = serde_json::from_str(&advice.export_json().unwrap()).unwrap();

    assert_eq!(report["recommendations"], serde_json::json!([]));
}

#[test]
fn requested_unavailable_assessments_preserve_recommendations() {
    use fileonaut::core::storage::{
        AssessmentUnavailable, RecommendationKind, build_storage_advice,
    };

    let capacity_only = build_storage_advice(
        Err(AssessmentUnavailable::QuotaAmbiguous),
        Err(AssessmentUnavailable::NotRequested),
    );

    assert_eq!(
        capacity_only.recommendations(),
        vec![RecommendationKind::CapacityAssessmentUnavailable]
    );

    let duplicates_only = build_storage_advice(
        Err(AssessmentUnavailable::NotRequested),
        Err(AssessmentUnavailable::IncompleteInventory),
    );

    assert_eq!(
        duplicates_only.recommendations(),
        vec![RecommendationKind::DuplicateAssessmentUnavailable]
    );
}
