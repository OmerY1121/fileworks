//! Read-only Windows Restart Manager query for one selected local file.
use std::io;
use std::path::Path;
use tauri::Manager;

#[tauri::command]
pub async fn fw_file_users(
    app: tauri::AppHandle,
    path: String,
) -> Result<Vec<(String, u32)>, String> {
    let root = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        let path = Path::new(&path);
        if !crate::workspace_actions::checked(&root, path)?.is_file() {
            return Err(io::Error::other("Select a regular file"));
        }
        users(path)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[cfg(not(windows))]
fn users(_: &Path) -> io::Result<Vec<(String, u32)>> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "Windows only"))
}

#[cfg(windows)]
fn users(path: &Path) -> io::Result<Vec<(String, u32)>> {
    use std::{os::windows::ffi::OsStrExt, ptr};
    use windows_sys::Win32::{
        Foundation::ERROR_MORE_DATA,
        System::RestartManager::{
            CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmGetList, RmRegisterResources,
            RmStartSession,
        },
    };

    struct Session(u32);
    impl Drop for Session {
        fn drop(&mut self) {
            // SAFETY: constructed only after a successful start, sole owner.
            unsafe {
                RmEndSession(self.0);
            }
        }
    }
    fn check(code: u32) -> io::Result<()> {
        if code == 0 {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(code as i32))
        }
    }

    let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
    let mut handle = 0;
    let wide: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let file = wide.as_ptr();
    // SAFETY: key includes the NUL slot and the single terminated filename lives
    // through registration. No process/service arrays are passed.
    check(unsafe { RmStartSession(&mut handle, 0, key.as_mut_ptr()) })?;
    let session = Session(handle);
    check(unsafe { RmRegisterResources(session.0, 1, &file, 0, ptr::null(), 0, ptr::null()) })?;
    let mut rows: Vec<RM_PROCESS_INFO> = Vec::new();
    for _ in 0..4 {
        let mut needed = 0;
        let mut count = rows.len() as u32;
        let data = if count == 0 {
            ptr::null_mut()
        } else {
            rows.as_mut_ptr()
        };
        let mut reasons = 0;
        // SAFETY: count is the number of writable entries, or zero for a size query.
        let status = unsafe { RmGetList(session.0, &mut needed, &mut count, data, &mut reasons) };
        if status == ERROR_MORE_DATA && needed <= 4096 {
            rows.resize(needed as usize, RM_PROCESS_INFO::default());
            continue;
        }
        check(status)?;
        return Ok(rows
            .iter()
            .take(count as usize)
            .map(|p| {
                let name = &p.strAppName;
                let n = name.iter().position(|&c| c == 0).unwrap_or(name.len());
                (String::from_utf16_lossy(&name[..n]), p.Process.dwProcessId)
            })
            .collect());
    }
    Err(io::Error::other("Process list changed. Try again."))
}
