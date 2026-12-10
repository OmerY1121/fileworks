use fileworks::core::compare_merge::*;
use fileworks::core::storage::ScanCancellation;
use std::{fs, path::PathBuf};

fn context() -> CompareContext {
    CompareContext::new(CompareOptions::default(), ScanCancellation::new())
}
struct Fixture {
    _temp: tempfile::TempDir,
    a: PathBuf,
    b: PathBuf,
    checkpoints: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let a = root.join("a");
        let b = root.join("b");
        let checkpoints = root.join("checkpoints");
        for p in [&a, &b, &checkpoints] {
            fs::create_dir(p).unwrap();
        }
        Self {
            _temp: temp,
            a,
            b,
            checkpoints,
        }
    }
    fn checkpoint(&self) -> MergeCheckpoint {
        let preview = preview_folder_sync(
            &self.a,
            &self.b,
            None,
            SyncOptions::default(),
            &mut context(),
        )
        .unwrap();
        let plan = prepare_sync_plan(&preview, None, &mut context())
            .unwrap()
            .approve();
        prepare_merge_checkpoint(plan, &self.checkpoints, &mut context()).unwrap()
    }
}
#[test]
fn create_file_and_rollback() {
    let f = Fixture::new();
    fs::write(f.a.join("x"), b"new").unwrap();
    let mut result = execute_merge_checkpoint(f.checkpoint(), &mut context()).unwrap();
    assert!(result.completed(), "{:?}", result.failure());
    assert_eq!(result.created_count(), 1);
    assert_eq!(fs::read(f.b.join("x")).unwrap(), b"new");
    result.rollback(&mut context()).unwrap();
    assert_eq!(result.created_count(), 0);
    assert!(!f.b.join("x").exists());
    assert_eq!(fs::read(f.a.join("x")).unwrap(), b"new");
}
#[test]
fn nested_directories_rollback_in_reverse_order() {
    let f = Fixture::new();
    fs::create_dir_all(f.a.join("one/two")).unwrap();
    fs::write(f.a.join("one/two/x"), b"x").unwrap();
    let mut r = execute_merge_checkpoint(f.checkpoint(), &mut context()).unwrap();
    assert!(r.completed(), "{:?}", r.failure());
    assert_eq!(r.created_count(), 3);
    r.rollback(&mut context()).unwrap();
    assert!(!f.b.join("one").exists());
}
#[test]
fn replacement_rejects_entire_plan() {
    let f = Fixture::new();
    fs::write(f.a.join("x"), b"new").unwrap();
    fs::write(f.b.join("x"), b"old").unwrap();
    fs::write(f.a.join("a"), b"other").unwrap();
    assert!(execute_merge_checkpoint(f.checkpoint(), &mut context()).is_err());
    assert_eq!(fs::read(f.b.join("x")).unwrap(), b"old");
    assert!(!f.b.join("a").exists());
}
#[test]
fn stale_destination_is_not_overwritten() {
    let f = Fixture::new();
    fs::write(f.a.join("x"), b"new").unwrap();
    let c = f.checkpoint();
    fs::write(f.b.join("x"), b"external").unwrap();
    assert!(execute_merge_checkpoint(c, &mut context()).is_err());
    assert_eq!(fs::read(f.b.join("x")).unwrap(), b"external");
}
#[test]
fn stale_source_rejected() {
    let f = Fixture::new();
    fs::write(f.a.join("x"), b"new").unwrap();
    let c = f.checkpoint();
    fs::write(f.a.join("x"), b"external").unwrap();
    assert!(execute_merge_checkpoint(c, &mut context()).is_err());
    assert!(!f.b.join("x").exists());
}
#[test]
fn cancelled_before_execution_no_writes() {
    let f = Fixture::new();
    fs::write(f.a.join("x"), b"new").unwrap();
    let c = f.checkpoint();
    let cancel = ScanCancellation::new();
    cancel.cancel();
    let mut ctx = CompareContext::new(CompareOptions::default(), cancel);
    assert!(execute_merge_checkpoint(c, &mut ctx).is_err());
    assert!(!f.b.join("x").exists());
}
#[test]
fn rollback_refuses_modified_file() {
    let f = Fixture::new();
    fs::write(f.a.join("x"), b"new").unwrap();
    let mut r = execute_merge_checkpoint(f.checkpoint(), &mut context()).unwrap();
    assert!(r.completed());
    fs::write(f.b.join("x"), b"external").unwrap();
    assert!(r.rollback(&mut context()).is_err());
    assert_eq!(fs::read(f.b.join("x")).unwrap(), b"external");
    assert_eq!(r.created_count(), 1);
}
#[test]
fn rollback_never_recursively_removes_external_files() {
    let f = Fixture::new();
    fs::create_dir(f.a.join("dir")).unwrap();
    let mut r = execute_merge_checkpoint(f.checkpoint(), &mut context()).unwrap();
    assert!(r.completed());
    fs::write(f.b.join("dir/external"), b"keep").unwrap();
    assert!(r.rollback(&mut context()).is_err());
    assert_eq!(fs::read(f.b.join("dir/external")).unwrap(), b"keep");
}
#[test]
fn journal_records_intent_completion_and_undo() {
    let f = Fixture::new();
    fs::write(f.a.join("x"), b"new").unwrap();
    let mut r = execute_merge_checkpoint(f.checkpoint(), &mut context()).unwrap();
    assert!(r.completed());
    r.rollback(&mut context()).unwrap();
    let journal = fs::read_to_string(r.checkpoint_directory().join("execution.jsonl")).unwrap();
    let events: Vec<String> = journal
        .lines()
        .map(|line| {
            serde_json::from_str::<serde_json::Value>(line).unwrap()["event"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(
        events,
        [
            "started",
            "intent",
            "publish_intent",
            "created",
            "completed",
            "undo_intent",
            "undone",
            "rollback_completed"
        ]
    );
}
#[test]
fn existing_journal_blocks_execution() {
    let f = Fixture::new();
    fs::write(f.a.join("x"), b"new").unwrap();
    let c = f.checkpoint();
    fs::write(c.directory().join("execution.jsonl"), b"existing").unwrap();
    assert!(execute_merge_checkpoint(c, &mut context()).is_err());
    assert!(!f.b.join("x").exists());
}
#[test]
fn deletion_rejects_entire_plan() {
    let f = Fixture::new();
    fs::write(f.a.join("x"), b"same").unwrap();
    fs::write(f.b.join("x"), b"same").unwrap();
    let baseline = capture_sync_baseline(&f.a, &f.b, &mut context()).unwrap();
    fs::remove_file(f.a.join("x")).unwrap();
    let preview = preview_folder_sync(
        &f.a,
        &f.b,
        Some(&baseline),
        SyncOptions {
            mode: SyncMode::Bidirectional,
            propagate_file_deletions: true,
        },
        &mut context(),
    )
    .unwrap();
    let plan = prepare_sync_plan(&preview, Some(&baseline), &mut context())
        .unwrap()
        .approve();
    let c = prepare_merge_checkpoint(plan, &f.checkpoints, &mut context()).unwrap();
    assert!(execute_merge_checkpoint(c, &mut context()).is_err());
    assert_eq!(fs::read(f.b.join("x")).unwrap(), b"same");
}
#[test]
fn partial_budget_failure_retains_receipt_and_can_undo() {
    let f = Fixture::new();
    fs::write(f.a.join("a"), b"1234").unwrap();
    fs::write(f.a.join("b"), b"5678").unwrap();
    let c = f.checkpoint();
    let mut probe = context();
    c.plan().revalidate(&mut probe).unwrap();
    let limits = CompareLimits::new(10000, 10000, probe.progress().bytes_read + 8).unwrap();
    let mut limited = CompareContext::new(
        CompareOptions {
            limits,
            ..CompareOptions::default()
        },
        ScanCancellation::new(),
    );
    let mut r = execute_merge_checkpoint(c, &mut limited).unwrap();
    assert!(!r.completed());
    assert!(matches!(r.failure(), Some(CompareError::LimitExceeded(_))));
    assert_eq!(r.created_count(), 1);
    assert_eq!(fs::read_dir(&f.b).unwrap().count(), 1);
    r.rollback(&mut context()).unwrap();
    assert_eq!(fs::read_dir(&f.b).unwrap().count(), 0);
    assert_eq!(fs::read(f.a.join("a")).unwrap(), b"1234");
    assert_eq!(fs::read(f.a.join("b")).unwrap(), b"5678");
}
#[test]
fn multi_source_create_and_undo() {
    let f = Fixture::new();
    let target = f.a.parent().unwrap().join("target");
    fs::create_dir(&target).unwrap();
    fs::write(f.a.join("a"), b"a").unwrap();
    fs::write(f.b.join("b"), b"b").unwrap();
    let options = MultiMergeOptions::default();
    let preview =
        preview_multi_merge(&[f.a.clone(), f.b.clone()], &options, &mut context()).unwrap();
    let plan = prepare_multi_plan(&preview, &options, &target, &mut context())
        .unwrap()
        .approve();
    let c = prepare_merge_checkpoint(plan, &f.checkpoints, &mut context()).unwrap();
    let mut r = execute_merge_checkpoint(c, &mut context()).unwrap();
    assert!(r.completed(), "{:?}", r.failure());
    assert_eq!(r.created_count(), 2);
    assert_eq!(fs::read(target.join("b")).unwrap(), b"b");
    r.rollback(&mut context()).unwrap();
    assert_eq!(fs::read_dir(target).unwrap().count(), 0);
}
#[test]
fn resolved_text_export_and_undo() {
    let f = Fixture::new();
    let inputs = [f.a.join("base"), f.a.join("local"), f.a.join("incoming")];
    for (p, text) in inputs.iter().zip(["a\nb\n", "A\nb\n", "a\nB\n"]) {
        fs::write(p, text).unwrap();
    }
    let preview = merge_text_files(&inputs[0], &inputs[1], &inputs[2], &mut context()).unwrap();
    let output = f.b.join("out");
    let plan = prepare_text_plan(&inputs, &preview, &[], &output, &mut context())
        .unwrap()
        .approve();
    let c = prepare_merge_checkpoint(plan, &f.checkpoints, &mut context()).unwrap();
    let mut r = execute_merge_checkpoint(c, &mut context()).unwrap();
    assert!(r.completed(), "{:?}", r.failure());
    assert_eq!(fs::read_to_string(&output).unwrap(), "A\nB\n");
    r.rollback(&mut context()).unwrap();
    assert!(!output.exists());
}

#[test]
fn preserving_replacement_retains_original_identity_and_undoes() {
    let f = Fixture::new();
    let destination = f.b.join("x");
    fs::write(f.a.join("x"), b"new").unwrap();
    fs::write(&destination, b"old").unwrap();
    let original = FileSnapshot::capture(&destination, &mut context())
        .unwrap()
        .fingerprint(&mut context())
        .unwrap();
    let mut receipt =
        execute_merge_checkpoint_preserving_originals(f.checkpoint(), &mut context()).unwrap();
    assert!(receipt.completed(), "{:?}", receipt.failure());
    assert_eq!(fs::read(&destination).unwrap(), b"new");
    let retained = receipt.checkpoint_directory().join("original-00000000.bin");
    assert_eq!(
        FileSnapshot::capture(&retained, &mut context())
            .unwrap()
            .fingerprint(&mut context())
            .unwrap(),
        original
    );
    receipt.rollback(&mut context()).unwrap();
    assert_eq!(
        FileSnapshot::capture(&destination, &mut context())
            .unwrap()
            .fingerprint(&mut context())
            .unwrap(),
        original
    );
    assert!(!retained.exists());
}

#[test]
fn preserving_deletion_is_reversible_move() {
    let f = Fixture::new();
    fs::write(f.a.join("x"), b"same").unwrap();
    fs::write(f.b.join("x"), b"same").unwrap();
    let baseline = capture_sync_baseline(&f.a, &f.b, &mut context()).unwrap();
    fs::remove_file(f.a.join("x")).unwrap();
    let preview = preview_folder_sync(
        &f.a,
        &f.b,
        Some(&baseline),
        SyncOptions {
            mode: SyncMode::Bidirectional,
            propagate_file_deletions: true,
        },
        &mut context(),
    )
    .unwrap();
    let plan = prepare_sync_plan(&preview, Some(&baseline), &mut context())
        .unwrap()
        .approve();
    let checkpoint = prepare_merge_checkpoint(plan, &f.checkpoints, &mut context()).unwrap();
    let mut receipt =
        execute_merge_checkpoint_preserving_originals(checkpoint, &mut context()).unwrap();
    assert!(receipt.completed(), "{:?}", receipt.failure());
    assert!(!f.b.join("x").exists());
    assert_eq!(
        fs::read(receipt.checkpoint_directory().join("original-00000000.bin")).unwrap(),
        b"same"
    );
    receipt.rollback(&mut context()).unwrap();
    assert_eq!(fs::read(f.b.join("x")).unwrap(), b"same");
}

#[test]
fn preserving_replacement_rejects_corrupted_backup() {
    let f = Fixture::new();
    fs::write(f.a.join("x"), b"new").unwrap();
    fs::write(f.b.join("x"), b"old").unwrap();
    let checkpoint = f.checkpoint();
    fs::write(checkpoint.backup_path(0).unwrap(), b"bad").unwrap();
    assert!(execute_merge_checkpoint_preserving_originals(checkpoint, &mut context()).is_err());
    assert_eq!(fs::read(f.b.join("x")).unwrap(), b"old");
}

#[test]
fn preserving_replacement_rejects_occupied_retention_path() {
    let f = Fixture::new();
    fs::write(f.a.join("x"), b"new").unwrap();
    fs::write(f.b.join("x"), b"old").unwrap();
    let checkpoint = f.checkpoint();
    let retained = checkpoint.directory().join("original-00000000.bin");
    fs::write(&retained, b"keep").unwrap();
    assert!(execute_merge_checkpoint_preserving_originals(checkpoint, &mut context()).is_err());
    assert_eq!(fs::read(&retained).unwrap(), b"keep");
    assert_eq!(fs::read(f.b.join("x")).unwrap(), b"old");
}

#[test]
fn preserving_rollback_keeps_external_changes_and_original() {
    let f = Fixture::new();
    fs::write(f.a.join("x"), b"new").unwrap();
    fs::write(f.b.join("x"), b"old").unwrap();
    let mut receipt =
        execute_merge_checkpoint_preserving_originals(f.checkpoint(), &mut context()).unwrap();
    assert!(receipt.completed(), "{:?}", receipt.failure());
    fs::write(f.b.join("x"), b"external").unwrap();
    assert!(receipt.rollback(&mut context()).is_err());
    assert_eq!(fs::read(f.b.join("x")).unwrap(), b"external");
    assert_eq!(
        fs::read(receipt.checkpoint_directory().join("original-00000000.bin")).unwrap(),
        b"old"
    );
}

#[test]
fn preserving_rollback_keeps_replacement_if_original_is_corrupted() {
    let f = Fixture::new();
    fs::write(f.a.join("x"), b"new").unwrap();
    fs::write(f.b.join("x"), b"old").unwrap();
    let mut receipt =
        execute_merge_checkpoint_preserving_originals(f.checkpoint(), &mut context()).unwrap();
    assert!(receipt.completed(), "{:?}", receipt.failure());
    fs::write(
        receipt.checkpoint_directory().join("original-00000000.bin"),
        b"bad",
    )
    .unwrap();
    assert!(receipt.rollback(&mut context()).is_err());
    assert_eq!(fs::read(f.b.join("x")).unwrap(), b"new");
    assert_eq!(
        fs::read(receipt.checkpoint_directory().join("backup-00000000.bin")).unwrap(),
        b"old"
    );
}

#[cfg(unix)]
#[test]
fn preserving_rollback_restores_original_unix_mode() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new();
    fs::write(f.a.join("x"), b"new").unwrap();
    let dest = f.b.join("x");
    fs::write(&dest, b"old").unwrap();
    fs::set_permissions(&dest, fs::Permissions::from_mode(0o640)).unwrap();
    let mut receipt =
        execute_merge_checkpoint_preserving_originals(f.checkpoint(), &mut context()).unwrap();
    assert!(receipt.completed(), "{:?}", receipt.failure());
    receipt.rollback(&mut context()).unwrap();
    assert_eq!(
        fs::metadata(&dest).unwrap().permissions().mode() & 0o777,
        0o640
    );
}

#[cfg(windows)]
#[test]
fn preserving_rollback_restores_original_ntfs_stream() {
    fn stream(p: &std::path::Path) -> PathBuf {
        let mut name = p.as_os_str().to_os_string();
        name.push(":fileworks-test");
        PathBuf::from(name)
    }
    let f = Fixture::new();
    fs::write(f.a.join("x"), b"new").unwrap();
    let dest = f.b.join("x");
    fs::write(&dest, b"old").unwrap();
    fs::write(stream(&dest), b"alternate stream").unwrap();
    let mut receipt =
        execute_merge_checkpoint_preserving_originals(f.checkpoint(), &mut context()).unwrap();
    assert!(receipt.completed(), "{:?}", receipt.failure());
    assert_eq!(
        fs::read(stream(
            &receipt.checkpoint_directory().join("original-00000000.bin")
        ))
        .unwrap(),
        b"alternate stream"
    );
    receipt.rollback(&mut context()).unwrap();
    assert_eq!(fs::read(stream(&dest)).unwrap(), b"alternate stream");
}

#[cfg(windows)]
#[test]
fn preserving_rollback_restores_original_ntfs_dacl() {
    use std::process::Command;
    fn owner_and_dacl(path: &std::path::Path) -> String {
        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", "$ErrorActionPreference='Stop'; $sections=[System.Security.AccessControl.AccessControlSections]'Access, Owner'; ([System.IO.File]::GetAccessControl($env:FW_TEST_ACL_PATH,$sections)).GetSecurityDescriptorSddlForm($sections)"])
            .env("FW_TEST_ACL_PATH", path)
            .output().expect("PowerShell required for native Windows ACL regression");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let result = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        assert!(
            result.contains("O:") && result.contains("D:"),
            "Missing owner or DACL: {result}"
        );
        result
    }
    let f = Fixture::new();
    fs::write(f.a.join("x"), b"new").unwrap();
    let dest = f.b.join("x");
    fs::write(&dest, b"old").unwrap();
    let status = Command::new("icacls.exe")
        .arg(&dest)
        .arg("/inheritance:d")
        .status()
        .unwrap();
    assert!(
        status.success(),
        "Could not protect test DACL from inheritance"
    );
    let before = owner_and_dacl(&dest);
    let mut receipt =
        execute_merge_checkpoint_preserving_originals(f.checkpoint(), &mut context()).unwrap();
    assert!(receipt.completed(), "{:?}", receipt.failure());
    assert_eq!(
        owner_and_dacl(&receipt.checkpoint_directory().join("original-00000000.bin")),
        before
    );
    receipt.rollback(&mut context()).unwrap();
    assert_eq!(owner_and_dacl(&dest), before);
    assert_eq!(fs::read(&dest).unwrap(), b"old");
}

#[test]
fn rollback_preserves_replacement_file_object() {
    let f = Fixture::new();
    let dest = f.b.join("x");
    fs::write(f.a.join("x"), b"new").unwrap();
    fs::write(&dest, b"old").unwrap();
    let mut receipt =
        execute_merge_checkpoint_preserving_originals(f.checkpoint(), &mut context()).unwrap();
    assert!(receipt.completed(), "{:?}", receipt.failure());
    let replacement = FileSnapshot::capture(&dest, &mut context())
        .unwrap()
        .fingerprint(&mut context())
        .unwrap();
    let saved = receipt
        .checkpoint_directory()
        .join("original-00000000.replacement.bin");
    receipt.rollback(&mut context()).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), b"old");
    assert_eq!(
        FileSnapshot::capture(&saved, &mut context())
            .unwrap()
            .fingerprint(&mut context())
            .unwrap(),
        replacement
    );
}

#[test]
fn rollback_rejects_occupied_replacement_retention_path() {
    let f = Fixture::new();
    let dest = f.b.join("x");
    fs::write(f.a.join("x"), b"new").unwrap();
    fs::write(&dest, b"old").unwrap();
    let mut receipt =
        execute_merge_checkpoint_preserving_originals(f.checkpoint(), &mut context()).unwrap();
    assert!(receipt.completed(), "{:?}", receipt.failure());
    let saved = receipt
        .checkpoint_directory()
        .join("original-00000000.replacement.bin");
    fs::write(&saved, b"keep").unwrap();
    assert!(receipt.rollback(&mut context()).is_err());
    assert_eq!(fs::read(&dest).unwrap(), b"new");
    assert_eq!(fs::read(&saved).unwrap(), b"keep");
    assert_eq!(
        fs::read(receipt.checkpoint_directory().join("original-00000000.bin")).unwrap(),
        b"old"
    );
}

#[test]
fn rollback_retains_created_file_object() {
    let f = Fixture::new();
    fs::write(f.a.join("x"), b"new").unwrap();
    let mut receipt = execute_merge_checkpoint(f.checkpoint(), &mut context()).unwrap();
    assert!(receipt.completed(), "{:?}", receipt.failure());
    let target = f.b.join("x");
    let before = FileSnapshot::capture(&target, &mut context())
        .unwrap()
        .fingerprint(&mut context())
        .unwrap();
    let saved = receipt
        .checkpoint_directory()
        .join("rollback-created-00000001.bin");
    receipt.rollback(&mut context()).unwrap();
    assert!(!target.exists());
    assert_eq!(
        FileSnapshot::capture(&saved, &mut context())
            .unwrap()
            .fingerprint(&mut context())
            .unwrap(),
        before
    );
}

#[test]
fn rollback_refuses_recreated_parent_with_same_file_object() {
    let f = Fixture::new();
    fs::write(f.a.join("x"), b"new").unwrap();
    let mut receipt = execute_merge_checkpoint(f.checkpoint(), &mut context()).unwrap();
    assert!(receipt.completed(), "{:?}", receipt.failure());
    let old = f.b.with_extension("old");
    fs::rename(&f.b, &old).unwrap();
    fs::create_dir(&f.b).unwrap();
    fs::rename(old.join("x"), f.b.join("x")).unwrap();
    assert!(receipt.rollback(&mut context()).is_err());
    assert_eq!(fs::read(f.b.join("x")).unwrap(), b"new");
    assert_eq!(receipt.created_count(), 1);
}

#[test]
fn rollback_refuses_occupied_created_retention_path() {
    let f = Fixture::new();
    fs::write(f.a.join("x"), b"new").unwrap();
    let mut receipt = execute_merge_checkpoint(f.checkpoint(), &mut context()).unwrap();
    assert!(receipt.completed());
    let saved = receipt
        .checkpoint_directory()
        .join("rollback-created-00000001.bin");
    fs::write(&saved, b"keep").unwrap();
    assert!(receipt.rollback(&mut context()).is_err());
    assert_eq!(fs::read(f.b.join("x")).unwrap(), b"new");
    assert_eq!(fs::read(saved).unwrap(), b"keep");
}

#[cfg(windows)]
#[test]
fn rollback_retains_created_file_ntfs_stream() {
    fn stream(path: &std::path::Path) -> PathBuf {
        let mut name = path.as_os_str().to_os_string();
        name.push(":fileworks-test");
        PathBuf::from(name)
    }
    let f = Fixture::new();
    fs::write(f.a.join("x"), b"new").unwrap();
    let mut receipt = execute_merge_checkpoint(f.checkpoint(), &mut context()).unwrap();
    assert!(receipt.completed());
    let target = f.b.join("x");
    fs::write(stream(&target), b"keep alternate data").unwrap();
    receipt.rollback(&mut context()).unwrap();
    assert!(!target.exists());
    let saved = receipt
        .checkpoint_directory()
        .join("rollback-created-00000001.bin");
    assert_eq!(fs::read(stream(&saved)).unwrap(), b"keep alternate data");
}

// Use the real execution path, then simulate loss of the in-memory receipt and
// the final journal record. The filesystem contains the published replacement.
fn interrupted_replacement(f: &Fixture) -> PathBuf {
    fs::write(f.a.join("x"), b"new").unwrap();
    fs::write(f.b.join("x"), b"old").unwrap();
    let receipt =
        execute_merge_checkpoint_preserving_originals(f.checkpoint(), &mut context()).unwrap();
    assert!(receipt.completed(), "{:?}", receipt.failure());
    let directory = receipt.checkpoint_directory().to_path_buf();
    drop(receipt);
    let journal = directory.join("execution.jsonl");
    let text = fs::read_to_string(&journal).unwrap();
    let (before, last) = text.trim_end_matches('\n').rsplit_once('\n').unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(last).unwrap()["event"],
        "completed"
    );
    fs::write(journal, format!("{before}\n")).unwrap();
    directory
}

#[test]
fn crash_recovery_preserves_published_replacement_and_is_idempotent() {
    let f = Fixture::new();
    let directory = interrupted_replacement(&f);
    let destination = f.b.join("x");
    let replacement = FileSnapshot::capture(&destination, &mut context())
        .unwrap()
        .fingerprint(&mut context())
        .unwrap();
    assert!(restore_retained_original(&directory, 0, &destination, &mut context()).is_err());
    assert_eq!(
        restore_original_preserving_replacement(&directory, 0, &destination, &mut context())
            .unwrap(),
        OriginalRecoveryOutcome::Restored
    );
    assert_eq!(fs::read(&destination).unwrap(), b"old");
    let saved = directory.join("recovery-replacement-00000000.bin");
    assert_eq!(
        FileSnapshot::capture(saved, &mut context())
            .unwrap()
            .fingerprint(&mut context())
            .unwrap(),
        replacement
    );
    assert_eq!(
        restore_original_preserving_replacement(&directory, 0, &destination, &mut context())
            .unwrap(),
        OriginalRecoveryOutcome::OriginalAlreadyPresent
    );
}

#[test]
fn crash_recovery_rejects_modified_published_replacement() {
    let f = Fixture::new();
    let directory = interrupted_replacement(&f);
    let destination = f.b.join("x");
    fs::write(&destination, b"external").unwrap();
    assert!(
        restore_original_preserving_replacement(&directory, 0, &destination, &mut context())
            .is_err()
    );
    assert_eq!(fs::read(&destination).unwrap(), b"external");
    assert_eq!(
        fs::read(directory.join("original-00000000.bin")).unwrap(),
        b"old"
    );
}

#[test]
fn crash_recovery_rejects_occupied_replacement_retention_path() {
    let f = Fixture::new();
    let directory = interrupted_replacement(&f);
    let destination = f.b.join("x");
    let saved = directory.join("recovery-replacement-00000000.bin");
    fs::write(&saved, b"keep").unwrap();
    assert!(
        restore_original_preserving_replacement(&directory, 0, &destination, &mut context())
            .is_err()
    );
    assert_eq!(fs::read(&destination).unwrap(), b"new");
    assert_eq!(fs::read(saved).unwrap(), b"keep");
    assert_eq!(
        fs::read(directory.join("original-00000000.bin")).unwrap(),
        b"old"
    );
}

#[cfg(windows)]
#[test]
fn crash_recovery_retains_published_replacement_ntfs_stream() {
    let f = Fixture::new();
    let directory = interrupted_replacement(&f);
    let destination = f.b.join("x");
    let stream = |p: &std::path::Path| {
        let mut name = p.as_os_str().to_os_string();
        name.push(":fileworks-recovery");
        PathBuf::from(name)
    };
    fs::write(stream(&destination), b"extra").unwrap();
    assert_eq!(
        restore_original_preserving_replacement(&directory, 0, &destination, &mut context())
            .unwrap(),
        OriginalRecoveryOutcome::Restored
    );
    let saved = directory.join("recovery-replacement-00000000.bin");
    assert_eq!(fs::read(stream(&saved)).unwrap(), b"extra");
    assert_eq!(fs::read(&destination).unwrap(), b"old");
}

#[test]
fn crash_recovery_after_publish_before_created_record() {
    let f = Fixture::new();
    let directory = interrupted_replacement(&f);
    let journal = directory.join("execution.jsonl");
    let text = fs::read_to_string(&journal).unwrap();
    let (before, last) = text.trim_end_matches('\n').rsplit_once('\n').unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(last).unwrap()["event"],
        "created"
    );
    fs::write(journal, format!("{before}\n")).unwrap();
    let destination = f.b.join("x");
    assert_eq!(
        restore_original_preserving_replacement(&directory, 0, &destination, &mut context())
            .unwrap(),
        OriginalRecoveryOutcome::Restored
    );
    assert_eq!(fs::read(&destination).unwrap(), b"old");
    assert_eq!(
        fs::read(directory.join("recovery-replacement-00000000.bin")).unwrap(),
        b"new"
    );
}

#[test]
fn crash_recovery_after_replacement_retention_before_original_restore() {
    let f = Fixture::new();
    let directory = interrupted_replacement(&f);
    let destination = f.b.join("x");
    let saved = directory.join("recovery-replacement-00000000.bin");
    // Simulate a crash after the replacement retention move.
    let mut journal = fs::OpenOptions::new()
        .append(true)
        .open(directory.join("execution.jsonl"))
        .unwrap();
    use std::io::Write;
    writeln!(
        journal,
        "{}",
        serde_json::json!({"event":"recovery_retain_replacement_intent","path":destination})
    )
    .unwrap();
    journal.sync_all().unwrap();
    drop(journal);
    fs::rename(&destination, &saved).unwrap();
    assert_eq!(
        restore_original_preserving_replacement(&directory, 0, &destination, &mut context())
            .unwrap(),
        OriginalRecoveryOutcome::Restored
    );
    assert_eq!(fs::read(&destination).unwrap(), b"old");
    assert_eq!(fs::read(saved).unwrap(), b"new");
}

#[test]
fn interrupted_live_rollback_retains_both_versions() {
    let f = Fixture::new();
    fs::write(f.a.join("x"), b"new").unwrap();
    let destination = f.b.join("x");
    fs::write(&destination, b"old").unwrap();
    let receipt =
        execute_merge_checkpoint_preserving_originals(f.checkpoint(), &mut context()).unwrap();
    assert!(receipt.completed(), "{:?}", receipt.failure());
    let directory = receipt.checkpoint_directory().to_path_buf();
    drop(receipt);
    let replacement = directory.join("original-00000000.replacement.bin");
    let journal_path = directory.join("execution.jsonl");
    let mut journal = fs::OpenOptions::new()
        .append(true)
        .open(&journal_path)
        .unwrap();
    use std::io::Write;
    let expected = FileSnapshot::capture(&destination, &mut context())
        .unwrap()
        .fingerprint(&mut context())
        .unwrap();
    writeln!(journal, "{}", serde_json::json!({"event":"undo_intent", "path":destination, "retained":replacement, "expected":expected})).unwrap();
    journal.sync_all().unwrap();
    drop(journal);
    fs::rename(&destination, &replacement).unwrap();
    assert_eq!(
        restore_original_preserving_replacement(&directory, 0, &destination, &mut context())
            .unwrap(),
        OriginalRecoveryOutcome::Restored
    );
    assert_eq!(fs::read(&destination).unwrap(), b"old");
    assert_eq!(fs::read(&replacement).unwrap(), b"new");
    assert_eq!(
        restore_original_preserving_replacement(&directory, 0, &destination, &mut context())
            .unwrap(),
        OriginalRecoveryOutcome::OriginalAlreadyPresent
    );
}

// A real second volume cannot be assumed on CI. Run explicitly with a disposable
// writable directory on a different local filesystem (e.g. /dev/shm on Linux).
#[test]
#[ignore = "requires FW_TEST_OTHER_VOLUME on a different writable filesystem"]
fn cross_volume_create_only_refused_before_mutation() {
    let f = Fixture::new();
    let other = std::env::var_os("FW_TEST_OTHER_VOLUME").expect("Set FW_TEST_OTHER_VOLUME");
    let storage = tempfile::tempdir_in(other).unwrap();
    let checkpoint_root = storage.path().canonicalize().unwrap();
    fs::write(f.a.join("x"), b"new").unwrap();
    let preview =
        preview_folder_sync(&f.a, &f.b, None, SyncOptions::default(), &mut context()).unwrap();
    let plan = prepare_sync_plan(&preview, None, &mut context())
        .unwrap()
        .approve();
    let checkpoint = prepare_merge_checkpoint(plan, &checkpoint_root, &mut context()).unwrap();
    let directory = checkpoint.directory().to_path_buf();
    let error = execute_merge_checkpoint(checkpoint, &mut context()).unwrap_err();
    assert!(
        matches!(
            error,
            CompareError::InvalidInput(
                "Rollback retention requires the same filesystem for every destination"
            )
        ),
        "{error:?}"
    );
    assert!(!directory.join("execution.jsonl").exists());
    assert!(!f.b.join("x").exists());
    assert_eq!(fs::read(f.a.join("x")).unwrap(), b"new");
}
