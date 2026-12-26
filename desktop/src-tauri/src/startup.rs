use serde::Serialize;
use std::ffi::OsString;
use std::fs;
use std::path::Path;

#[derive(Debug, Serialize)]
pub struct StartupLocation {
    archive_action: Option<&'static str>,
    pub(super) directory: String,
    pub(super) selected_name: Option<String>,
}

fn parse_startup(args: &[OsString]) -> Result<Option<StartupLocation>, String> {
    if args.is_empty() {
        return Ok(None);
    }

    let [flag, value] = args else {
        return Err("Expected --open followed by one path".into());
    };

    let archive_action = match flag.to_str() {
        Some("--browse") => Some("browse"),
        Some("--open") => None,
        Some("--zip") => Some("create"),
        Some("--here") => Some("here"),
        Some("--folder") => Some("folder"),
        Some("--extract") => Some("extract"),
        Some("--inspect") => Some("inspect"),
        _ => return Err("Unknown startup argument".into()),
    };

    let path = Path::new(value);

    if !path.is_absolute() {
        return Err("Absolute path required".into());
    }

    let path = std::path::absolute(path).map_err(|error| error.to_string())?;

    if matches!(archive_action, Some("browse" | "here" | "folder"))
        && !path
            .extension()
            .and_then(|v| v.to_str())
            .is_some_and(|ext| {
                ["zip", "7z", "rar"]
                    .iter()
                    .any(|k| ext.eq_ignore_ascii_case(k))
            })
    {
        return Err("Unsupported archive".into());
    }
    let metadata = fs::symlink_metadata(&path).map_err(|error| error.to_string())?;

    if super::explorer::is_link(&metadata) {
        return Err("Symbolic links are unsupported".into());
    }

    let (directory, selected_name) = if metadata.is_dir() && archive_action.is_none() {
        (path.as_path(), None)
    } else if metadata.is_file() || (metadata.is_dir() && archive_action == Some("create")) {
        let parent = path
            .parent()
            .ok_or_else(|| "Missing parent directory".to_owned())?;

        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| "Unsupported file name".to_owned())?;

        (parent, Some(name.to_owned()))
    } else {
        return Err("Unsupported file type".into());
    };

    let directory = directory
        .to_str()
        .ok_or_else(|| "Unsupported directory path".to_owned())?
        .to_owned();

    Ok(Some(StartupLocation {
        archive_action,
        directory,
        selected_name,
    }))
}

#[tauri::command]
pub fn startup_location() -> Result<Option<StartupLocation>, String> {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();

    if args.first().is_some_and(|arg| arg == "--delivery") {
        return Ok(None);
    }
    parse_startup(&args)
}

pub(super) fn delivery_startup() -> Result<Option<StartupLocation>, String> {
    let mut args: Vec<OsString> = std::env::args_os().skip(1).collect();
    parse_delivery(&mut args)
}

fn parse_delivery(args: &mut [OsString]) -> Result<Option<StartupLocation>, String> {
    let Some(flag) = args.first_mut().filter(|flag| *flag == "--delivery") else {
        return Ok(None);
    };
    *flag = OsString::from("--open");
    parse_startup(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_args(path: &Path) -> Vec<OsString> {
        vec![OsString::from("--open"), path.as_os_str().to_owned()]
    }

    #[test]
    fn delivery_launch_accepts_one_existing_path_and_rejects_extra_arguments() {
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path().join("Özet.txt");
        fs::write(&path, b"document").unwrap();
        let args = [OsString::from("--delivery"), path.into_os_string()];
        assert_eq!(
            parse_delivery(&mut args.clone())
                .unwrap()
                .unwrap()
                .selected_name
                .as_deref(),
            Some("Özet.txt")
        );
        let mut extra = args.to_vec();
        extra.push(OsString::from("unexpected"));
        assert!(parse_delivery(&mut extra).is_err());
    }

    #[test]
    fn normal_launch_has_no_startup_location() {
        assert!(parse_startup(&[]).unwrap().is_none());
    }

    #[test]
    fn opens_directory() {
        let fixture = tempfile::tempdir().unwrap();

        let result = parse_startup(&open_args(fixture.path())).unwrap().unwrap();

        assert_eq!(Path::new(&result.directory), fixture.path());

        assert!(result.selected_name.is_none());
    }

    #[test]
    fn selects_file_with_spaces_and_unicode() {
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path().join("Ölçüm raporu.txt");

        fs::write(&path, b"abc").unwrap();

        let result = parse_startup(&open_args(&path)).unwrap().unwrap();

        assert_eq!(Path::new(&result.directory), fixture.path());

        assert_eq!(result.selected_name.as_deref(), Some("Ölçüm raporu.txt"));
    }

    #[test]
    fn archive_verbs_select_without_writing() {
        let fixture = tempfile::tempdir().unwrap();
        let folder = fixture.path().join("İş dosyaları");
        fs::create_dir(&folder).unwrap();
        let mut args = open_args(&folder);
        args[0] = "--zip".into();
        let startup = parse_startup(&args).unwrap().unwrap();
        assert_eq!(startup.selected_name.as_deref(), Some("İş dosyaları"));
        assert_eq!(startup.archive_action, Some("create"));
        args[0] = "--extract".into();
        assert!(parse_startup(&args).is_err());
        assert_eq!(fs::read_dir(fixture.path()).unwrap().count(), 1);
    }

    #[test]
    fn rejects_relative_path() {
        assert!(parse_startup(&open_args(Path::new("relative.txt"))).is_err());
    }

    #[test]
    fn rejects_missing_path() {
        let fixture = tempfile::tempdir().unwrap();

        assert!(parse_startup(&open_args(&fixture.path().join("missing"))).is_err());
    }

    #[test]
    fn rejects_invalid_arguments() {
        assert!(parse_startup(&[OsString::from("--open")]).is_err());

        assert!(parse_startup(&[OsString::from("--unknown"), OsString::from("value"),]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symbolic_links() {
        use std::os::unix::fs::symlink;

        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("source.txt");
        let link = fixture.path().join("link.txt");

        fs::write(&source, b"abc").unwrap();
        symlink(&source, &link).unwrap();

        assert!(parse_startup(&open_args(&link)).is_err());
    }
}
