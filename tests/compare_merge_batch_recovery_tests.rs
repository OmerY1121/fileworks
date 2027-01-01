use fileonaut::core::compare_merge::*;
use fileonaut::core::storage::ScanCancellation;
use std::{fs, path::PathBuf};

fn context() -> CompareContext {
    CompareContext::new(CompareOptions::default(), ScanCancellation::new())
}

struct Case {
    _root: tempfile::TempDir,
    central: PathBuf,
    approved: Vec<(PathBuf, PathBuf)>,
}

impl Case {
    fn new(multi: bool, interrupt: bool) -> Self {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().canonicalize().unwrap();
        let a = dir.join("a");
        let b = dir.join("b");
        let state = dir.join("state");
        for p in [&a, &b, &state] {
            fs::create_dir(p).unwrap();
        }
        for name in ["x", "y"] {
            fs::write(a.join(name), b"replacement").unwrap();
            fs::write(b.join(name), b"old").unwrap();
        }
        let preview =
            preview_folder_sync(&a, &b, None, SyncOptions::default(), &mut context()).unwrap();
        let plan = prepare_sync_plan(&preview, None, &mut context())
            .unwrap()
            .approve();
        let receipt = if multi {
            prepare_multi_volume_checkpoint(plan, &state, &[], &mut context())
                .unwrap()
                .execute_multi_volume_preserving_originals(&mut context())
                .unwrap()
        } else {
            let cp = prepare_merge_checkpoint(plan, &state, &mut context()).unwrap();
            execute_merge_checkpoint_preserving_originals(cp, &mut context()).unwrap()
        };
        assert!(receipt.completed(), "{:?}", receipt.failure());
        let central = receipt.checkpoint_directory().to_owned();
        drop(receipt);
        if interrupt {
            let journal = central.join("execution.jsonl");
            let text = fs::read_to_string(&journal).unwrap();
            let (prefix, last) = text.trim_end().rsplit_once('\n').unwrap();
            assert!(last.contains("completed"));
            fs::write(journal, format!("{prefix}\n")).unwrap();
        }
        let approved = ["x", "y"]
            .map(|name| (b.join(name), central.clone()))
            .to_vec();
        Self {
            _root: root,
            central,
            approved,
        }
    }

    fn recover(&self) -> CompareResult<Vec<Option<OriginalRecoveryOutcome>>> {
        MergeCheckpoint::recover_batch_preserving_replacements(
            &self.central,
            &self.approved,
            &mut context(),
        )
    }

    fn unchanged(&self) {
        let journal = self.central.join("execution.jsonl");
        let before = fs::read(&journal).unwrap();
        assert!(self.recover().is_err());
        assert_eq!(fs::read(journal).unwrap(), before);
        for (path, _) in &self.approved {
            assert_eq!(fs::read(path).unwrap(), b"replacement");
        }
    }
}

#[test]
fn recovers_both_with_retry() {
    let f = Case::new(true, true);
    assert_eq!(
        f.recover().unwrap(),
        vec![Some(OriginalRecoveryOutcome::Restored); 2]
    );
    for (i, (path, _)) in f.approved.iter().enumerate() {
        assert_eq!(fs::read(path).unwrap(), b"old");
        assert_eq!(
            fs::read(f.central.join(format!("recovery-replacement-{i:08}.bin"))).unwrap(),
            b"replacement"
        );
    }
    assert_eq!(
        f.recover().unwrap(),
        vec![Some(OriginalRecoveryOutcome::OriginalAlreadyPresent); 2]
    );
}

#[test]
fn schema_one_batch() {
    let f = Case::new(false, true);
    assert_eq!(
        f.recover().unwrap(),
        vec![Some(OriginalRecoveryOutcome::Restored); 2]
    );
}

#[test]
fn resume_partial_batch() {
    let f = Case::new(true, true);
    MergeCheckpoint::restore_multi_volume_preserving_replacement(
        &f.central,
        &f.central,
        1,
        &f.approved[1].0,
        &mut context(),
    )
    .unwrap();
    assert_eq!(
        f.recover().unwrap(),
        vec![
            Some(OriginalRecoveryOutcome::Restored),
            Some(OriginalRecoveryOutcome::OriginalAlreadyPresent)
        ]
    );
}

#[test]
fn completed_run_is_untouched() {
    Case::new(true, false).unchanged();
}

#[test]
fn corrupt_first_backup_blocks_last_move() {
    let f = Case::new(true, true);
    fs::write(f.central.join("backup-00000000.bin"), b"bad").unwrap();
    f.unchanged();
}

#[test]
fn occupied_save_name_blocks_entire_batch() {
    let f = Case::new(true, true);
    let path = f.central.join("recovery-replacement-00000000.bin");
    fs::write(&path, b"external").unwrap();
    f.unchanged();
    assert_eq!(fs::read(path).unwrap(), b"external");
}

#[test]
fn reordered_approval_is_rejected() {
    let mut f = Case::new(true, true);
    f.approved.swap(0, 1);
    f.unchanged();
}

#[test]
fn wrong_storage_is_rejected() {
    let mut f = Case::new(true, true);
    f.approved[0].1 = f.central.join("unknown");
    f.unchanged();
}

#[test]
fn truncated_journal_is_rejected() {
    let f = Case::new(true, true);
    let path = f.central.join("execution.jsonl");
    let mut bytes = fs::read(&path).unwrap();
    assert_eq!(bytes.pop(), Some(b'\n'));
    fs::write(path, bytes).unwrap();
    f.unchanged();
}

#[test]
fn cancelled_batch_can_retry() {
    let f = Case::new(true, true);
    let token = ScanCancellation::new();
    token.cancel();
    let mut ctx = CompareContext::new(CompareOptions::default(), token);
    assert!(
        MergeCheckpoint::recover_batch_preserving_replacements(&f.central, &f.approved, &mut ctx)
            .is_err()
    );
    assert_eq!(
        f.recover().unwrap(),
        vec![Some(OriginalRecoveryOutcome::Restored); 2]
    );
}
