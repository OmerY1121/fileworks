#[cfg(any(windows, test))]
mod engine {
    use fileworks::core::{
        identity::fingerprint_file,
        journal::{Journal, OperationKind, OperationOutcome},
    };
    use serde::Serialize;
    use std::fs;
    use std::io;
    use std::path::Path;

    #[derive(Debug, Serialize)]
    pub struct RecycleResult {
        pub completed: bool,
        pub message: String,
    }

    fn validate(root: &Path, source: &Path) -> Result<(), String> {
        if !source.is_absolute() || source.file_name().is_none() {
            return Err("Invalid source path".into());
        }

        let metadata = fs::symlink_metadata(source).map_err(|error| error.to_string())?;

        if !metadata.is_file() || crate::explorer::is_link(&metadata) {
            return Err("Only regular files are supported".into());
        }

        let source = fs::canonicalize(source).map_err(|error| error.to_string())?;

        crate::protected_data::protect_reserved(root, &source).map_err(|error| error.to_string())
    }

    #[cfg(test)]
    pub fn perform(
        root: &Path,
        source: &Path,
        recycle: impl FnOnce(&Path) -> Result<(), String>,
    ) -> Result<RecycleResult, String> {
        perform_approved(root, source, || Ok(()), recycle)
    }

    pub fn perform_approved(
        root: &Path,
        source: &Path,
        approve: impl FnOnce() -> Result<(), String>,
        recycle: impl FnOnce(&Path) -> Result<(), String>,
    ) -> Result<RecycleResult, String> {
        validate(root, source)?;

        let fingerprint = fingerprint_file(source).map_err(|error| error.to_string())?;

        approve()?;
        validate(root, source)?;
        let journal = Journal::open(root).map_err(|error| error.to_string())?;

        let id = journal
            .begin_with_fingerprint(
                OperationKind::Trash,
                source,
                None,
                fingerprint.bytes,
                Some(fingerprint.clone()),
            )
            .map_err(|error| error.to_string())?;

        let result = (|| {
            let current = fingerprint_file(source).map_err(|error| error.to_string())?;

            if current != fingerprint {
                return Err("Source changed before recycling".into());
            }

            recycle(source)?;

            match fs::symlink_metadata(source) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),

                _ => Err("Source removal could not be confirmed".into()),
            }
        })();

        let (outcome, completed, mut message) = match result {
            Ok(()) => (
                OperationOutcome::Completed,
                true,
                "Windows operation completed. Check Recycle Bin for restoration.".to_owned(),
            ),

            Err(error) => (OperationOutcome::Partial, false, error),
        };

        let recorded = journal.finish(&id, outcome, Some(fingerprint.hash), Some(message.clone()));

        let completed = completed && recorded.is_ok();

        if let Err(error) = recorded {
            message.push_str(&format!(
                "\nJournal error: {error}. Inspect files before retrying."
            ));
        }

        message.push_str(&format!("\nOperation ID: {id}"));

        Ok(RecycleResult { completed, message })
    }
}

#[cfg(windows)]
fn check_volume(path: &std::path::Path) -> Result<(), String> {
    use std::path::{Component, Prefix};
    use windows::Win32::{
        Storage::FileSystem::GetDriveTypeW,
        System::WindowsProgramming::DRIVE_FIXED,
        UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW},
    };
    use windows::core::PCWSTR;
    let blocked = crate::localize(
        "Select a file on a local fixed drive.",
        "Yerel sabit diskte bir dosya seçin.",
    );
    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        return Err(blocked.into());
    };
    let Prefix::Disk(letter) = prefix.kind() else {
        return Err(blocked.into());
    };
    if parts.next() != Some(Component::RootDir)
        || path
            .to_string_lossy()
            .chars()
            .skip(2)
            .any(|c| c == ':' || c.is_control())
    {
        return Err(blocked.into());
    }
    let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
    let mut info = SHQUERYRBINFO {
        cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    // Both shell calls borrow the same NUL-terminated drive root for this call only.
    unsafe {
        if GetDriveTypeW(PCWSTR(root.as_ptr())) != DRIVE_FIXED
            || SHQueryRecycleBinW(PCWSTR(root.as_ptr()), &mut info).is_err()
        {
            return Err(blocked.into());
        }
    }
    for ancestor in path.ancestors() {
        let metadata = ancestor.symlink_metadata().map_err(|e| e.to_string())?;
        if crate::explorer::is_link(&metadata) {
            return Err(blocked.into());
        }
    }
    Ok(())
}

#[cfg(windows)]
fn recycle_native(path: &std::path::Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    };
    use windows::Win32::UI::Shell::{
        FOF_ALLOWUNDO, FOF_WANTNUKEWARNING, FOFX_RECYCLEONDELETE, FileOperation, IFileOperation,
        IFileOperationProgressSink, IShellItem, SHCreateItemFromParsingName,
    };
    use windows::core::PCWSTR;

    check_volume(path)?;
    let path = path.to_path_buf();

    std::thread::Builder::new()
        .name("fileworks-recycle".into())
        .spawn(move || -> Result<(), String> {
            struct Apartment;

            impl Drop for Apartment {
                fn drop(&mut self) {
                    unsafe { CoUninitialize() };
                }
            }

            unsafe {
                CoInitializeEx(None, COINIT_APARTMENTTHREADED)
                    .ok()
                    .map_err(|error| error.to_string())?;
            }

            let _apartment = Apartment;

            let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();

            if wide.contains(&0) {
                return Err("Invalid path".into());
            }

            wide.push(0);

            unsafe {
                let operation: IFileOperation =
                    CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)
                        .map_err(|error| error.to_string())?;

                operation
                    .SetOperationFlags(FOF_ALLOWUNDO | FOF_WANTNUKEWARNING | FOFX_RECYCLEONDELETE)
                    .map_err(|error| error.to_string())?;

                let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None)
                    .map_err(|error| error.to_string())?;

                operation
                    .DeleteItem(&item, Option::<&IFileOperationProgressSink>::None)
                    .map_err(|error| error.to_string())?;

                operation
                    .PerformOperations()
                    .map_err(|error| error.to_string())?;

                let aborted = operation
                    .GetAnyOperationsAborted()
                    .map_err(|error| error.to_string())?;

                if aborted.as_bool() {
                    return Err("Windows operation cancelled".into());
                }
            }

            Ok(())
        })
        .map_err(|error| error.to_string())?
        .join()
        .map_err(|_| "Recycle worker stopped unexpectedly".to_owned())?
}

#[tauri::command]
pub fn recycle_supported() -> bool {
    cfg!(windows)
}

#[tauri::command]
pub async fn recycle_file(app: tauri::AppHandle, source: String) -> Result<String, String> {
    if !recycle_supported() {
        return Err("Recycle Bin integration requires Windows".into());
    }

    #[cfg(windows)]
    {
        use tauri::Manager;

        let app_root = app
            .path()
            .app_local_data_dir()
            .map_err(|error| error.to_string())?;
        let root = app_root.join("journal");

        tauri::async_runtime::spawn_blocking(move || {
            let _guard = crate::file_ops::OPERATION_LOCK
                .try_lock()
                .map_err(|_| "Operation engine is busy".to_owned())?;

            crate::protected_data::protect(&app_root, std::path::Path::new(&source))
                .map_err(|error| error.to_string())?;
            let _process_guard = crate::process_lock::acquire(&root)?;

            use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
            let path = std::path::Path::new(&source);
            check_volume(path)?;
            let result = engine::perform_approved(&root, path, || {
                let question = crate::localize("Move this file to the Recycle Bin? Cancel any permanent deletion prompt.", "Dosya Geri Dönüşüm Kutusu’na taşınsın mı? Kalıcı silme sorulursa iptal edin.");
                if app.dialog().message(format!("{question}\n\n{source}"))
                    .buttons(MessageDialogButtons::OkCancel).blocking_show() {
                    Ok(())
                } else {
                    Err("Windows operation cancelled".into())
                }
            }, recycle_native)?;

            if result.completed {
                Ok(result.message)
            } else {
                Err(result.message)
            }
        })
        .await
        .map_err(|error| error.to_string())?
    }

    #[cfg(not(windows))]
    {
        let _ = (app, source);
        Err("Recycle Bin integration requires Windows".into())
    }
}

#[cfg(test)]
mod tests {
    use super::engine::perform;
    use fileworks::core::journal::{Journal, OperationKind, OperationOutcome};
    use std::fs;

    #[test]
    fn records_successful_recycle_operation() {
        let fixture = tempfile::tempdir().unwrap();

        let source = fixture.path().join("source.txt");
        let retained = fixture.path().join("retained.txt");
        let root = fixture.path().join("history");

        fs::write(&source, b"abc").unwrap();

        let result = perform(&root, &source, |path| {
            fs::rename(path, &retained).map_err(|error| error.to_string())
        })
        .unwrap();

        assert!(result.completed);
        assert!(!source.exists());
        assert_eq!(fs::read(retained).unwrap(), b"abc");

        let entries = Journal::open(root).unwrap().entries().unwrap();

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].start.kind, OperationKind::Trash);

        assert_eq!(
            entries[0].finish.as_ref().unwrap().outcome,
            OperationOutcome::Completed
        );
    }

    #[test]
    fn preserves_source_when_recycling_fails() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("source.txt");

        fs::write(&source, b"abc").unwrap();

        let result = perform(&fixture.path().join("history"), &source, |_| {
            Err("Cancelled".into())
        })
        .unwrap();

        assert!(!result.completed);
        assert_eq!(fs::read(source).unwrap(), b"abc");
    }

    #[test]
    fn rejects_file_changed_during_approval() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("sample.txt");
        fs::write(&source, b"first").unwrap();
        let result = super::engine::perform_approved(
            &fixture.path().join("history"),
            &source,
            || fs::write(&source, b"replacement").map_err(|e| e.to_string()),
            |_| panic!("must not recycle a replacement"),
        )
        .unwrap();
        assert!(!result.completed);
        assert_eq!(fs::read(source).unwrap(), b"replacement");
    }

    #[test]
    fn cancellation_precedes_mutation_and_journaling() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("sample.txt");
        let root = fixture.path().join("history");
        fs::write(&source, b"keep").unwrap();
        assert!(
            super::engine::perform_approved(
                &root,
                &source,
                || Err("cancelled".into()),
                |_| panic!("cancelled")
            )
            .is_err()
        );
        assert!(!root.exists());
        assert_eq!(fs::read(source).unwrap(), b"keep");
    }

    #[test]
    fn rejects_directory_recycling() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("folder");

        fs::create_dir(&source).unwrap();

        assert!(
            perform(&fixture.path().join("history"), &source, |_| panic!(
                "Must not recycle directories"
            ),)
            .is_err()
        );

        assert!(source.exists());
    }

    #[test]
    fn protects_journal_files() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("history");

        fs::create_dir(&root).unwrap();

        let source = root.join("record.json");
        fs::write(&source, b"record").unwrap();

        assert!(perform(&root, &source, |_| panic!("Must not recycle journal files"),).is_err());

        assert!(source.exists());
    }

    #[test]
    fn rejects_false_success_when_source_remains() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("source.txt");

        fs::write(&source, b"abc").unwrap();

        let result = perform(&fixture.path().join("history"), &source, |_| Ok(())).unwrap();

        assert!(!result.completed);
        assert!(source.exists());
    }
}

#[cfg(test)]
mod protected_data_tests {
    #[test]
    fn recycle_engine_rejects_quarantined_payload() {
        let temp = tempfile::tempdir().unwrap();
        let vault = temp.path().join("cleanup-recovery");
        std::fs::create_dir(&vault).unwrap();
        let source = vault.join("payload");
        std::fs::write(&source, b"keep").unwrap();
        assert!(
            super::engine::perform(&temp.path().join("journal"), &source, |_| panic!(
                "Must not recycle recovery data"
            ))
            .is_err()
        );
        assert_eq!(std::fs::read(source).unwrap(), b"keep");
    }
}
