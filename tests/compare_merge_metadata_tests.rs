//! Compare & Merge only. All inputs live in a fresh disposable directory.
use fileworks::core::compare_merge::*;
use fileworks::core::storage::ScanCancellation;
use std::{fs, path::PathBuf};

fn context() -> CompareContext {
    CompareContext::new(CompareOptions::default(), ScanCancellation::new())
}

struct Fixture {
    _temp: tempfile::TempDir,
    source: PathBuf,
    destination: PathBuf,
    state: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let left = root.join("left");
        let right = root.join("right");
        let state = root.join("state");
        for dir in [&left, &right, &state] {
            fs::create_dir(dir).unwrap();
        }
        let source = left.join("x");
        fs::write(&source, b"new version").unwrap();
        Self {
            _temp: temp,
            source,
            destination: right.join("x"),
            state,
        }
    }

    fn prepare(&self) -> MergeCheckpoint {
        let preview = preview_folder_sync(
            self.source.parent().unwrap(),
            self.destination.parent().unwrap(),
            None,
            SyncOptions::default(),
            &mut context(),
        )
        .unwrap();
        let plan = prepare_sync_plan(&preview, None, &mut context())
            .unwrap()
            .approve();
        prepare_merge_checkpoint(plan, &self.state, &mut context()).unwrap()
    }
}

#[test]
fn insufficient_copy_budget_leaves_original_in_place() {
    let f = Fixture::new();
    fs::write(&f.destination, b"old").unwrap();
    let cp = f.prepare();
    let mut probe = context();
    cp.plan().revalidate(&mut probe).unwrap();
    let limits = CompareLimits::new(10000, 10000, probe.progress().bytes_read + 3).unwrap();
    let mut ctx = CompareContext::new(
        CompareOptions {
            limits,
            ..CompareOptions::default()
        },
        ScanCancellation::new(),
    );
    let receipt = execute_merge_checkpoint_preserving_originals(cp, &mut ctx).unwrap();
    assert!(matches!(
        receipt.failure(),
        Some(CompareError::LimitExceeded(_))
    ));
    assert_eq!(receipt.created_count(), 0);
    assert!(
        !receipt
            .checkpoint_directory()
            .join("original-00000000.bin")
            .exists()
    );
    assert_eq!(fs::read(&f.destination).unwrap(), b"old");
    assert_eq!(
        fs::read_dir(f.destination.parent().unwrap())
            .unwrap()
            .count(),
        1
    );
}

#[test]
fn replacement_still_retains_both_objects_after_undo() {
    let f = Fixture::new();
    fs::write(&f.destination, b"old").unwrap();
    let mut receipt =
        execute_merge_checkpoint_preserving_originals(f.prepare(), &mut context()).unwrap();
    assert!(receipt.completed(), "{:?}", receipt.failure());
    assert_eq!(fs::read(&f.destination).unwrap(), b"new version");
    receipt.rollback(&mut context()).unwrap();
    assert_eq!(fs::read(&f.destination).unwrap(), b"old");
    assert_eq!(
        fs::read(
            receipt
                .checkpoint_directory()
                .join("original-00000000.replacement.bin")
        )
        .unwrap(),
        b"new version"
    );
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::path::Path;
    use std::process::Command;

    fn stream(base: &Path, label: &str) -> PathBuf {
        let mut name = base.as_os_str().to_owned();
        name.push(":");
        name.push(label);
        PathBuf::from(name)
    }

    fn protect(file: &Path) {
        assert!(
            Command::new("icacls.exe")
                .arg(file)
                .arg("/inheritance:d")
                .status()
                .unwrap()
                .success()
        );
    }

    fn security(file: &Path) -> String {
        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", "$ErrorActionPreference='Stop'; $s=[System.Security.AccessControl.AccessControlSections]'Access, Owner'; [System.IO.File]::GetAccessControl($env:FW_TEST_PATH,$s).GetSecurityDescriptorSddlForm($s)"])
            .env("FW_TEST_PATH", file).output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains("O:") && text.contains("D:"));
        text
    }

    #[test]
    fn protected_source_dacl_and_owner_reach_new_file() {
        let f = Fixture::new();
        protect(&f.source);
        let expected = security(&f.source);
        let receipt = execute_merge_checkpoint(f.prepare(), &mut context()).unwrap();
        assert!(receipt.completed(), "{:?}", receipt.failure());
        assert_eq!(security(&f.destination), expected);
    }

    #[test]
    fn binary_empty_and_zone_streams_survive_copy() {
        let f = Fixture::new();
        let items: [(&str, &[u8]); 3] = [
            ("Zone.Identifier", b"[ZoneTransfer]\r\nZoneId=3\r\n"),
            ("fw-binary", b"\x00\xff\x01"),
            ("fw-empty", b""),
        ];
        for (name, bytes) in items {
            fs::write(stream(&f.source, name), bytes).unwrap();
        }
        let receipt = execute_merge_checkpoint(f.prepare(), &mut context()).unwrap();
        assert!(receipt.completed(), "{:?}", receipt.failure());
        for (name, bytes) in items {
            assert_eq!(fs::read(stream(&f.destination, name)).unwrap(), bytes);
        }
    }

    #[test]
    fn source_ads_changed_after_approval_blocks_execution() {
        let f = Fixture::new();
        let ads = stream(&f.source, "fw");
        fs::write(&ads, b"123").unwrap();
        let cp = f.prepare();
        fs::write(ads, b"456").unwrap();
        assert!(execute_merge_checkpoint(cp, &mut context()).is_err());
        assert!(!f.destination.exists());
    }

    #[test]
    fn destination_ads_changed_after_approval_blocks_replacement() {
        let f = Fixture::new();
        fs::write(&f.destination, b"old").unwrap();
        let cp = f.prepare();
        fs::write(stream(&f.destination, "fw"), b"external").unwrap();
        assert!(execute_merge_checkpoint_preserving_originals(cp, &mut context()).is_err());
        assert_eq!(fs::read(&f.destination).unwrap(), b"old");
        assert_eq!(fs::read(stream(&f.destination, "fw")).unwrap(), b"external");
    }

    #[test]
    fn dacl_change_after_approval_blocks_execution() {
        let f = Fixture::new();
        let cp = f.prepare();
        protect(&f.source);
        assert!(execute_merge_checkpoint(cp, &mut context()).is_err());
        assert!(!f.destination.exists());
    }

    #[test]
    fn rollback_keeps_old_and_new_streams_separate() {
        let f = Fixture::new();
        fs::write(&f.destination, b"old").unwrap();
        fs::write(stream(&f.destination, "fw"), b"target").unwrap();
        fs::write(stream(&f.source, "fw"), b"source").unwrap();
        protect(&f.source);
        let old = security(&f.destination);
        let new = security(&f.source);
        let mut receipt =
            execute_merge_checkpoint_preserving_originals(f.prepare(), &mut context()).unwrap();
        assert!(receipt.completed(), "{:?}", receipt.failure());
        assert_eq!(security(&f.destination), new);
        assert_eq!(fs::read(stream(&f.destination, "fw")).unwrap(), b"source");
        receipt.rollback(&mut context()).unwrap();
        let saved = receipt
            .checkpoint_directory()
            .join("original-00000000.replacement.bin");
        assert_eq!(security(&saved), new);
        assert_eq!(security(&f.destination), old);
        assert_eq!(fs::read(stream(&saved, "fw")).unwrap(), b"source");
        assert_eq!(fs::read(stream(&f.destination, "fw")).unwrap(), b"target");
    }
}
