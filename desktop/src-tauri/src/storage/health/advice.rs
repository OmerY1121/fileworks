use super::{DuplicateInputs, HEALTH_GATE, advice_json, error_text, probe_capacity};
use crate::storage::validate_job_id;
use fileonaut::core::storage::{
    AssessmentUnavailable, CapacityAssessment, DuplicateAssessment, RecommendationKind,
    StorageAdvice, build_storage_advice,
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct VolumeRequest {
    root: String,
    mount_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DuplicateRequest {
    directory_job_id: String,
    duplicate_job_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AdviceRequest {
    volume: Option<VolumeRequest>,
    duplicates: Option<DuplicateRequest>,
}

impl AdviceRequest {
    fn validate(&self) -> Result<(), String> {
        if self.volume.is_none() && self.duplicates.is_none() {
            return Err("At least one assessment is required".into());
        }

        if self
            .volume
            .as_ref()
            .is_some_and(|volume| volume.root.trim().is_empty())
        {
            return Err("Invalid volume root".into());
        }

        if let Some(volume) = &self.volume {
            crate::storage::validate_volume_request(&volume.root, volume.mount_id.as_deref())?;
        }

        if let Some(selection) = &self.duplicates {
            validate_job_id(&selection.directory_job_id)?;
            validate_job_id(&selection.duplicate_job_id)?;
        }

        Ok(())
    }
}

fn compose_advice(
    capacity: Option<Result<CapacityAssessment, AssessmentUnavailable>>,
    duplicates: Option<Result<DuplicateAssessment, AssessmentUnavailable>>,
) -> StorageAdvice {
    build_storage_advice(
        capacity.unwrap_or(Err(AssessmentUnavailable::NotRequested)),
        duplicates.unwrap_or(Err(AssessmentUnavailable::NotRequested)),
    )
}

fn build_report(request: &AdviceRequest) -> Result<StorageAdvice, String> {
    request.validate()?;
    let _lease = if request.duplicates.is_some() {
        Some(crate::storage::coordination::duplicates(false)?)
    } else {
        None
    };

    let inputs = request
        .duplicates
        .as_ref()
        .map(|selection| {
            DuplicateInputs::capture(&selection.directory_job_id, &selection.duplicate_job_id)
        })
        .transpose()?;

    let capacity = request
        .volume
        .as_ref()
        .map(|volume| probe_capacity(&volume.root, volume.mount_id.as_deref()))
        .transpose()?;

    let duplicates = inputs.as_ref().map(DuplicateInputs::assess);

    if let (Some(inputs), Some(selection)) = (&inputs, &request.duplicates) {
        let current =
            DuplicateInputs::capture(&selection.directory_job_id, &selection.duplicate_job_id)?;

        inputs.ensure_current(&current)?;
    }

    Ok(compose_advice(capacity, duplicates))
}

fn priority(kind: RecommendationKind) -> &'static str {
    match kind {
        RecommendationKind::ReviewLowCapacity => "high",

        RecommendationKind::ReviewAvailableSpace | RecommendationKind::ReviewExactDuplicates => {
            "medium"
        }

        RecommendationKind::CapacityAdequate
        | RecommendationKind::NoKnownRedundancy
        | RecommendationKind::CapacityAssessmentUnavailable
        | RecommendationKind::DuplicateAssessmentUnavailable => "information",
    }
}

fn recommendation_response(advice: &StorageAdvice) -> Result<Value, String> {
    let recommendations: Vec<_> = advice
        .recommendations()
        .into_iter()
        .map(|kind| {
            json!({
                "kind": kind,
                "priority": priority(kind),
                "automatic_action": false,
            })
        })
        .collect();

    Ok(json!({
        "report": advice_json(advice)?,
        "prioritized_recommendations": recommendations,
        "advisory_only": true,
        "cleanup_authorization": false,
    }))
}

#[tauri::command]
pub async fn storage_health_recommendations(request: AdviceRequest) -> Result<Value, String> {
    request.validate()?;
    let permit = HEALTH_GATE.enter()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _permit = permit;

        let advice = build_report(&request)?;

        recommendation_response(&advice)
    })
    .await
    .map_err(error_text)?
}

#[tauri::command]
pub async fn storage_health_export(request: AdviceRequest) -> Result<String, String> {
    request.validate()?;
    let permit = HEALTH_GATE.enter()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _permit = permit;

        let advice = build_report(&request)?;

        // Return the privacy-preserving Core JSON.
        // Do not accept arbitrary output paths from the frontend.
        advice.export_json().map_err(error_text)
    })
    .await
    .map_err(error_text)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use fileonaut::core::storage::{
        ScoreLevel, SpaceScope, StorageScore, VolumeSpace, assess_capacity_health,
    };
    use std::path::PathBuf;

    fn capacity(available: u64) -> Result<CapacityAssessment, AssessmentUnavailable> {
        assess_capacity_health(&VolumeSpace {
            total_bytes: 1000,
            free_bytes: available,
            available_bytes: available,
            scope: SpaceScope::Filesystem,
        })
    }

    fn duplicates() -> Result<DuplicateAssessment, AssessmentUnavailable> {
        Ok(DuplicateAssessment {
            score: StorageScore {
                points: 50,
                level: ScoreLevel::NeedsAttention,
            },
            root: PathBuf::from("private-inventory-location"),
            inventory_logical_bytes: 1000,
            redundant_logical_bytes: 150,
            redundant_percent: 15.0,
            duplicate_groups: 1,
        })
    }

    #[test]
    fn empty_assessment_request_is_rejected() {
        let request: AdviceRequest = serde_json::from_value(json!({})).unwrap();

        assert!(request.validate().is_err());
    }

    #[test]
    fn client_cannot_supply_forged_assessment_values() {
        let request = serde_json::from_value::<AdviceRequest>(json!({
            "capacityScore": 100,
            "redundantBytes": "1000000000"
        }));

        assert!(request.is_err());

        let nested = serde_json::from_value::<AdviceRequest>(json!({
            "volume": {
                "root": "example",
                "availableBytes": "1000"
            }
        }));

        assert!(nested.is_err());
    }

    #[test]
    fn invalid_session_identifier_is_rejected() {
        let request: AdviceRequest = serde_json::from_value(json!({
            "duplicates": {
                "directoryJobId": "../invalid",
                "duplicateJobId": "duplicates-1"
            }
        }))
        .unwrap();

        assert!(request.validate().is_err());
    }

    #[test]
    fn capacity_only_assessment_is_supported() {
        let advice = compose_advice(Some(capacity(300)), None);

        let response = recommendation_response(&advice).unwrap();

        assert_eq!(response["report"]["capacity"]["score"], 100);
        assert_eq!(response["report"]["duplicates"]["reason"], "not_requested");
    }

    #[test]
    fn duplicate_only_assessment_is_supported() {
        let advice = compose_advice(None, Some(duplicates()));

        let response = recommendation_response(&advice).unwrap();

        assert_eq!(response["report"]["capacity"]["reason"], "not_requested");

        assert_eq!(response["report"]["duplicates"]["score"], 50);
    }

    #[test]
    fn assessment_scores_remain_independent() {
        let advice = compose_advice(Some(capacity(50)), Some(duplicates()));

        let response = recommendation_response(&advice).unwrap();

        assert_eq!(response["report"]["capacity"]["score"], 25);
        assert_eq!(response["report"]["duplicates"]["score"], 50);

        assert_eq!(
            response["report"]["limitations"]["assessment_scopes_are_independent"],
            true
        );

        assert!(response["report"].get("combined_score").is_none());
    }

    #[test]
    fn unavailable_assessment_is_distinct_from_not_requested() {
        let advice = compose_advice(None, Some(Err(AssessmentUnavailable::IncompleteInventory)));

        let report = advice_json(&advice).unwrap();

        assert_eq!(report["capacity"]["reason"], "not_requested");

        assert_eq!(report["duplicates"]["reason"], "incomplete_inventory");
    }

    #[test]
    fn recommendation_priority_mapping_is_stable() {
        for (kind, expected) in [
            (RecommendationKind::ReviewLowCapacity, "high"),
            (RecommendationKind::ReviewAvailableSpace, "medium"),
            (RecommendationKind::ReviewExactDuplicates, "medium"),
            (RecommendationKind::CapacityAdequate, "information"),
            (RecommendationKind::NoKnownRedundancy, "information"),
            (
                RecommendationKind::CapacityAssessmentUnavailable,
                "information",
            ),
            (
                RecommendationKind::DuplicateAssessmentUnavailable,
                "information",
            ),
        ] {
            assert_eq!(priority(kind), expected);
        }
    }

    #[test]
    fn export_preserves_privacy_and_schema() {
        let advice = compose_advice(Some(capacity(300)), Some(duplicates()));

        let export = advice.export_json().unwrap();

        let report: Value = serde_json::from_str(&export).unwrap();

        assert_eq!(report["schema_version"], 1);
        assert_eq!(report["report_type"], "fileworks_storage_assessment");

        assert_eq!(report["privacy"]["includes_file_paths"], false);

        assert_eq!(report["privacy"]["includes_file_hashes"], false);

        assert!(!export.contains("private-inventory-location"));

        assert_eq!(report["limitations"]["guaranteed_physical_savings"], false);
    }

    #[test]
    fn recommendation_response_matches_export_and_cannot_authorize_cleanup() {
        let advice = compose_advice(Some(capacity(50)), Some(duplicates()));

        let response = recommendation_response(&advice).unwrap();

        let export: Value = serde_json::from_str(&advice.export_json().unwrap()).unwrap();

        assert_eq!(response["report"], export);
        assert_eq!(response["advisory_only"], true);
        assert_eq!(response["cleanup_authorization"], false);

        let recommendations = response["prioritized_recommendations"].as_array().unwrap();

        assert_eq!(recommendations.len(), 2);
        assert_eq!(recommendations[0]["priority"], "high");
        assert_eq!(recommendations[1]["priority"], "medium");

        for recommendation in recommendations {
            assert_eq!(recommendation["automatic_action"], false);
        }
    }

    #[test]
    fn capacity_only_omits_unrequested_duplicate_recommendation() {
        let advice = compose_advice(Some(capacity(300)), None);

        let response = recommendation_response(&advice).unwrap();

        let recommendations = response["prioritized_recommendations"].as_array().unwrap();

        assert_eq!(recommendations.len(), 1);
        assert_eq!(recommendations[0]["kind"], "capacity_adequate");

        assert_eq!(response["report"]["duplicates"]["reason"], "not_requested");

        assert_eq!(
            response["report"]["recommendations"],
            json!(["capacity_adequate"])
        );
    }

    #[test]
    fn duplicate_only_omits_unrequested_capacity_recommendation() {
        let advice = compose_advice(None, Some(duplicates()));

        let response = recommendation_response(&advice).unwrap();

        let recommendations = response["prioritized_recommendations"].as_array().unwrap();

        assert_eq!(recommendations.len(), 1);

        assert_eq!(recommendations[0]["kind"], "review_exact_duplicates");

        assert_eq!(recommendations[0]["priority"], "medium");

        assert_eq!(response["report"]["capacity"]["reason"], "not_requested");
    }

    #[test]
    fn requested_unavailable_assessment_remains_visible() {
        let advice = compose_advice(None, Some(Err(AssessmentUnavailable::IncompleteInventory)));

        let response = recommendation_response(&advice).unwrap();

        let recommendations = response["prioritized_recommendations"].as_array().unwrap();

        assert_eq!(recommendations.len(), 1);

        assert_eq!(
            recommendations[0]["kind"],
            "duplicate_assessment_unavailable"
        );

        assert_eq!(recommendations[0]["automatic_action"], false);

        assert_eq!(
            response["report"]["duplicates"]["reason"],
            "incomplete_inventory"
        );

        assert!(response["report"]["duplicates"].get("score").is_none());

        assert_eq!(response["cleanup_authorization"], false);
    }

    #[test]
    fn report_builder_rejects_invalid_requests_before_assessment() {
        for payload in [
            json!({}),
            json!({
                "volume": {
                    "root": "   "
                }
            }),
            json!({
                "duplicates": {
                    "directoryJobId": "../invalid",
                    "duplicateJobId": "duplicates-1"
                }
            }),
        ] {
            let request: AdviceRequest = serde_json::from_value(payload).unwrap();

            assert!(build_report(&request).is_err());
        }
    }
}
