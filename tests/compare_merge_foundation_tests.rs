use fileworks::core::compare_merge::{
    CompareContext, CompareError, CompareLimits, CompareMode, CompareOptions, CompareOutcome,
    CompareProgress, FileSnapshot,
};
use fileworks::core::identity::fingerprint_file;
use fileworks::core::storage::ScanCancellation;
use std::fs;
use std::path::PathBuf;

fn context(limits: CompareLimits) -> CompareContext {
    CompareContext::new(
        CompareOptions {
            limits,
            ..CompareOptions::default()
        },
        ScanCancellation::new(),
    )
}

#[test]
fn default_options_have_bounded_limits() {
    let options = CompareOptions::default();
    assert_eq!(options.mode, CompareMode::Content);
    assert_eq!(options.limits.max_entries(), 100_000);
    assert_eq!(options.limits.max_differences(), 10_000);
    assert_eq!(options.limits.max_read_bytes(), 16 * 1024 * 1024 * 1024);
}

#[test]
fn metadata_match_is_distinct_from_content_equality() {
    assert_ne!(
        CompareOutcome::MetadataMatchUnverified,
        CompareOutcome::IdenticalContent
    );
    assert_ne!(CompareOutcome::Different, CompareOutcome::IdenticalContent);
}

#[test]
fn invalid_limits_are_rejected() {
    for (entries, differences, bytes) in [
        (0, 1, 1),
        (1, 0, 1),
        (1, 1, 0),
        (1_000_001, 1, 1),
        (1, 100_001, 1),
        (1, 1, u64::MAX),
    ] {
        assert!(matches!(
            CompareLimits::new(entries, differences, bytes),
            Err(CompareError::InvalidInput(_))
        ));
    }
    assert!(CompareLimits::new(1_000_000, 100_000, 1 << 40).is_ok());
}

#[test]
fn entry_and_difference_budgets_are_independent() {
    let mut ctx = context(CompareLimits::new(1, 1, 1).unwrap());
    assert_eq!(ctx.progress(), CompareProgress::default());
    ctx.record_entry().unwrap();
    assert!(matches!(
        ctx.record_entry(),
        Err(CompareError::LimitExceeded(_))
    ));
    ctx.record_difference().unwrap();
    assert!(matches!(
        ctx.record_difference(),
        Err(CompareError::LimitExceeded(_))
    ));
    assert_eq!(ctx.progress().entries_seen, 1);
    assert_eq!(ctx.progress().differences_recorded, 1);
    assert_eq!(ctx.progress().bytes_read, 0);
}

#[test]
fn cancellation_is_shared_but_context_progress_is_independent() {
    let cancel = ScanCancellation::new();
    let mut first = CompareContext::new(CompareOptions::default(), cancel.clone());
    let mut second = context(CompareLimits::default());
    first.record_entry().unwrap();
    cancel.cancel();
    assert!(matches!(
        first.record_difference(),
        Err(CompareError::Cancelled)
    ));
    assert!(matches!(
        first.require_read_budget(1),
        Err(CompareError::Cancelled)
    ));
    second.record_entry().unwrap();
    assert_eq!(first.progress().differences_recorded, 0);
    assert_eq!(second.progress().entries_seen, 1);
}

#[test]
fn captures_identity_and_fingerprints_without_writing() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("Türkçe test.txt");
    fs::write(&path, b"hello").unwrap();
    let mut ctx = context(CompareLimits::default());
    let snapshot = FileSnapshot::capture(&path, &mut ctx).unwrap();
    assert_eq!(snapshot.path(), path.as_path());
    assert_eq!(snapshot.bytes(), 5);
    assert_eq!(
        snapshot.modified(),
        fs::metadata(&path).unwrap().modified().unwrap()
    );
    let actual = snapshot.fingerprint(&mut ctx).unwrap();
    assert_eq!(actual.identity, *snapshot.identity());
    assert_eq!(actual, fingerprint_file(&path).unwrap());
    assert_eq!(ctx.progress().bytes_read, 5);
    assert_eq!(fs::read(&path).unwrap(), b"hello");
}

#[test]
fn zero_length_file_has_valid_fingerprint_and_no_payload_reads() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("empty");
    fs::write(&path, []).unwrap();
    let mut ctx = context(CompareLimits::new(1, 1, 1).unwrap());
    let snap = FileSnapshot::capture(&path, &mut ctx).unwrap();
    assert_eq!(
        snap.fingerprint(&mut ctx).unwrap(),
        fingerprint_file(&path).unwrap()
    );
    assert_eq!(ctx.progress().bytes_read, 0);
}

#[test]
fn fingerprint_reads_multiple_chunks_with_exact_budget() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("large");
    let bytes = vec![0x42; 150_000];
    fs::write(&path, &bytes).unwrap();
    let mut ctx = context(CompareLimits::new(1, 1, bytes.len() as u64).unwrap());
    let snap = FileSnapshot::capture(&path, &mut ctx).unwrap();
    assert_eq!(
        snap.fingerprint(&mut ctx).unwrap().hash,
        blake3::hash(&bytes).to_hex().to_string()
    );
    assert_eq!(ctx.progress().bytes_read, bytes.len() as u64);
    assert!(matches!(
        snap.fingerprint(&mut ctx),
        Err(CompareError::LimitExceeded(_))
    ));
}

#[test]
fn read_budget_is_shared_across_snapshots() {
    let temp = tempfile::tempdir().unwrap();
    let a = temp.path().join("a");
    let b = temp.path().join("b");
    fs::write(&a, b"123").unwrap();
    fs::write(&b, b"456").unwrap();
    let mut ctx = context(CompareLimits::new(2, 1, 5).unwrap());
    let first = FileSnapshot::capture(&a, &mut ctx).unwrap();
    let second = FileSnapshot::capture(&b, &mut ctx).unwrap();
    first.fingerprint(&mut ctx).unwrap();
    assert!(matches!(
        second.fingerprint(&mut ctx),
        Err(CompareError::LimitExceeded(_))
    ));
    assert_eq!(ctx.progress().bytes_read, 3);
}

#[test]
fn missing_file_consumes_entry_budget() {
    let temp = tempfile::tempdir().unwrap();
    let mut ctx = context(CompareLimits::new(1, 1, 1).unwrap());
    assert!(FileSnapshot::capture(temp.path().join("missing"), &mut ctx).is_err());
    assert_eq!(ctx.progress().entries_seen, 1);
    assert!(matches!(
        FileSnapshot::capture(temp.path(), &mut ctx),
        Err(CompareError::LimitExceeded(_))
    ));
}

#[test]
fn rejects_directories_relative_nul_and_oversized_paths() {
    let temp = tempfile::tempdir().unwrap();
    let mut ctx = context(CompareLimits::default());
    for path in [
        temp.path().to_path_buf(),
        PathBuf::from("relative"),
        temp.path().join("nul\0name"),
        temp.path().join("a".repeat(128 * 1024 + 1)),
        temp.path().join("../name"),
    ] {
        assert!(FileSnapshot::capture(path, &mut ctx).is_err());
    }
    assert_eq!(ctx.progress().bytes_read, 0);
}

#[test]
fn rejects_cancelled_capture_and_fingerprint() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("a");
    fs::write(&path, b"data").unwrap();
    let cancel = ScanCancellation::new();
    let mut ctx = CompareContext::new(CompareOptions::default(), cancel.clone());
    let snap = FileSnapshot::capture(&path, &mut ctx).unwrap();
    cancel.cancel();
    assert!(matches!(snap.verify(&ctx), Err(CompareError::Cancelled)));
    assert!(matches!(
        snap.fingerprint(&mut ctx),
        Err(CompareError::Cancelled)
    ));
    assert!(matches!(
        FileSnapshot::capture(&path, &mut ctx),
        Err(CompareError::Cancelled)
    ));
    assert_eq!(ctx.progress().bytes_read, 0);
    assert_eq!(ctx.progress().entries_seen, 1);
}

#[test]
fn rejects_changed_length_before_reading() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("a");
    fs::write(&path, b"before").unwrap();
    let mut ctx = context(CompareLimits::default());
    let snap = FileSnapshot::capture(&path, &mut ctx).unwrap();
    fs::write(&path, b"after").unwrap();
    assert!(matches!(
        snap.verify(&ctx),
        Err(CompareError::SnapshotChanged)
    ));
    assert!(matches!(
        snap.fingerprint(&mut ctx),
        Err(CompareError::SnapshotChanged)
    ));
    assert_eq!(ctx.progress().bytes_read, 0);
}

#[test]
fn rejects_same_size_file_replacement() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("a");
    let old = temp.path().join("old");
    fs::write(&path, b"same").unwrap();
    let mut ctx = context(CompareLimits::default());
    let snap = FileSnapshot::capture(&path, &mut ctx).unwrap();
    fs::rename(&path, &old).unwrap();
    fs::write(&path, b"same").unwrap();
    assert!(matches!(
        snap.verify(&ctx),
        Err(CompareError::SnapshotChanged)
    ));
    assert!(matches!(
        snap.fingerprint(&mut ctx),
        Err(CompareError::SnapshotChanged)
    ));
    assert_eq!(ctx.progress().bytes_read, 0);
    assert_eq!(fs::read(old).unwrap(), b"same");
}

#[test]
fn deleted_file_cannot_be_verified() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("a");
    fs::write(&path, b"data").unwrap();
    let mut ctx = context(CompareLimits::default());
    let snap = FileSnapshot::capture(&path, &mut ctx).unwrap();
    fs::remove_file(&path).unwrap();
    assert!(matches!(snap.verify(&ctx), Err(CompareError::Io(_))));
    assert!(snap.fingerprint(&mut ctx).is_err());
}

#[test]
fn hard_link_alias_has_same_identity() {
    let temp = tempfile::tempdir().unwrap();
    let a = temp.path().join("a");
    let b = temp.path().join("b");
    fs::write(&a, b"data").unwrap();
    fs::hard_link(&a, &b).unwrap();
    let mut ctx = context(CompareLimits::default());
    let first = FileSnapshot::capture(&a, &mut ctx).unwrap();
    let second = FileSnapshot::capture(&b, &mut ctx).unwrap();
    assert_eq!(first.identity(), second.identity());
    assert_ne!(first.path(), second.path());
}

#[cfg(unix)]
#[test]
fn rejects_symlink_and_preserves_non_utf8_path() {
    use std::os::unix::ffi::OsStringExt;
    let temp = tempfile::tempdir().unwrap();
    let path = temp
        .path()
        .join(std::ffi::OsString::from_vec(vec![b'a', 0xff]));
    let link = temp.path().join("link");
    fs::write(&path, b"data").unwrap();
    std::os::unix::fs::symlink(&path, &link).unwrap();
    let mut ctx = context(CompareLimits::default());
    assert!(FileSnapshot::capture(&link, &mut ctx).is_err());
    let snap = FileSnapshot::capture(&path, &mut ctx).unwrap();
    assert_eq!(snap.path(), path.as_path());
    assert_eq!(snap.fingerprint(&mut ctx).unwrap().bytes, 4);
}

#[cfg(windows)]
#[test]
fn rejects_windows_ads_and_ambiguous_suffixes() {
    let mut ctx = context(CompareLimits::default());
    for path in [r"C:\file.txt:stream", r"C:\file.txt.", r"C:\file.txt "] {
        assert!(matches!(
            FileSnapshot::capture(std::path::Path::new(path), &mut ctx),
            Err(CompareError::InvalidInput(_))
        ));
    }
}
