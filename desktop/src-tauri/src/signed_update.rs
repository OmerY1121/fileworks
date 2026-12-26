use serde_json::Value;

#[tauri::command]
pub fn signed_update_available(window: tauri::WebviewWindow) -> bool {
    window.label() == "main"
        && cfg!(all(windows, target_arch = "x86_64"))
        && option_env!("FILEWORKS_UPDATE_PUBLIC_KEYS").is_some_and(|value| !value.trim().is_empty())
}

#[tauri::command]
pub async fn signed_update_review(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
) -> Result<Value, String> {
    if !signed_update_available(window) {
        return Err("Signed updates are unavailable in this build".into());
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        tauri::async_runtime::spawn_blocking(move || windows::review(&app))
            .await
            .map_err(|error| error.to_string())?
    }
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    {
        let _ = app;
        Err("Windows x64 required".into())
    }
}

#[tauri::command]
pub async fn signed_update_install(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    id: u32,
) -> Result<Value, String> {
    if !signed_update_available(window) {
        return Err("Signed updates are unavailable in this build".into());
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        tauri::async_runtime::spawn_blocking(move || windows::install(&app, id))
            .await
            .map_err(|error| error.to_string())?
    }
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    {
        let _ = (app, id);
        Err("Windows x64 required".into())
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
mod windows {
    use super::Value;
    use fileworks::core::update::VerifiedUpdate;
    use serde_json::json;
    use std::fs::{self, OpenOptions};
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use tauri::Manager;
    use tauri_plugin_dialog::DialogExt;

    struct Update {
        verified: VerifiedUpdate,
        file: PathBuf,
        staging: tempfile::TempDir,
    }

    static PENDING: Mutex<(u32, Option<Update>)> = Mutex::new((0, None));
    static WORK: Mutex<()> = Mutex::new(());

    fn message(error: impl std::fmt::Display) -> String {
        error.to_string()
    }

    pub(super) fn review(app: &tauri::AppHandle) -> Result<Value, String> {
        let _busy = WORK
            .try_lock()
            .map_err(|_| "An update request is already active")?;
        PENDING.lock().map_err(message)?.1 = None;
        let manifest = pick(app, "Select a signed FileWorks update manifest", "json")?;
        let source = pick(app, "Select the matching FileWorks installer", "exe")?;
        let data = app.path().app_local_data_dir().map_err(message)?;
        crate::protected_data::protect(&data, &manifest).map_err(message)?;
        crate::protected_data::protect(&data, &source).map_err(message)?;
        let keys: Vec<_> = option_env!("FILEWORKS_UPDATE_PUBLIC_KEYS")
            .unwrap_or("")
            .split(',')
            .map(str::trim)
            .filter(|key| !key.is_empty())
            .collect();
        let channel = option_env!("FILEWORKS_UPDATE_CHANNEL").unwrap_or("beta");
        let verified = VerifiedUpdate::read(
            &manifest,
            &keys,
            fileworks::VERSION,
            channel,
            "windows-x86_64-nsis",
        )
        .map_err(message)?;
        let cache = data.join("signed-update");
        fs::create_dir_all(&cache).map_err(message)?;
        let staging = tempfile::Builder::new()
            .prefix("installer-")
            .tempdir_in(&cache)
            .map_err(message)?;
        let file = verified
            .stage(&source, &staging.path().join("FileWorks-update.exe"))
            .map_err(message)?;
        let data = serde_json::to_value(verified.manifest()).map_err(message)?;
        let mut pending = PENDING.lock().map_err(message)?;
        let id = pending
            .0
            .checked_add(1)
            .ok_or("Restart FileWorks to review another update")?;
        *pending = (
            id,
            Some(Update {
                verified,
                file,
                staging,
            }),
        );
        Ok(json!({ "id": id, "manifest": data }))
    }

    pub(super) fn install(app: &tauri::AppHandle, id: u32) -> Result<Value, String> {
        let _busy = WORK
            .try_lock()
            .map_err(|_| "An update request is already active")?;
        let mut pending = PENDING.lock().map_err(message)?;
        if pending.0 != id {
            return Err("The update review is stale".into());
        }
        let update = pending.1.take().ok_or("No verified update is pending")?;
        // Keep a read handle denying writers and deletion through process creation.
        let check = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .custom_flags(0x0020_0000)
            .open(&update.file)
            .map_err(message)?;
        if crate::explorer::is_link(&check.metadata().map_err(message)?) {
            return Err("The staged installer has changed".into());
        }
        update.verified.verify_stream(&check).map_err(message)?;
        let data = app.path().app_local_data_dir().map_err(message)?;
        let _files = crate::process_lock::acquire(&data.join("journal"))?;
        let _delivery = crate::process_lock::acquire(&data.join("delivery-journal"))?;
        let _lock = crate::process_lock::acquire(&data.join("signed-update"))?;
        std::process::Command::new(&update.file)
            .current_dir(
                Path::new(&update.file)
                    .parent()
                    .ok_or("Missing update staging directory")?,
            )
            .spawn()
            .map_err(message)?;
        let _retained = update.staging.keep();
        app.exit(0);
        Ok(json!({ "launched": true }))
    }

    fn pick(app: &tauri::AppHandle, title: &str, extension: &str) -> Result<PathBuf, String> {
        app.dialog()
            .file()
            .set_title(title)
            .add_filter("Update file", &[extension])
            .blocking_pick_file()
            .ok_or("Update selection cancelled")?
            .into_path()
            .map_err(message)
    }
}
