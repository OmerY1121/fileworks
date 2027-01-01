//! Simulate process loss by dropping live receipts and replaying only the
//! durable prefix that existed at a specific boundary. All data is disposable.
use fileonaut::core::compare_merge::*;
use fileonaut::core::storage::ScanCancellation;
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::PathBuf;

fn context() -> CompareContext {
    CompareContext::new(CompareOptions::default(), ScanCancellation::new())
}

struct Case {
    _root: tempfile::TempDir,
    _other: Option<tempfile::TempDir>,
    central: PathBuf,
    local: PathBuf,
    destination: PathBuf,
}

impl Case {
    fn setup(second: bool, deletion: bool) -> (Self, MergeCheckpoint) {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().canonicalize().unwrap();
        let left = base.join("left");
        let right = base.join("right");
        let state = base.join("state");
        for dir in [&left, &right, &state] {
            fs::create_dir(dir).unwrap();
        }
        let destination = right.join("x");
        fs::write(&destination, b"old").unwrap();
        let mut options = SyncOptions::default();
        let baseline = if deletion {
            fs::write(left.join("x"), b"old").unwrap();
            let baseline = capture_sync_baseline(&left, &right, &mut context()).unwrap();
            fs::remove_file(left.join("x")).unwrap();
            options = SyncOptions {
                mode: SyncMode::Bidirectional,
                propagate_file_deletions: true,
            };
            Some(baseline)
        } else {
            fs::write(left.join("x"), b"new version").unwrap();
            None
        };
        let preview =
            preview_folder_sync(&left, &right, baseline.as_ref(), options, &mut context()).unwrap();
        let plan = prepare_sync_plan(&preview, baseline.as_ref(), &mut context())
            .unwrap()
            .approve();
        let other = second.then(|| {
            let dir = std::env::var_os("FW_TEST_OTHER_VOLUME").expect("Set FW_TEST_OTHER_VOLUME");
            tempfile::tempdir_in(dir).unwrap()
        });
        let cp = if let Some(remote) = &other {
            prepare_multi_volume_checkpoint(
                plan,
                remote.path().canonicalize().unwrap(),
                std::slice::from_ref(&state),
                &mut context(),
            )
            .unwrap()
        } else {
            prepare_multi_volume_checkpoint(plan, &state, &[], &mut context()).unwrap()
        };
        let central = cp.directory().to_owned();
        let local = cp.backup_path(0).unwrap().parent().unwrap().to_owned();
        (
            Self {
                _root: root,
                _other: other,
                central,
                local,
                destination,
            },
            cp,
        )
    }

    fn published(second: bool) -> Self {
        let (f, cp) = Self::setup(second, false);
        let receipt = cp
            .execute_multi_volume_preserving_originals(&mut context())
            .unwrap();
        assert!(receipt.completed(), "{:?}", receipt.failure());
        drop(receipt);
        f
    }

    fn interrupted() -> Self {
        let f = Self::published(false);
        f.stop_after("created");
        f
    }

    fn journal(&self) -> PathBuf {
        self.central.join("execution.jsonl")
    }
    fn original(&self) -> PathBuf {
        self.local.join("original-00000000.bin")
    }
    fn saved(&self) -> PathBuf {
        self.local.join("recovery-replacement-00000000.bin")
    }
    fn manifest(&self) -> Value {
        serde_json::from_slice(&fs::read(self.central.join("manifest.json")).unwrap()).unwrap()
    }
    fn write_manifest(&self, manifest: &Value) {
        fs::write(
            self.central.join("manifest.json"),
            serde_json::to_vec(manifest).unwrap(),
        )
        .unwrap();
    }
    fn append(&self, record: Value) {
        let mut log = fs::OpenOptions::new()
            .append(true)
            .open(self.journal())
            .unwrap();
        writeln!(log, "{record}").unwrap();
        log.sync_all().unwrap();
    }
    fn stop_after(&self, name: &str) {
        let log = fs::read_to_string(self.journal()).unwrap();
        let mut prefix = String::new();
        for line in log.lines() {
            prefix.push_str(line);
            prefix.push('\n');
            if serde_json::from_str::<Value>(line).unwrap()["event"] == name {
                fs::write(self.journal(), prefix).unwrap();
                return;
            }
        }
        panic!("missing event {name}");
    }

    fn recover(&self) -> CompareResult<OriginalRecoveryOutcome> {
        MergeCheckpoint::restore_multi_volume_preserving_replacement(
            &self.central,
            &self.local,
            0,
            &self.destination,
            &mut context(),
        )
    }
    fn empty_only(&self) -> CompareResult<OriginalRecoveryOutcome> {
        MergeCheckpoint::restore_multi_volume_original(
            &self.central,
            &self.local,
            0,
            &self.destination,
            &mut context(),
        )
    }
    fn reject(&self) {
        let journal = fs::read(self.journal()).unwrap();
        assert!(self.recover().is_err());
        assert_eq!(fs::read(self.journal()).unwrap(), journal);
        assert_eq!(fs::read(&self.destination).unwrap(), b"new version");
        assert_eq!(fs::read(self.original()).unwrap(), b"old");
    }
}

#[test]
fn inspection_is_read_only_and_legacy_inspection_stays_separate() {
    let (f, cp) = Case::setup(false, false);
    drop(cp);
    assert_eq!(
        MergeCheckpoint::inspect_multi_volume(&f.central, &mut context())
            .unwrap()
            .status,
        RecoveryStatus::PreparedOnly
    );
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_fileonaut"))
        .args(["compare-studio", "inspect-volumes"])
        .arg(&f.central)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["status"], "PreparedOnly");
    assert!(inspect_merge_checkpoint(&f.central, &mut context()).is_err());
    assert!(!f.journal().exists());
    assert!(f.recover().is_err());
    assert_eq!(fs::read(f.destination).unwrap(), b"old");
}

#[test]
fn before_retain_move_is_an_idempotent_noop() {
    let (f, cp) = Case::setup(false, false);
    drop(cp);
    fs::write(f.journal(), b"{\"event\":\"started\"}\n").unwrap();
    f.append(
        json!({"event":"retain_original_intent","path":f.destination,
        "retained":f.original(),"expected":f.manifest()["entries"][0]["expected_destination"]}),
    );
    assert_eq!(
        f.empty_only().unwrap(),
        OriginalRecoveryOutcome::OriginalAlreadyPresent
    );
    assert!(!f.original().exists());
}

#[test]
fn interrupted_deletion_after_move_recovers_without_live_receipt() {
    let (f, cp) = Case::setup(false, true);
    let receipt = cp
        .execute_multi_volume_preserving_originals(&mut context())
        .unwrap();
    assert!(receipt.completed());
    drop(receipt);
    f.stop_after("retain_original_intent");
    assert!(!f.destination.exists());
    assert_eq!(f.empty_only().unwrap(), OriginalRecoveryOutcome::Restored);
    assert_eq!(fs::read(&f.destination).unwrap(), b"old");
    assert_eq!(
        f.empty_only().unwrap(),
        OriginalRecoveryOutcome::OriginalAlreadyPresent
    );
}

#[test]
fn published_before_created_record_requires_explicit_preservation() {
    let f = Case::published(false);
    f.stop_after("publish_intent");
    assert!(f.empty_only().is_err());
    assert!(
        restore_original_preserving_replacement(&f.central, 0, &f.destination, &mut context())
            .is_err()
    );
    assert_eq!(f.recover().unwrap(), OriginalRecoveryOutcome::Restored);
    assert_eq!(fs::read(f.saved()).unwrap(), b"new version");
    assert_eq!(fs::read(&f.destination).unwrap(), b"old");
    assert_eq!(
        f.recover().unwrap(),
        OriginalRecoveryOutcome::OriginalAlreadyPresent
    );
    assert_eq!(
        MergeCheckpoint::inspect_multi_volume(&f.central, &mut context())
            .unwrap()
            .status,
        RecoveryStatus::NeedsManualReview
    );
}

#[test]
fn completed_run_cannot_be_reopened_by_spurious_failure() {
    let f = Case::published(false);
    assert_eq!(
        MergeCheckpoint::inspect_multi_volume(&f.central, &mut context())
            .unwrap()
            .status,
        RecoveryStatus::ExecutionRecordedComplete
    );
    f.reject();
    f.append(json!({"event":"incomplete"}));
    f.reject();
}

#[test]
fn resume_after_preserving_replacement_on_restart() {
    let f = Case::interrupted();
    f.append(json!({"event":"recovery_retain_replacement_intent","path":f.destination}));
    fs::rename(&f.destination, f.saved()).unwrap();
    assert_eq!(f.empty_only().unwrap(), OriginalRecoveryOutcome::Restored);
    assert_eq!(fs::read(f.saved()).unwrap(), b"new version");
    assert_eq!(fs::read(f.destination).unwrap(), b"old");
}

#[test]
fn resume_interrupted_live_rollback_from_completed_run() {
    let f = Case::published(false);
    let saved = f.original().with_extension("replacement.bin");
    let fingerprint = FileSnapshot::capture(&f.destination, &mut context())
        .unwrap()
        .fingerprint(&mut context())
        .unwrap();
    f.append(
        json!({"event":"undo_intent","path":f.destination,"retained":saved,"expected":fingerprint}),
    );
    fs::rename(&f.destination, &saved).unwrap();
    assert_eq!(f.empty_only().unwrap(), OriginalRecoveryOutcome::Restored);
    assert_eq!(fs::read(saved).unwrap(), b"new version");
    assert_eq!(fs::read(f.destination).unwrap(), b"old");
}

#[test]
fn edited_replacement_remains_untouched() {
    let f = Case::interrupted();
    fs::write(&f.destination, b"external edit").unwrap();
    assert!(f.recover().is_err());
    assert_eq!(fs::read(&f.destination).unwrap(), b"external edit");
    assert_eq!(fs::read(f.original()).unwrap(), b"old");
}

#[test]
fn unknown_or_truncated_event_cannot_authorize_recovery() {
    let f = Case::interrupted();
    f.append(json!({"event":"invented","path":f.destination}));
    f.reject();
    f.stop_after("created");
    let mut log = fs::read(f.journal()).unwrap();
    assert_eq!(log.pop(), Some(b'\n'));
    fs::write(f.journal(), log).unwrap();
    f.reject();
}

#[test]
fn wrong_volume_mapping_and_duplicate_volumes_rejected() {
    let f = Case::interrupted();
    let mut manifest = f.manifest();
    manifest["entries"][0]["retention_volume"] = json!(1);
    f.write_manifest(&manifest);
    f.reject();
    let duplicate = manifest["volumes"][0].clone();
    manifest["volumes"].as_array_mut().unwrap().push(duplicate);
    f.write_manifest(&manifest);
    f.reject();
}

#[test]
fn caller_must_select_the_exact_target_and_storage() {
    let f = Case::interrupted();
    let wrong = f.local.parent().unwrap();
    assert!(
        MergeCheckpoint::restore_multi_volume_preserving_replacement(
            &f.central,
            wrong,
            0,
            &f.destination,
            &mut context()
        )
        .is_err()
    );
    let other = f.destination.with_file_name("another");
    assert!(
        MergeCheckpoint::restore_multi_volume_original(
            &f.central,
            &f.local,
            0,
            &other,
            &mut context()
        )
        .is_err()
    );
    assert!(!other.exists());
    assert_eq!(fs::read(f.original()).unwrap(), b"old");
}

#[test]
fn damaged_backup_blocks_replacement_move() {
    let f = Case::interrupted();
    fs::write(f.local.join("backup-00000000.bin"), b"bad").unwrap();
    f.reject();
    assert!(!f.saved().exists());
}

#[test]
fn existing_recovery_name_is_never_overwritten() {
    let f = Case::interrupted();
    fs::write(f.saved(), b"external").unwrap();
    f.reject();
    assert_eq!(fs::read(f.saved()).unwrap(), b"external");
}

#[test]
fn cancelled_recovery_is_safe_to_retry() {
    let f = Case::interrupted();
    let token = ScanCancellation::new();
    token.cancel();
    let mut ctx = CompareContext::new(CompareOptions::default(), token);
    assert!(
        MergeCheckpoint::restore_multi_volume_preserving_replacement(
            &f.central,
            &f.local,
            0,
            &f.destination,
            &mut ctx
        )
        .is_err()
    );
    assert_eq!(fs::read(&f.destination).unwrap(), b"new version");
    assert_eq!(f.recover().unwrap(), OriginalRecoveryOutcome::Restored);
}

#[test]
#[ignore = "requires a second writable filesystem"]
fn recovery_uses_local_storage_and_central_journal() {
    let f = Case::published(true);
    f.stop_after("created");
    assert_ne!(f.central, f.local);
    assert!(
        MergeCheckpoint::restore_multi_volume_preserving_replacement(
            &f.central,
            &f.central,
            0,
            &f.destination,
            &mut context()
        )
        .is_err()
    );
    assert_eq!(f.recover().unwrap(), OriginalRecoveryOutcome::Restored);
    assert_eq!(fs::read(f.saved()).unwrap(), b"new version");
    assert_eq!(fs::read(&f.destination).unwrap(), b"old");
    assert!(!f.local.join("execution.jsonl").exists());
    assert!(!f.central.join("recovery-replacement-00000000.bin").exists());
    assert_eq!(
        f.recover().unwrap(),
        OriginalRecoveryOutcome::OriginalAlreadyPresent
    );
}

#[test]
#[ignore = "requires a second writable filesystem"]
fn recreated_local_checkpoint_with_same_files_rejected() {
    let f = Case::published(true);
    f.stop_after("created");
    let previous = f.local.with_file_name("previous");
    fs::rename(&f.local, &previous).unwrap();
    fs::create_dir(&f.local).unwrap();
    for name in ["original-00000000.bin", "backup-00000000.bin"] {
        fs::rename(previous.join(name), f.local.join(name)).unwrap();
    }
    f.reject();
}

#[test]
fn recovery_after_second_crash_checks_the_saved_replacement() {
    let f = Case::interrupted();
    f.append(json!({"event":"recovery_retain_replacement_intent","path":f.destination}));
    fs::rename(&f.destination, f.saved()).unwrap();
    f.append(json!({"event":"restore_original_intent","path":f.destination}));
    fs::write(f.saved(), b"edited after crash").unwrap();
    assert!(f.empty_only().is_err());
    assert!(!f.destination.exists());
    assert_eq!(fs::read(f.original()).unwrap(), b"old");
    assert_eq!(fs::read(f.saved()).unwrap(), b"edited after crash");
}

#[test]
fn original_returned_before_final_journal_record_is_detected() {
    let f = Case::interrupted();
    assert_eq!(f.recover().unwrap(), OriginalRecoveryOutcome::Restored);
    f.stop_after("restore_original_intent");
    let log = fs::read(f.journal()).unwrap();
    assert_eq!(
        f.recover().unwrap(),
        OriginalRecoveryOutcome::OriginalAlreadyPresent
    );
    assert_eq!(fs::read(f.journal()).unwrap(), log);
    assert_eq!(fs::read(f.saved()).unwrap(), b"new version");
}

#[test]
fn interrupted_new_output_recovery_retains_the_exact_object_and_can_retry() {
    for directory in [false, true] {
        let t = tempfile::tempdir().unwrap();
        let base = t.path().canonicalize().unwrap();
        let left = base.join("left");
        let right = base.join("right");
        let state = base.join("state");
        for p in [&left, &right, &state] {
            fs::create_dir(p).unwrap();
        }
        if directory {
            fs::create_dir(left.join("new")).unwrap();
        } else {
            fs::write(left.join("new"), b"new").unwrap();
        }
        let preview =
            preview_folder_sync(&left, &right, None, SyncOptions::default(), &mut context())
                .unwrap();
        let plan = prepare_sync_plan(&preview, None, &mut context())
            .unwrap()
            .approve();
        let cp = prepare_multi_volume_checkpoint(plan, &state, &[], &mut context()).unwrap();
        let central = cp.directory().to_owned();
        let receipt = cp
            .execute_multi_volume_preserving_originals(&mut context())
            .unwrap();
        assert!(receipt.completed());
        drop(receipt);
        let target = right.join("new");
        let recover = || {
            MergeCheckpoint::retain_interrupted_output(
                &central,
                &central,
                0,
                &target,
                &mut context(),
            )
        };
        assert!(recover().is_err());
        let journal = central.join("execution.jsonl");
        let lines = fs::read_to_string(&journal).unwrap();
        let prefix: String = lines
            .split_inclusive('\n')
            .filter(|line| !line.contains("\"event\":\"completed\""))
            .collect();
        fs::write(journal, prefix).unwrap();
        if directory {
            fs::write(target.join("added"), b"new user data").unwrap();
            assert!(recover().is_err());
            fs::remove_file(target.join("added")).unwrap();
        } else {
            fs::write(&target, b"bad").unwrap();
            assert!(recover().is_err());
            fs::write(&target, b"new").unwrap();
        }
        let saved = recover().unwrap();
        assert!(!target.exists());
        assert!(saved.exists());
        assert_eq!(recover().unwrap(), saved);
    }
}
