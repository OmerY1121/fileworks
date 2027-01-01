use fileonaut::core::storage::{PassportStore, ScanCancellation};
use std::fs;
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};
use tempfile::tempdir;

fn store(root: &Path) -> PassportStore {
    PassportStore::open(root.join("passports.sqlite")).unwrap()
}

#[test]
fn creates_passport_with_content_hash() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = root.path().join("a.txt");

    fs::write(&path, b"hello").unwrap();

    let mut store = store(db.path());

    let record = store.track(&path, &ScanCancellation::new()).unwrap();

    assert_eq!(record.id.len(), 32);
    assert!(record.latest.initial);
    assert_eq!(record.latest.sequence, 1);
    assert_eq!(
        record.latest.observation.blake3,
        blake3::hash(b"hello").to_hex().to_string(),
    );
    assert_eq!(record.latest.observation.metadata.logical_bytes, 5,);
}

#[test]
fn passport_persists_after_reopening() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = root.path().join("a.txt");

    fs::write(&path, b"hello").unwrap();

    let record = {
        let mut store = store(db.path());

        store.track(&path, &ScanCancellation::new()).unwrap()
    };

    let reopened = store(db.path());

    assert_eq!(reopened.get(&record.id).unwrap(), record,);
}

#[test]
fn unchanged_file_does_not_create_history_event() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = root.path().join("a.txt");

    fs::write(&path, b"hello").unwrap();

    let mut store = store(db.path());
    let cancellation = ScanCancellation::new();

    let first = store.track(&path, &cancellation).unwrap();

    let second = store.refresh(&first.id, &path, &cancellation).unwrap();

    assert_eq!(first, second);
    assert_eq!(store.history(&first.id, 0, 10).unwrap().len(), 1,);
}

#[test]
fn detects_content_change_without_size_change() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = root.path().join("a.txt");

    fs::write(&path, b"hello").unwrap();

    let mut store = store(db.path());
    let cancellation = ScanCancellation::new();

    let first = store.track(&path, &cancellation).unwrap();

    let modified = fs::metadata(&path).unwrap().modified().unwrap();

    fs::write(&path, b"world").unwrap();

    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(modified))
        .unwrap();

    let second = store.refresh(&first.id, &path, &cancellation).unwrap();

    assert_eq!(first.id, second.id);
    assert!(second.latest.content_changed);
    assert_eq!(second.latest.sequence, 2);
}

#[test]
fn renamed_file_retains_passport_identity() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();

    let old = root.path().join("a.txt");
    let new = root.path().join("renamed.txt");

    fs::write(&old, b"hello").unwrap();

    let mut store = store(db.path());
    let cancellation = ScanCancellation::new();

    let first = store.track(&old, &cancellation).unwrap();

    fs::rename(&old, &new).unwrap();

    let second = store.refresh(&first.id, &new, &cancellation).unwrap();

    assert_eq!(first.id, second.id);
    assert!(second.latest.path_changed);
    assert!(!second.latest.content_changed);
}

#[test]
fn hard_link_is_same_tracked_identity() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();

    let path = root.path().join("a.txt");
    let alias = root.path().join("alias.txt");

    fs::write(&path, b"hello").unwrap();

    let mut store = store(db.path());
    let cancellation = ScanCancellation::new();

    let first = store.track(&path, &cancellation).unwrap();

    fs::hard_link(&path, &alias).unwrap();

    let second = store.refresh(&first.id, &alias, &cancellation).unwrap();

    assert_eq!(first.id, second.id);
    assert!(second.latest.path_changed);
    assert!(!second.latest.content_changed);
}

#[test]
fn independent_file_cannot_replace_tracked_identity() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();

    let first_path = root.path().join("a.txt");
    let second_path = root.path().join("b.txt");

    fs::write(&first_path, b"same").unwrap();
    fs::write(&second_path, b"same").unwrap();

    let mut store = store(db.path());
    let cancellation = ScanCancellation::new();

    let first = store.track(first_path, &cancellation).unwrap();

    assert!(
        store
            .refresh(&first.id, second_path, &cancellation,)
            .is_err()
    );

    assert_eq!(store.get(&first.id).unwrap(), first);
}

#[test]
fn duplicate_tracking_is_rejected() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = root.path().join("a.txt");

    fs::write(&path, b"hello").unwrap();

    let mut store = store(db.path());
    let cancellation = ScanCancellation::new();

    let first = store.track(&path, &cancellation).unwrap();

    assert!(store.track(&path, &cancellation).is_err());
    assert_eq!(store.get(&first.id).unwrap(), first);
}

#[test]
fn associates_independent_matching_copy() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();

    let source = root.path().join("a.txt");
    let target = root.path().join("copy.txt");

    fs::write(&source, b"hello").unwrap();
    fs::copy(&source, &target).unwrap();

    let mut store = store(db.path());
    let cancellation = ScanCancellation::new();

    let first = store.track(&source, &cancellation).unwrap();

    let second = store
        .associate_copy(&first.id, &target, &cancellation)
        .unwrap();

    assert_ne!(first.id, second.id);
    assert_eq!(second.associated_source.as_deref(), Some(first.id.as_str()),);

    assert_eq!(
        first.latest.observation.blake3,
        second.latest.observation.blake3,
    );
}

#[test]
fn different_content_cannot_be_associated_as_copy() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();

    let a = root.path().join("a.txt");
    let b = root.path().join("b.txt");

    fs::write(&a, b"hello").unwrap();
    fs::write(&b, b"world").unwrap();

    let mut store = store(db.path());
    let cancellation = ScanCancellation::new();

    let first = store.track(a, &cancellation).unwrap();

    assert!(store.associate_copy(&first.id, b, &cancellation,).is_err());
}

#[test]
fn hard_link_cannot_be_associated_as_independent_copy() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();

    let a = root.path().join("a.txt");
    let b = root.path().join("b.txt");

    fs::write(&a, b"hello").unwrap();
    fs::hard_link(&a, &b).unwrap();

    let mut store = store(db.path());
    let cancellation = ScanCancellation::new();

    let first = store.track(a, &cancellation).unwrap();

    assert!(store.associate_copy(&first.id, b, &cancellation,).is_err());
}

#[test]
fn stale_source_requires_refresh_before_association() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();

    let a = root.path().join("a.txt");
    let b = root.path().join("b.txt");

    fs::write(&a, b"old").unwrap();

    let mut store = store(db.path());
    let cancellation = ScanCancellation::new();

    let first = store.track(&a, &cancellation).unwrap();

    fs::write(&a, b"new content").unwrap();
    fs::copy(&a, &b).unwrap();

    assert!(store.associate_copy(&first.id, &b, &cancellation,).is_err());

    store.refresh(&first.id, &a, &cancellation).unwrap();

    assert!(store.associate_copy(&first.id, &b, &cancellation,).is_ok());
}

#[test]
fn history_supports_pagination_and_metadata_changes() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = root.path().join("a.txt");

    fs::write(&path, b"hello").unwrap();

    let mut store = store(db.path());
    let cancellation = ScanCancellation::new();

    let first = store.track(&path, &cancellation).unwrap();

    let file = fs::OpenOptions::new().write(true).open(&path).unwrap();

    file.set_times(
        fs::FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(1_600_000_000)),
    )
    .unwrap();

    drop(file);

    let second = store.refresh(&first.id, &path, &cancellation).unwrap();

    assert!(second.latest.metadata_changed);
    assert!(!second.latest.content_changed);

    let page1 = store.history(&first.id, 0, 1).unwrap();
    let page2 = store.history(&first.id, 1, 1).unwrap();

    assert_eq!(page1[0].sequence, 1);
    assert_eq!(page2[0].sequence, 2);

    assert!(store.history(&first.id, 0, 0).is_err());
    assert!(store.history(&first.id, 0, 1001).is_err());
}

#[test]
fn exports_structured_json_history() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = root.path().join("a.txt");

    fs::write(&path, b"hello").unwrap();

    let mut store = store(db.path());

    let record = store.track(&path, &ScanCancellation::new()).unwrap();

    let json: serde_json::Value =
        serde_json::from_str(&store.export_json(&record.id).unwrap()).unwrap();

    assert_eq!(json["schema_version"], 1);
    assert_eq!(json["hash_algorithm"], "BLAKE3");
    assert_eq!(json["passport"]["id"], record.id);
    assert_eq!(json["history"].as_array().unwrap().len(), 1);
}

#[test]
fn deleting_source_clears_association_without_deleting_files() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();

    let a = root.path().join("a.txt");
    let b = root.path().join("b.txt");

    fs::write(&a, b"hello").unwrap();
    fs::copy(&a, &b).unwrap();

    let mut store = store(db.path());
    let cancellation = ScanCancellation::new();

    let first = store.track(&a, &cancellation).unwrap();

    let second = store.associate_copy(&first.id, &b, &cancellation).unwrap();

    assert!(store.delete(&first.id).unwrap());
    assert!(!store.delete(&first.id).unwrap());
    assert!(store.get(&first.id).is_err());

    assert!(store.get(&second.id).unwrap().associated_source.is_none());

    assert_eq!(fs::read(a).unwrap(), b"hello");
    assert_eq!(fs::read(b).unwrap(), b"hello");
}

#[test]
fn clear_all_preserves_original_files() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = root.path().join("a.txt");

    fs::write(&path, b"important").unwrap();

    let mut store = store(db.path());

    let record = store.track(&path, &ScanCancellation::new()).unwrap();

    store.clear_all().unwrap();

    assert!(store.get(&record.id).is_err());
    assert_eq!(fs::read(path).unwrap(), b"important");
}

#[test]
fn cancelled_observation_preserves_previous_record() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = root.path().join("a.txt");

    fs::write(&path, b"old").unwrap();

    let mut store = store(db.path());

    let first = store.track(&path, &ScanCancellation::new()).unwrap();

    fs::write(&path, b"new content").unwrap();

    let cancellation = ScanCancellation::new();
    cancellation.cancel();

    assert!(store.refresh(&first.id, &path, &cancellation,).is_err());

    assert_eq!(store.get(&first.id).unwrap(), first);
}

#[test]
fn rejects_unrelated_database() {
    let db = tempdir().unwrap();
    let path = db.path().join("other.sqlite");

    let connection = rusqlite::Connection::open(&path).unwrap();

    connection
        .execute_batch("CREATE TABLE unrelated(id INTEGER);")
        .unwrap();

    drop(connection);

    assert!(PassportStore::open(&path).is_err());
}

#[cfg(unix)]
#[test]
fn native_paths_preserve_non_utf8_names() {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};

    let db = tempdir().unwrap();
    let root = tempdir().unwrap();

    let name = std::ffi::OsString::from_vec(vec![b'a', 0xff, b'b']);

    let path = root.path().join(name);

    fs::write(&path, b"hello").unwrap();

    let mut store = store(db.path());

    let record = store.track(&path, &ScanCancellation::new()).unwrap();

    assert_eq!(
        record.latest.observation.path_bytes,
        path.as_os_str().as_bytes(),
    );
}

#[test]
fn rejects_directory_passport_sidecar() {
    let db = tempdir().unwrap();
    let path = db.path().join("passports.sqlite");
    fs::create_dir(db.path().join("passports.sqlite-journal")).unwrap();
    assert!(PassportStore::open(&path).is_err());
    assert!(!path.exists());
}

#[cfg(unix)]
#[test]
fn rejects_passport_symlink_sidecar() {
    let db = tempdir().unwrap();
    let path = db.path().join("passports.sqlite");
    let target = db.path().join("important.txt");
    fs::write(&target, b"important").unwrap();
    std::os::unix::fs::symlink(&target, db.path().join("passports.sqlite-wal")).unwrap();
    assert!(PassportStore::open(&path).is_err());
    assert!(!path.exists());
    assert_eq!(fs::read(target).unwrap(), b"important");
}
