// Optional interactive handoff. No shell, PATH lookup, passwords or extraction switches.
use std::path::Path;

fn check_input(path: &Path, create: bool) -> Result<(), String> {
    let invalid = crate::localize("Unsupported selection", "Desteklenmeyen seçim");
    if !path.is_absolute() || path.to_string_lossy().contains(['*', '?', '\n', '\r']) {
        return Err(invalid.into());
    }
    let metadata = path.symlink_metadata().map_err(|e| e.to_string())?;
    if super::explorer::is_link(&metadata) {
        return Err(invalid.into());
    }
    let supported = path.extension().and_then(|s| s.to_str()).is_some_and(|s| {
        matches!(
            s.to_ascii_lowercase().as_str(),
            "zip" | "rar" | "7z" | "001"
        )
    });
    if (create && (metadata.is_file() || metadata.is_dir())) || (supported && metadata.is_file()) {
        Ok(())
    } else {
        Err(invalid.into())
    }
}

#[tauri::command]
pub async fn archive_helper(
    app: tauri::AppHandle,
    path: String,
    create: bool,
) -> Result<(), String> {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
    if !cfg!(windows) {
        return Err("Windows only".into());
    }
    let source = Path::new(&path);
    check_input(source, create)?;
    let helper =
        Path::new(r"C:\Program Files\7-Zip").join(if create { "7zG.exe" } else { "7zFM.exe" });
    if !helper.is_file() {
        return Err(crate::localize(
            "Install 7-Zip in C:\\Program Files\\7-Zip to use this option.",
            "Bu seçenek için 7-Zip'i C:\\Program Files\\7-Zip klasörüne kurun.",
        )
        .into());
    }
    let prompt = crate::localize(
        "Open in 7-Zip? FileWorks safeguards and history do not apply there.",
        "7-Zip ile açılsın mı? FileWorks korumaları ve işlem geçmişi orada geçerli değildir.",
    );
    if !app
        .dialog()
        .message(format!("{prompt}\n{path}"))
        .buttons(MessageDialogButtons::OkCancel)
        .blocking_show()
    {
        return Ok(());
    }
    let mut cmd = std::process::Command::new(helper);
    if create {
        let mut output = source.as_os_str().to_owned();
        output.push(".7z");
        if Path::new(&output).try_exists().map_err(|e| e.to_string())? {
            return Err(crate::localize("Destination already exists", "Hedef zaten var").into());
        }
        cmd.args(["a", "-ad", "-spd", "--"]).arg(output);
    }
    let mut child = cmd.arg(source).spawn().map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn helper_restricts_open_to_archive_files() {
        let root = tempfile::tempdir().unwrap();
        assert!(check_input(root.path(), true).is_ok());
        assert!(check_input(root.path(), false).is_err());
        for name in ["x.RAR", "x.zip", "x.7z", "x.001", "x.exe"] {
            let file = root.path().join(name);
            std::fs::write(&file, b"sample").unwrap();
            assert_eq!(check_input(&file, false).is_ok(), name != "x.exe");
        }
        assert!(check_input(Path::new("relative.zip"), false).is_err());
    }
}
