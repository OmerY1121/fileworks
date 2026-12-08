use super::{
    AssessmentUnavailable, CapacityAssessment, DuplicateAssessment, ScoreLevel, TARGET_FREE_PERCENT,
};
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RecommendationKind {
    ReviewLowCapacity,
    ReviewAvailableSpace,
    CapacityAdequate,
    ReviewExactDuplicates,
    NoKnownRedundancy,
    CapacityAssessmentUnavailable,
    DuplicateAssessmentUnavailable,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StorageAdvice {
    pub capacity: Result<CapacityAssessment, AssessmentUnavailable>,
    pub duplicates: Result<DuplicateAssessment, AssessmentUnavailable>,
}

impl StorageAdvice {
    pub fn recommendations(&self) -> Vec<RecommendationKind> {
        let capacity = match &self.capacity {
            Ok(value) if value.score.level == ScoreLevel::Low => {
                RecommendationKind::ReviewLowCapacity
            }
            Ok(value) if value.available_percent < TARGET_FREE_PERCENT => {
                RecommendationKind::ReviewAvailableSpace
            }
            Ok(_) => RecommendationKind::CapacityAdequate,
            Err(_) => RecommendationKind::CapacityAssessmentUnavailable,
        };

        let duplicates = match &self.duplicates {
            Ok(value) if value.redundant_logical_bytes > 0 => {
                RecommendationKind::ReviewExactDuplicates
            }
            Ok(_) => RecommendationKind::NoKnownRedundancy,
            Err(_) => RecommendationKind::DuplicateAssessmentUnavailable,
        };

        let mut recommendations = Vec::with_capacity(2);

        if !matches!(&self.capacity, Err(AssessmentUnavailable::NotRequested)) {
            recommendations.push(capacity);
        }

        if !matches!(&self.duplicates, Err(AssessmentUnavailable::NotRequested)) {
            recommendations.push(duplicates);
        }

        recommendations
    }

    /// Export a summary without file names, paths or hashes.
    ///
    /// Byte counts are decimal strings to preserve integer
    /// precision in JavaScript and other JSON consumers.
    pub fn export_json(&self) -> serde_json::Result<String> {
        let capacity = match &self.capacity {
            Ok(value) => json!({
                "available": true,
                "score": value.score.points,
                "level": level_name(value.score.level),
                "total_bytes": value.total_bytes.to_string(),
                "available_bytes": value.available_bytes.to_string(),
                "available_percent": value.available_percent,
                "scope": match value.scope {
                    super::SpaceScope::Filesystem => "filesystem",
                    super::SpaceScope::CallerMayBeQuotaLimited =>
                        "caller_may_be_quota_limited",
                }
            }),
            Err(reason) => unavailable(*reason),
        };

        let duplicates = match &self.duplicates {
            Ok(value) => json!({
                "available": true,
                "score": value.score.points,
                "level": level_name(value.score.level),
                "scope": "directory_inventory",
                "inventory_logical_bytes":
                    value.inventory_logical_bytes.to_string(),
                "redundant_logical_bytes":
                    value.redundant_logical_bytes.to_string(),
                "redundant_percent": value.redundant_percent,
                "duplicate_groups": value.duplicate_groups
            }),
            Err(reason) => unavailable(*reason),
        };

        serde_json::to_string_pretty(&json!({
            "schema_version": 1,
            "report_type": "fileworks_storage_assessment",
            "capacity": capacity,
            "duplicates": duplicates,
            "recommendations": self.recommendations(),
            "privacy": {
                "includes_file_paths": false,
                "includes_file_hashes": false
            },
            "limitations": {
                "hardware_health_assessment": false,
                "guaranteed_physical_savings": false,
                "cleanup_authorization": false,
                "assessment_scopes_are_independent": true
            }
        }))
    }
}

fn level_name(level: ScoreLevel) -> &'static str {
    match level {
        ScoreLevel::Good => "good",
        ScoreLevel::NeedsAttention => "needs_attention",
        ScoreLevel::Low => "low",
    }
}

fn unavailable(reason: AssessmentUnavailable) -> Value {
    let reason = match reason {
        AssessmentUnavailable::NotRequested => "not_requested",
        AssessmentUnavailable::InvalidCapacity => "invalid_capacity",
        AssessmentUnavailable::QuotaAmbiguous => "quota_ambiguous",
        AssessmentUnavailable::IncompleteInventory => "incomplete_inventory",
        AssessmentUnavailable::EmptyInventory => "empty_inventory",
        AssessmentUnavailable::ScopeMismatch => "scope_mismatch",
        AssessmentUnavailable::InconsistentInventory => "inconsistent_inventory",
    };

    json!({
        "available": false,
        "reason": reason
    })
}

pub fn build_storage_advice(
    capacity: Result<CapacityAssessment, AssessmentUnavailable>,
    duplicates: Result<DuplicateAssessment, AssessmentUnavailable>,
) -> StorageAdvice {
    StorageAdvice {
        capacity,
        duplicates,
    }
}
