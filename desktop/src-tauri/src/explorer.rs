use serde::Serialize;
use std::fs;
use std::io;
use std::path::Path;
use std::time::UNIX_EPOCH;

#[derive(Debug, Serialize)]
struct FileEntry {
    name: String,
    path: Option<String>,
    kind: &'static str,
    bytes: Option<u64>,
    modified: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct DirectoryListing {
    path: String,
    parent: Option<String>,
    entries: Vec<FileEntry>,
    skipped: usize,
}

fn path_text(path: &Path) -> io::Result<String> {
    path.to_str().map(str::to_owned).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Path cannot be represented as Unicode",
        )
    })
}

#[cfg(windows)]
pub(super) fn is_link(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;

    metadata.file_type().is_symlink() || metadata.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
pub(super) fn is_link(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

fn read_directory(path: &Path) -> io::Result<DirectoryListing> {
    if !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "An absolute directory path is required",
        ));
    }

    let path = std::path::absolute(path)?;
    let metadata = fs::symlink_metadata(&path)?;

    if !metadata.is_dir() || is_link(&metadata) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Expected a regular directory",
        ));
    }

    let mut entries = Vec::new();
    let mut skipped = 0;

    for entry in fs::read_dir(&path)? {
        let Ok(entry) = entry else {
            skipped += 1;
            continue;
        };

        let entry_path = entry.path();

        let Ok(metadata) = fs::symlink_metadata(&entry_path) else {
            skipped += 1;
            continue;
        };

        let kind = if is_link(&metadata) {
            "link"
        } else if metadata.is_dir() {
            "directory"
        } else if metadata.is_file() {
            "file"
        } else {
            "other"
        };

        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs());

        entries.push(FileEntry {
            name: entry.file_name().to_string_lossy().into_owned(),
            path: entry_path.to_str().map(str::to_owned),
            kind,
            bytes: if kind == "file" {
                Some(metadata.len())
            } else {
                None
            },
            modified,
        });
    }

    entries.sort_by_cached_key(|entry| {
        (
            entry.kind != "directory",
            entry.name.to_lowercase(),
            entry.name.clone(),
        )
    });

    Ok(DirectoryListing {
        path: path_text(&path)?,
        parent: path.parent().map(path_text).transpose()?,
        entries,
        skipped,
    })
}

#[tauri::command]
pub fn home_directory() -> Result<String, String> {
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };

    let path = std::env::var_os(variable)
        .map(std::path::PathBuf::from)
        .ok_or_else(|| "User directory is unavailable".to_owned())?;

    path_text(&path).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn list_directory(path: String) -> Result<DirectoryListing, String> {
    tauri::async_runtime::spawn_blocking(move || {
        read_directory(Path::new(&path)).map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_files_and_directories() {
        let fixture = tempfile::tempdir().unwrap();

        fs::create_dir(fixture.path().join("folder")).unwrap();

        fs::write(fixture.path().join("file.txt"), b"hello").unwrap();

        let listing = read_directory(fixture.path()).unwrap();

        assert_eq!(listing.entries.len(), 2);
        assert_eq!(listing.entries[0].kind, "directory");
        assert_eq!(listing.entries[1].kind, "file");
        assert_eq!(listing.entries[1].bytes, Some(5));
        assert_eq!(listing.skipped, 0);
    }

    #[test]
    fn lists_empty_directory() {
        let fixture = tempfile::tempdir().unwrap();

        let listing = read_directory(fixture.path()).unwrap();

        assert!(listing.entries.is_empty());
    }

    #[test]
    fn rejects_missing_directory() {
        let fixture = tempfile::tempdir().unwrap();

        assert!(read_directory(&fixture.path().join("missing")).is_err());
    }

    #[test]
    fn rejects_regular_file_as_directory() {
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path().join("file.txt");

        fs::write(&path, b"abc").unwrap();

        assert!(read_directory(&path).is_err());
    }

    #[test]
    fn rejects_relative_path() {
        assert!(read_directory(Path::new("relative")).is_err());
    }

    #[test]
    fn preserves_unicode_names() {
        let fixture = tempfile::tempdir().unwrap();

        fs::write(fixture.path().join("Ölçüm.txt"), b"abc").unwrap();

        let listing = read_directory(fixture.path()).unwrap();

        assert_eq!(listing.entries[0].name, "Ölçüm.txt");
    }

    #[cfg(unix)]
    #[test]
    fn identifies_symbolic_links() {
        use std::os::unix::fs::symlink;

        let fixture = tempfile::tempdir().unwrap();

        let target = fixture.path().join("folder");
        let link = fixture.path().join("link");

        fs::create_dir(&target).unwrap();
        symlink(&target, &link).unwrap();

        let listing = read_directory(fixture.path()).unwrap();

        assert_eq!(listing.entries[1].kind, "link");
        assert!(read_directory(&link).is_err());
    }
}
