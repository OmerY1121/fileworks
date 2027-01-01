use fileonaut::core::storage::{PassportStore, ScanCancellation};
use std::fs;

#[test]
fn passport_records_support_stable_pagination() {
    let root = tempfile::tempdir().unwrap();

    let mut store = PassportStore::open(root.path().join("passports.sqlite3")).unwrap();

    for name in ["a", "b", "c"] {
        let path = root.path().join(name);

        fs::write(&path, name.as_bytes()).unwrap();

        store.track(&path, &ScanCancellation::new()).unwrap();
    }

    let all = store.list_records(0, 10).unwrap();

    assert_eq!(all.len(), 3);

    for (index, record) in all.iter().enumerate() {
        assert_eq!(
            store.list_records(index as u32, 1).unwrap(),
            vec![record.clone()],
        );
    }

    assert!(store.list_records(3, 1).unwrap().is_empty());
}

#[test]
fn passport_record_pages_validate_limits_and_deletion() {
    let root = tempfile::tempdir().unwrap();

    let mut store = PassportStore::open(root.path().join("passports.sqlite3")).unwrap();

    assert!(store.list_records(0, 0).is_err());
    assert!(store.list_records(0, u32::MAX).is_err());

    let path = root.path().join("file");

    fs::write(&path, b"hello").unwrap();

    let record = store.track(&path, &ScanCancellation::new()).unwrap();

    assert_eq!(store.list_records(0, 10).unwrap().len(), 1);

    assert!(store.delete(&record.id).unwrap());
    assert!(store.list_records(0, 10).unwrap().is_empty());

    assert_eq!(fs::read(path).unwrap(), b"hello");
}
