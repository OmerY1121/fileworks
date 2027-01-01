use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::Path;

pub(super) fn acquire(root: &Path) -> Result<File, String> {
    fs::create_dir_all(root).map_err(|error| error.to_string())?;

    let metadata = fs::symlink_metadata(root).map_err(|error| error.to_string())?;

    if !metadata.is_dir() || super::explorer::is_link(&metadata) {
        return Err("Invalid operation lock directory".into());
    }

    let path = root.join("operation.lock");

    match fs::symlink_metadata(&path) {
        Ok(metadata) => {
            if !metadata.is_file() || super::explorer::is_link(&metadata) {
                return Err("Invalid operation lock file".into());
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.to_string()),
    }

    let mut options = OpenOptions::new();

    options.read(true).write(true).create(true).truncate(false);

    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0x00000003);
    }

    let file = options.open(&path).map_err(|error| error.to_string())?;

    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => {
            Err("Another Fileonaut instance is performing an operation.".into())
        }
        Err(TryLockError::Error(error)) => Err(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn child_lock_probe() {
        let Some(root) = std::env::var_os("FW_TEST_LOCK_ROOT") else {
            return;
        };

        let expected = std::env::var("FW_TEST_LOCK_EXPECT").unwrap();

        let result = acquire(Path::new(&root));

        assert_eq!(result.is_ok(), expected == "available");
    }

    #[test]
    fn blocks_other_process_and_releases_lock() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("journal");

        let guard = acquire(&root).unwrap();

        let probe = |expected: &str| {
            let output = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "process_lock::tests::child_lock_probe"])
                .env("FW_TEST_LOCK_ROOT", &root)
                .env("FW_TEST_LOCK_EXPECT", expected)
                .output()
                .unwrap();

            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stdout)
            );
        };

        probe("busy");

        drop(guard);

        probe("available");
    }

    #[test]
    fn independent_journals_have_independent_locks() {
        let fixture = tempfile::tempdir().unwrap();

        let _first = acquire(&fixture.path().join("first")).unwrap();
        let _second = acquire(&fixture.path().join("second")).unwrap();
    }
}
