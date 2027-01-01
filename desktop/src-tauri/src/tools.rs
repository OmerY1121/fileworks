use fileonaut::core::{
    comparison::{ComparisonResult, compare_files},
    duplicates::find_duplicates,
    hashing::{HashAlgorithm, hash_file},
};
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Serialize)]
pub struct HashResponse {
    hash: String,
    matches_expected: Option<bool>,
}

#[derive(Debug, Serialize)]
struct DuplicateGroupResponse {
    size: String,
    hash: String,
    paths: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct DuplicateResponse {
    groups: Vec<DuplicateGroupResponse>,
    scanned_files: String,
    redundant_files: String,
    redundant_bytes: String,
    errors: usize,
}

fn algorithm(value: &str) -> Result<HashAlgorithm, String> {
    match value {
        "sha256" => Ok(HashAlgorithm::Sha256),
        "blake3" => Ok(HashAlgorithm::Blake3),
        _ => Err("Unsupported hash algorithm".into()),
    }
}

fn validate_path(path: &Path) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("Absolute path required".into());
    }

    Ok(())
}

fn calculate_hash(
    path: &Path,
    algorithm_name: &str,
    expected: &str,
) -> Result<HashResponse, String> {
    validate_path(path)?;

    let expected = expected.trim();

    if !expected.is_empty()
        && (expected.len() != 64 || !expected.bytes().all(|byte| byte.is_ascii_hexdigit()))
    {
        return Err("Expected a 64-character hexadecimal hash".into());
    }

    let hash = hash_file(path, algorithm(algorithm_name)?).map_err(|error| error.to_string())?;

    let matches_expected = if expected.is_empty() {
        None
    } else {
        Some(hash.eq_ignore_ascii_case(expected))
    };

    Ok(HashResponse {
        hash,
        matches_expected,
    })
}

fn compare(first: &Path, second: &Path) -> Result<bool, String> {
    validate_path(first)?;
    validate_path(second)?;

    let result = compare_files(first, second).map_err(|error| error.to_string())?;

    Ok(matches!(result, ComparisonResult::Identical))
}

fn duplicate_scan(root: &Path, algorithm_name: &str) -> Result<DuplicateResponse, String> {
    validate_path(root)?;

    let metadata = std::fs::symlink_metadata(root).map_err(|error| error.to_string())?;

    if !metadata.is_dir() || super::explorer::is_link(&metadata) {
        return Err("Expected a regular directory".into());
    }

    let report = find_duplicates(root, &Default::default(), algorithm(algorithm_name)?)
        .map_err(|error| error.to_string())?;

    let redundant_files = report.redundant_files().to_string();
    let redundant_bytes = report.logical_redundant_bytes().to_string();
    let scanned_files = report.scanned_files.to_string();
    let errors = report.errors.len();

    let groups = report
        .groups
        .into_iter()
        .map(|group| DuplicateGroupResponse {
            size: group.size.to_string(),
            hash: group.hash,
            paths: group
                .paths
                .into_iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect(),
        })
        .collect();

    Ok(DuplicateResponse {
        groups,
        scanned_files,
        redundant_files,
        redundant_bytes,
        errors,
    })
}

#[tauri::command]
pub async fn calculate_file_hash(
    path: String,
    algorithm: String,
    expected: String,
) -> Result<HashResponse, String> {
    tauri::async_runtime::spawn_blocking(move || {
        calculate_hash(Path::new(&path), &algorithm, &expected)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn compare_file_contents(first: String, second: String) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || compare(Path::new(&first), Path::new(&second)))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn scan_duplicates(root: String, algorithm: String) -> Result<DuplicateResponse, String> {
    tauri::async_runtime::spawn_blocking(move || duplicate_scan(Path::new(&root), &algorithm))
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn calculates_sha256() {
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path().join("a.txt");

        fs::write(&path, b"abc").unwrap();

        let result = calculate_hash(&path, "sha256", "").unwrap();

        assert_eq!(
            result.hash,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        assert_eq!(result.matches_expected, None);
    }

    #[test]
    fn verifies_matching_hash() {
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path().join("a.txt");

        fs::write(&path, b"abc").unwrap();

        let initial = calculate_hash(&path, "blake3", "").unwrap();

        let result = calculate_hash(&path, "blake3", &initial.hash.to_uppercase()).unwrap();

        assert_eq!(result.matches_expected, Some(true));
    }

    #[test]
    fn detects_hash_mismatch() {
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path().join("a.txt");

        fs::write(&path, b"abc").unwrap();

        let result = calculate_hash(&path, "blake3", &"0".repeat(64)).unwrap();

        assert_eq!(result.matches_expected, Some(false));
    }

    #[test]
    fn rejects_invalid_hash_input() {
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path().join("a.txt");

        fs::write(&path, b"abc").unwrap();

        assert!(calculate_hash(&path, "blake3", "invalid").is_err());

        assert!(calculate_hash(&path, "unknown", "").is_err());
    }

    #[test]
    fn compares_matching_files() {
        let fixture = tempfile::tempdir().unwrap();
        let a = fixture.path().join("a.txt");
        let b = fixture.path().join("b.txt");

        fs::write(&a, b"abc").unwrap();
        fs::write(&b, b"abc").unwrap();

        assert!(compare(&a, &b).unwrap());
    }

    #[test]
    fn compares_different_files() {
        let fixture = tempfile::tempdir().unwrap();
        let a = fixture.path().join("a.txt");
        let b = fixture.path().join("b.txt");

        fs::write(&a, b"abc").unwrap();
        fs::write(&b, b"xyz").unwrap();

        assert!(!compare(&a, &b).unwrap());
    }

    #[test]
    fn finds_duplicates_without_modifying_files() {
        let fixture = tempfile::tempdir().unwrap();

        fs::write(fixture.path().join("a.txt"), b"abc").unwrap();

        fs::write(fixture.path().join("b.txt"), b"abc").unwrap();

        fs::write(fixture.path().join("c.txt"), b"xyz").unwrap();

        let result = duplicate_scan(fixture.path(), "blake3").unwrap();

        assert_eq!(result.groups.len(), 1);
        assert_eq!(result.groups[0].paths.len(), 2);
        assert_eq!(result.redundant_files, "1");
        assert_eq!(result.redundant_bytes, "3");

        assert_eq!(fs::read_dir(fixture.path()).unwrap().count(), 3);
    }
}
