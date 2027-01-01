//! One non-recursive change notification per visible pane. Waiting with a
//! zero timeout avoids worker threads tied up for the lifetime of a folder.
#[cfg(windows)]
mod native {
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{
        HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
        FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FindCloseChangeNotification,
        FindFirstChangeNotificationW, FindNextChangeNotification,
    };
    use windows_sys::Win32::System::Threading::WaitForSingleObject;

    struct Watch {
        path: PathBuf,
        handle: usize,
        opened: Instant,
    }

    impl Drop for Watch {
        fn drop(&mut self) {
            // SAFETY: only Watch owns the live notification handle.
            unsafe { FindCloseChangeNotification(self.handle as HANDLE) };
        }
    }

    impl Watch {
        fn open(path: &Path) -> Option<Self> {
            if !path.is_absolute() || path.as_os_str().encode_wide().any(|c| c == 0) {
                return None;
            }
            let meta = path.symlink_metadata().ok()?;
            if !meta.is_dir() || crate::explorer::is_link(&meta) {
                return None;
            }
            let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
            let filter = FILE_NOTIFY_CHANGE_FILE_NAME
                | FILE_NOTIFY_CHANGE_DIR_NAME
                | FILE_NOTIFY_CHANGE_SIZE
                | FILE_NOTIFY_CHANGE_LAST_WRITE
                | FILE_NOTIFY_CHANGE_ATTRIBUTES;
            // SAFETY: name is NUL terminated and valid throughout the call.
            let handle = unsafe { FindFirstChangeNotificationW(name.as_ptr(), 0, filter) };
            if handle == INVALID_HANDLE_VALUE || handle.is_null() {
                return None;
            }
            Some(Self {
                path: path.to_owned(),
                handle: handle as usize,
                opened: Instant::now(),
            })
        }

        fn poll(&self) -> Option<bool> {
            let handle = self.handle as HANDLE;
            // SAFETY: the slot mutex keeps the handle live across both calls.
            // Re-arm before the frontend starts reading, so changes during
            // enumeration cause another refresh on the next tick.
            match unsafe { WaitForSingleObject(handle, 0) } {
                WAIT_TIMEOUT => Some(false),
                WAIT_OBJECT_0 if unsafe { FindNextChangeNotification(handle) } != 0 => Some(true),
                _ => None,
            }
        }
    }

    static PANES: [Mutex<Option<Watch>>; 2] = [Mutex::new(None), Mutex::new(None)];

    pub(super) fn changed(secondary: bool, path: Option<String>) -> bool {
        let Ok(mut slot) = PANES[usize::from(secondary)].lock() else {
            return true;
        };
        let Some(path) = path else {
            *slot = None;
            return false;
        };
        let path = Path::new(&path);
        // Reopen periodically to handle missed network events, a replaced
        // directory, or a device reconnected under the same drive letter.
        if let Some(watch) = slot.as_ref()
            && watch.path == path
            && watch.opened.elapsed() < Duration::from_secs(90)
            && let Some(dirty) = watch.poll()
        {
            return dirty;
        }
        *slot = None;
        *slot = Watch::open(path);
        true
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn watches_changes_rearms_and_releases() {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().to_str().unwrap().to_owned();
            assert!(changed(false, Some(path.clone())));
            assert!(!changed(false, Some(path.clone())));
            for name in ["one", "two"] {
                std::fs::write(folder.path().join(name), b"test").unwrap();
                let start = Instant::now();
                while !changed(false, Some(path.clone())) {
                    assert!(start.elapsed() < Duration::from_secs(3));
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            assert!(!changed(false, None));
            assert!(PANES[0].lock().unwrap().is_none());
        }
    }
}

#[tauri::command]
pub async fn folder_changed(secondary: bool, path: Option<String>) -> bool {
    #[cfg(windows)]
    {
        tauri::async_runtime::spawn_blocking(move || native::changed(secondary, path))
            .await
            .unwrap_or(true)
    }
    #[cfg(not(windows))]
    {
        let _ = secondary;
        path.is_some()
    }
}
