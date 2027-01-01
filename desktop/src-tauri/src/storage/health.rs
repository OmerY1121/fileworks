pub(crate) mod advice;

use super::work::Slot;
use super::{duplicates::current_report, select_volume, session};
use fileonaut::core::storage::{
    AdvancedDuplicateReport, AssessmentUnavailable, CapacityAssessment, DirectoryReport,
    DuplicateAssessment, StorageAdvice, assess_capacity_health, assess_duplicate_health,
    build_storage_advice, list_volumes, probe_volume,
};
use serde_json::Value;
use std::sync::Arc;

static HEALTH_GATE: Slot = Slot::new();

fn error_text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

struct DuplicateInputs {
    directory: Arc<DirectoryReport>,
    duplicates: Arc<AdvancedDuplicateReport>,
}

impl DuplicateInputs {
    fn capture(directory_job_id: &str, duplicate_job_id: &str) -> Result<Self, String> {
        let directory = session().report(directory_job_id)?;

        let duplicates = current_report(duplicate_job_id, directory_job_id)?;

        let current_directory = session().report(directory_job_id)?;

        if !Arc::ptr_eq(&directory, &current_directory) {
            return Err("Directory scan changed".into());
        }

        Ok(Self {
            directory,
            duplicates,
        })
    }

    fn ensure_current(&self, current: &Self) -> Result<(), String> {
        if !Arc::ptr_eq(&self.directory, &current.directory) {
            return Err("Directory scan changed".into());
        }

        if !Arc::ptr_eq(&self.duplicates, &current.duplicates) {
            return Err("Duplicate scan changed".into());
        }

        Ok(())
    }

    fn assess(&self) -> Result<DuplicateAssessment, AssessmentUnavailable> {
        assess_duplicate_health(&self.directory, &self.duplicates)
    }
}

fn advice_json(advice: &StorageAdvice) -> Result<Value, String> {
    let json = advice.export_json().map_err(error_text)?;

    serde_json::from_str(&json).map_err(error_text)
}

fn assessment_section(advice: &StorageAdvice, section: &str) -> Result<Value, String> {
    advice_json(advice)?
        .get(section)
        .cloned()
        .ok_or_else(|| "Assessment section unavailable".into())
}

fn capacity_response(
    assessment: Result<CapacityAssessment, AssessmentUnavailable>,
) -> Result<Value, String> {
    let advice = build_storage_advice(assessment, Err(AssessmentUnavailable::IncompleteInventory));

    assessment_section(&advice, "capacity")
}

fn duplicate_response(
    assessment: Result<DuplicateAssessment, AssessmentUnavailable>,
) -> Result<Value, String> {
    let advice = build_storage_advice(Err(AssessmentUnavailable::InvalidCapacity), assessment);

    assessment_section(&advice, "duplicates")
}

fn probe_capacity(
    root: &str,
    mount_id: Option<&str>,
) -> Result<Result<CapacityAssessment, AssessmentUnavailable>, String> {
    super::validate_volume_request(root, mount_id)?;
    let _permit = super::VOLUME_SLOT.enter()?;
    let volumes = list_volumes().map_err(error_text)?;

    let volume = select_volume(&volumes, root, mount_id)?;

    let info = probe_volume(volume).map_err(error_text)?;

    let current_volumes = list_volumes().map_err(error_text)?;

    let current_volume = select_volume(&current_volumes, root, mount_id)?;

    if current_volume.source != volume.source
        || current_volume.filesystem != volume.filesystem
        || current_volume.kind != volume.kind
    {
        return Err("Volume changed during assessment".into());
    }

    Ok(assess_capacity_health(&info.space))
}

#[tauri::command]
pub async fn storage_capacity_health(
    root: String,
    mount_id: Option<String>,
) -> Result<Value, String> {
    super::validate_volume_request(&root, mount_id.as_deref())?;
    let permit = HEALTH_GATE.enter()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _permit = permit;
        capacity_response(probe_capacity(&root, mount_id.as_deref())?)
    })
    .await
    .map_err(error_text)?
}

#[tauri::command]
pub async fn storage_duplicate_health(
    directory_job_id: String,
    duplicate_job_id: String,
) -> Result<Value, String> {
    let permit = HEALTH_GATE.enter()?;
    let lease = crate::storage::coordination::duplicates(false)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (_permit, _lease) = (permit, lease);

        let inputs = DuplicateInputs::capture(&directory_job_id, &duplicate_job_id)?;

        let response = duplicate_response(inputs.assess())?;

        let current = DuplicateInputs::capture(&directory_job_id, &duplicate_job_id)?;

        inputs.ensure_current(&current)?;

        Ok(response)
    })
    .await
    .map_err(error_text)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{ScanCancellation, duplicates::run_duplicate_scan, run_directory_scan};
    use fileonaut::core::storage::{SpaceScope, VolumeSpace};
    use std::fs;
    use std::path::Path;

    fn space(total: u64, free: u64, available: u64) -> VolumeSpace {
        VolumeSpace {
            total_bytes: total,
            free_bytes: free,
            available_bytes: available,
            scope: SpaceScope::Filesystem,
        }
    }

    fn assess_space(space: &VolumeSpace) -> Value {
        capacity_response(assess_capacity_health(space)).unwrap()
    }

    fn scan_inputs(root: &Path) -> DuplicateInputs {
        let cancellation = ScanCancellation::new();

        let directory = run_directory_scan(root, &cancellation).unwrap();

        let duplicates = run_duplicate_scan(&directory, &cancellation).unwrap();

        DuplicateInputs {
            directory: Arc::new(directory),
            duplicates: Arc::new(duplicates),
        }
    }

    fn fixture_inputs() -> (tempfile::TempDir, DuplicateInputs) {
        let fixture = tempfile::tempdir().unwrap();

        let content = vec![0x5a; 128 * 1024];

        fs::write(fixture.path().join("first.bin"), &content).unwrap();

        fs::write(fixture.path().join("second.bin"), &content).unwrap();

        let inputs = scan_inputs(fixture.path());

        assert_eq!(inputs.duplicates.groups.len(), 1);

        (fixture, inputs)
    }

    #[test]
    fn adequate_capacity_receives_full_score() {
        let result = assess_space(&space(1000, 300, 300));

        assert_eq!(result["available"], true);
        assert_eq!(result["score"], 100);
        assert_eq!(result["level"], "good");
        assert_eq!(result["total_bytes"], "1000");
        assert_eq!(result["available_bytes"], "300");
    }

    #[test]
    fn low_capacity_receives_low_score() {
        let result = assess_space(&space(1000, 50, 50));

        assert_eq!(result["available"], true);
        assert_eq!(result["score"], 25);
        assert_eq!(result["level"], "low");
    }

    #[test]
    fn invalid_capacity_does_not_produce_score() {
        for invalid in [space(0, 0, 0), space(100, 20, 30), space(100, 110, 100)] {
            let result = assess_space(&invalid);

            assert_eq!(result["available"], false);
            assert_eq!(result["reason"], "invalid_capacity");

            assert!(result.get("score").is_none());
        }
    }

    #[test]
    fn ambiguous_quota_does_not_produce_score() {
        let mut volume = space(1000, 300, 100);

        volume.scope = SpaceScope::CallerMayBeQuotaLimited;

        let result = assess_space(&volume);

        assert_eq!(result["available"], false);
        assert_eq!(result["reason"], "quota_ambiguous");

        assert!(result.get("score").is_none());
    }

    #[test]
    fn capacity_preserves_large_integer_precision() {
        let result = assess_space(&space(u64::MAX, u64::MAX, u64::MAX));

        assert_eq!(result["total_bytes"], u64::MAX.to_string());

        assert_eq!(result["available_bytes"], u64::MAX.to_string());
    }

    #[test]
    fn dependent_scans_share_canonical_root_and_file_paths() {
        let (fixture, inputs) = fixture_inputs();
        let canonical_root = fs::canonicalize(fixture.path()).unwrap();

        assert_eq!(inputs.directory.root, canonical_root);
        assert_eq!(
            inputs.duplicates.scanned_roots.as_slice(),
            std::slice::from_ref(&inputs.directory.root),
        );
        for group in &inputs.duplicates.groups {
            for copy in &group.copies {
                for path in &copy.paths {
                    assert!(inputs.directory.files.iter().any(|file| &file.path == path));
                }
            }
        }
        assert!(inputs.assess().is_ok());
    }

    #[test]
    fn duplicate_assessment_uses_real_scan() {
        let (_fixture, inputs) = fixture_inputs();

        let result = duplicate_response(inputs.assess()).unwrap();

        assert_eq!(result["available"], true);
        assert_eq!(result["duplicate_groups"], 1);

        assert_eq!(result["inventory_logical_bytes"], "262144");

        assert_eq!(result["redundant_logical_bytes"], "131072");

        assert_eq!(result["redundant_percent"].as_f64(), Some(50.0));

        assert_eq!(result["score"], 0);
        assert_eq!(result["level"], "low");

        assert!(result.get("root").is_none());
        assert!(result.get("paths").is_none());
    }

    #[test]
    fn incomplete_inventory_is_not_scored() {
        let (_fixture, mut inputs) = fixture_inputs();

        Arc::get_mut(&mut inputs.directory).unwrap().complete = false;

        let result = duplicate_response(inputs.assess()).unwrap();

        assert_eq!(result["available"], false);
        assert_eq!(result["reason"], "incomplete_inventory");
    }

    #[test]
    fn mismatched_inventory_scope_is_rejected() {
        let (_fixture, mut inputs) = fixture_inputs();

        Arc::get_mut(&mut inputs.duplicates)
            .unwrap()
            .scanned_roots
            .clear();

        let result = duplicate_response(inputs.assess()).unwrap();

        assert_eq!(result["available"], false);
        assert_eq!(result["reason"], "scope_mismatch");
    }

    #[test]
    fn inconsistent_file_counts_are_rejected() {
        let (_fixture, mut inputs) = fixture_inputs();

        Arc::get_mut(&mut inputs.duplicates).unwrap().scanned_files += 1;

        let result = duplicate_response(inputs.assess()).unwrap();

        assert_eq!(result["available"], false);
        assert_eq!(result["reason"], "inconsistent_inventory");
    }

    #[test]
    fn empty_inventory_does_not_receive_perfect_score() {
        let fixture = tempfile::tempdir().unwrap();

        let inputs = scan_inputs(fixture.path());

        let result = duplicate_response(inputs.assess()).unwrap();

        assert_eq!(result["available"], false);
        assert_eq!(result["reason"], "empty_inventory");
        assert!(result.get("score").is_none());
    }

    #[test]
    fn unchanged_snapshot_is_accepted() {
        let (_fixture, inputs) = fixture_inputs();

        let current = DuplicateInputs {
            directory: Arc::clone(&inputs.directory),
            duplicates: Arc::clone(&inputs.duplicates),
        };

        assert!(inputs.ensure_current(&current).is_ok());
    }

    #[test]
    fn replaced_directory_snapshot_is_rejected() {
        let (fixture, inputs) = fixture_inputs();

        let current = DuplicateInputs {
            directory: Arc::new(
                run_directory_scan(fixture.path(), &ScanCancellation::new()).unwrap(),
            ),
            duplicates: Arc::clone(&inputs.duplicates),
        };

        assert!(inputs.ensure_current(&current).is_err());
    }

    #[test]
    fn replaced_duplicate_snapshot_is_rejected() {
        let (_fixture, inputs) = fixture_inputs();

        let current = DuplicateInputs {
            directory: Arc::clone(&inputs.directory),
            duplicates: Arc::new(AdvancedDuplicateReport::default()),
        };

        assert!(inputs.ensure_current(&current).is_err());
    }
}
