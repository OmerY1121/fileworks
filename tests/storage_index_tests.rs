use fileonaut::core::storage::{
    IndexChanges, IndexRefresh, ScanCancellation, ScanCompletion, ScanLimits, StorageIndex,
};
use std::fs;
use std::num::NonZeroUsize;
use std::path::Path;
use tempfile::tempdir;

fn refresh(index: &mut StorageIndex, root: &Path) -> IndexChanges {
    match index
        .refresh(root, ScanLimits::default(), &ScanCancellation::new())
        .unwrap()
    {
        IndexRefresh::Updated(changes) => changes,
        other => panic!("Unexpected refresh: {other:?}"),
    }
}

#[test]
fn creates_valid_index() {
    let db = tempdir().unwrap();

    let index = StorageIndex::open(db.path().join("index.sqlite")).unwrap();

    index.check_integrity().unwrap();
}

#[test]
fn first_refresh_indexes_files() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();

    fs::write(root.path().join("a.txt"), b"123").unwrap();
    fs::write(root.path().join("b.txt"), b"456").unwrap();

    let mut index = StorageIndex::open(db.path().join("index.sqlite")).unwrap();

    let changes = refresh(&mut index, root.path());

    assert_eq!(changes.added, 2);
    assert_eq!(index.count(root.path()).unwrap(), 2);
    assert!(index.last_refresh(root.path()).unwrap().is_some());
}

#[test]
fn detects_unchanged_files() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();

    fs::write(root.path().join("a.txt"), b"123").unwrap();

    let mut index = StorageIndex::open(db.path().join("index.sqlite")).unwrap();

    refresh(&mut index, root.path());

    let changes = refresh(&mut index, root.path());

    assert_eq!(changes.unchanged, 1);
    assert_eq!(changes.added, 0);
    assert_eq!(changes.changed, 0);
    assert_eq!(changes.removed, 0);
}

#[test]
fn detects_added_changed_and_removed_files() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();

    fs::write(root.path().join("a.txt"), b"old").unwrap();
    fs::write(root.path().join("b.txt"), b"remove").unwrap();

    let mut index = StorageIndex::open(db.path().join("index.sqlite")).unwrap();

    refresh(&mut index, root.path());

    fs::write(root.path().join("a.txt"), b"new data").unwrap();
    fs::remove_file(root.path().join("b.txt")).unwrap();
    fs::write(root.path().join("c.txt"), b"added").unwrap();

    let changes = refresh(&mut index, root.path());

    assert_eq!(changes.added, 1);
    assert_eq!(changes.changed, 1);
    assert_eq!(changes.removed, 1);
    assert_eq!(index.count(root.path()).unwrap(), 2);
}

#[test]
fn persists_records_after_reopening() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();

    let path = db.path().join("index.sqlite");

    fs::write(root.path().join("a.txt"), b"data").unwrap();

    {
        let mut index = StorageIndex::open(&path).unwrap();
        refresh(&mut index, root.path());
    }

    let index = StorageIndex::open(path).unwrap();

    assert_eq!(index.count(root.path()).unwrap(), 1);

    let files = index.page(root.path(), 0, 10).unwrap();

    assert_eq!(files[0].observation.logical_bytes, 4);
}

#[test]
fn cancelled_refresh_preserves_previous_snapshot() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();

    let path = root.path().join("a.txt");

    fs::write(&path, b"old").unwrap();

    let mut index = StorageIndex::open(db.path().join("index.sqlite")).unwrap();

    refresh(&mut index, root.path());

    fs::remove_file(path).unwrap();

    let cancellation = ScanCancellation::new();
    cancellation.cancel();

    let result = index
        .refresh(root.path(), ScanLimits::default(), &cancellation)
        .unwrap();

    assert!(matches!(
        result,
        IndexRefresh::Incomplete {
            completion: ScanCompletion::Cancelled,
            ..
        }
    ));

    assert_eq!(index.count(root.path()).unwrap(), 1);
}

#[test]
fn entry_limit_preserves_previous_snapshot() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();

    for i in 0..5 {
        fs::write(root.path().join(format!("{i}.txt")), b"data").unwrap();
    }

    let mut index = StorageIndex::open(db.path().join("index.sqlite")).unwrap();

    refresh(&mut index, root.path());

    let limits = ScanLimits {
        max_visited_entries: NonZeroUsize::new(2).unwrap(),
        ..ScanLimits::default()
    };

    let result = index
        .refresh(root.path(), limits, &ScanCancellation::new())
        .unwrap();

    assert!(matches!(
        result,
        IndexRefresh::Incomplete {
            completion: ScanCompletion::EntryLimitReached,
            ..
        }
    ));

    assert_eq!(index.count(root.path()).unwrap(), 5);
}

#[test]
fn supports_paginated_results() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();

    for i in 0..7 {
        fs::write(root.path().join(format!("{i}.txt")), b"data").unwrap();
    }

    let mut index = StorageIndex::open(db.path().join("index.sqlite")).unwrap();

    refresh(&mut index, root.path());

    let first = index.page(root.path(), 0, 3).unwrap();
    let second = index.page(root.path(), 3, 3).unwrap();
    let third = index.page(root.path(), 6, 3).unwrap();

    assert_eq!(first.len(), 3);
    assert_eq!(second.len(), 3);
    assert_eq!(third.len(), 1);

    assert_ne!(first[0].path, second[0].path);
}

#[test]
fn rejects_invalid_page_sizes() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();

    let index = StorageIndex::open(db.path().join("index.sqlite")).unwrap();

    assert!(index.page(root.path(), 0, 0).is_err());
    assert!(index.page(root.path(), 0, 1001).is_err());
}

#[test]
fn separate_roots_have_separate_snapshots() {
    let db = tempdir().unwrap();
    let first = tempdir().unwrap();
    let second = tempdir().unwrap();

    fs::write(first.path().join("a.txt"), b"a").unwrap();
    fs::write(second.path().join("b.txt"), b"b").unwrap();

    let mut index = StorageIndex::open(db.path().join("index.sqlite")).unwrap();

    refresh(&mut index, first.path());
    refresh(&mut index, second.path());

    index.clear_root(first.path()).unwrap();

    assert_eq!(index.count(first.path()).unwrap(), 0);
    assert_eq!(index.count(second.path()).unwrap(), 1);
    assert!(first.path().join("a.txt").exists());
}

#[test]
fn clearing_index_does_not_delete_user_files() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();

    let path = root.path().join("a.txt");

    fs::write(&path, b"important").unwrap();

    let mut index = StorageIndex::open(db.path().join("index.sqlite")).unwrap();

    refresh(&mut index, root.path());

    index.clear_all().unwrap();

    assert_eq!(index.count(root.path()).unwrap(), 0);
    assert_eq!(fs::read(path).unwrap(), b"important");
}

#[test]
fn rejects_corrupted_database() {
    let db = tempdir().unwrap();
    let path = db.path().join("index.sqlite");

    fs::write(&path, b"not a valid database").unwrap();

    assert!(StorageIndex::open(&path).is_err());

    assert_eq!(fs::read(path).unwrap(), b"not a valid database",);
}

#[test]
fn rejects_unrelated_sqlite_database() {
    let db = tempdir().unwrap();
    let path = db.path().join("other.sqlite");

    {
        let connection = rusqlite::Connection::open(&path).unwrap();

        connection
            .execute_batch("CREATE TABLE unrelated(id INTEGER);")
            .unwrap();
    }

    assert!(StorageIndex::open(&path).is_err());
}

#[test]
fn index_does_not_index_itself() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("a.txt"), b"data").unwrap();

    let mut index = StorageIndex::open(root.path().join("index.sqlite")).unwrap();

    let changes = refresh(&mut index, root.path());

    assert_eq!(changes.added, 1);
    assert_eq!(index.count(root.path()).unwrap(), 1);
}

#[cfg(unix)]
#[test]
fn preserves_non_utf8_file_names() {
    use std::os::unix::ffi::OsStringExt;

    let db = tempdir().unwrap();
    let root = tempdir().unwrap();

    let name = std::ffi::OsString::from_vec(vec![b'a', 0xff, b'b']);

    fs::write(root.path().join(&name), b"data").unwrap();

    let mut index = StorageIndex::open(db.path().join("index.sqlite")).unwrap();

    refresh(&mut index, root.path());

    let files = index.page(root.path(), 0, 10).unwrap();

    assert_eq!(files[0].path.file_name().unwrap(), name.as_os_str(),);
}

#[cfg(unix)]
#[test]
fn skipped_entries_preserve_previous_snapshot() {
    use std::os::unix::fs::symlink;

    let db = tempdir().unwrap();
    let root = tempdir().unwrap();

    let path = root.path().join("a.txt");

    fs::write(&path, b"data").unwrap();

    let mut index = StorageIndex::open(db.path().join("index.sqlite")).unwrap();

    refresh(&mut index, root.path());

    fs::remove_file(path).unwrap();

    symlink(root.path(), root.path().join("link")).unwrap();

    let result = index
        .refresh(root.path(), ScanLimits::default(), &ScanCancellation::new())
        .unwrap();

    assert!(matches!(
        result,
        IndexRefresh::Incomplete { skipped: 1, .. }
    ));

    assert_eq!(index.count(root.path()).unwrap(), 1);
}

#[test]
fn rejects_directory_sidecar_before_database_creation() {
    let db = tempdir().unwrap();
    let path = db.path().join("index.sqlite");
    fs::create_dir(db.path().join("index.sqlite-wal")).unwrap();
    assert!(StorageIndex::open(&path).is_err());
    assert!(!path.exists());
}

#[cfg(unix)]
#[test]
fn rejects_database_symlink() {
    let db = tempdir().unwrap();
    let path = db.path().join("index.sqlite");
    let alias = db.path().join("alias.sqlite");
    drop(StorageIndex::open(&path).unwrap());
    std::os::unix::fs::symlink(&path, &alias).unwrap();
    assert!(StorageIndex::open(&alias).is_err());
    assert!(StorageIndex::open(&path).is_ok());
}

#[cfg(unix)]
#[test]
fn rejects_database_hardlink() {
    let db = tempdir().unwrap();
    let path = db.path().join("index.sqlite");
    let alias = db.path().join("alias.sqlite");
    drop(StorageIndex::open(&path).unwrap());
    fs::hard_link(&path, &alias).unwrap();
    assert!(StorageIndex::open(&alias).is_err());
    assert!(StorageIndex::open(&path).is_err());
}

#[test]
fn rejects_oversized_index_observation() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = db.path().join("index.sqlite");
    fs::write(root.path().join("file.txt"), b"data").unwrap();
    let mut index = StorageIndex::open(&path).unwrap();
    refresh(&mut index, root.path());
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute("UPDATE files SET observation = zeroblob(1000000)", [])
        .unwrap();
    assert!(index.page(root.path(), 0, 10).is_err());
}

#[test]
fn rejects_oversized_index_path() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = db.path().join("index.sqlite");
    fs::write(root.path().join("file.txt"), b"data").unwrap();
    let mut index = StorageIndex::open(&path).unwrap();
    refresh(&mut index, root.path());
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute("UPDATE files SET path = zeroblob(1000000)", [])
        .unwrap();
    assert!(index.page(root.path(), 0, 10).is_err());
}

#[test]
fn rejects_relative_or_invalid_index_path() {
    let db = tempdir().unwrap();
    let root = tempdir().unwrap();
    let path = db.path().join("index.sqlite");
    fs::write(root.path().join("file.txt"), b"data").unwrap();
    let mut index = StorageIndex::open(&path).unwrap();
    refresh(&mut index, root.path());
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute("UPDATE files SET path = X'6100'", [])
        .unwrap();
    assert!(index.page(root.path(), 0, 10).is_err());
}
