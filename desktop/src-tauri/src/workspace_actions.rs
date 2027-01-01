use std::{
    fs,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
use tauri::Manager;

pub(super) fn checked(root: &Path, path: &Path) -> io::Result<fs::Metadata> {
    if !path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(io::Error::other("Invalid path"));
    }
    #[cfg(windows)]
    if !matches!(path.components().next(),Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_)))
        || path
            .to_string_lossy()
            .chars()
            .skip(2)
            .any(|c| c == ':' || c.is_control())
    {
        return Err(io::Error::other("Invalid local path"));
    }
    for part in path.ancestors() {
        if crate::explorer::is_link(&part.symlink_metadata()?) {
            return Err(io::Error::other("Links are unsupported"));
        }
    }
    crate::protected_data::protect(root, path)?;
    path.symlink_metadata()
}

use fileonaut::core::identity::fingerprint_file;
use fileonaut::core::{directory_move::directory_identity, identity::FileIdentity};
use std::collections::BTreeMap;

pub(crate) type Tree = BTreeMap<PathBuf, (FileIdentity, u64, Option<String>)>;

pub(crate) fn snapshot(root: &Path, path: &Path) -> io::Result<Tree> {
    if path.file_name().is_none() || !crate::workspace_actions::checked(root, path)?.is_dir() {
        return Err(io::Error::other("Select a regular folder"));
    }
    let mut tree = Tree::new();
    let mut todo = vec![path.to_owned()];
    while let Some(current) = todo.pop() {
        let relative = current
            .strip_prefix(path)
            .map_err(io::Error::other)?
            .to_owned();
        let meta = crate::workspace_actions::checked(root, &current)?;
        let value = if meta.is_dir() {
            for item in fs::read_dir(&current)? {
                if tree.len() + todo.len() >= 100_000 {
                    return Err(io::Error::other("Too many entries"));
                }
                todo.push(item?.path());
            }
            (directory_identity(&current)?, 0, None)
        } else if meta.is_file() {
            let file = fingerprint_file(&current)?;
            (file.identity, file.bytes, Some(file.hash))
        } else {
            return Err(io::Error::other("Unsupported file type"));
        };
        tree.insert(relative, value);
    }
    Ok(tree)
}

pub(super) fn folder_size(root: &Path, source: &Path) -> io::Result<u64> {
    if !checked(root, source)?.is_dir() {
        return Err(io::Error::other("Invalid folder"));
    }
    let mut pending = vec![source.to_owned()];
    let mut size = 0u64;
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            let m = checked(root, &path)?;
            if m.is_dir() {
                pending.push(path);
            } else if m.is_file() {
                size = size
                    .checked_add(m.len())
                    .ok_or_else(|| io::Error::other("Size overflow"))?;
            } else {
                return Err(io::Error::other("Unsupported file type"));
            }
        }
    }
    Ok(size)
}

fn new_folder(root: &Path, parent: &Path, name: &str) -> io::Result<PathBuf> {
    if !checked(root, parent)?.is_dir() || name.contains(['/', '\\']) || name.trim() != name {
        return Err(io::Error::other("Invalid folder name"));
    }
    let path = parent.join(fileonaut::core::archive::validate_entry_path(name, false)?);
    crate::protected_data::protect(root, &path)?;
    fs::create_dir(&path)?;
    Ok(path)
}

// Bound decoded memory and IPC payload independently of the source file size.
// Serializing large decodes also bounds the cost of scrolling a folder of photos.
fn scaled_image(path: &Path, thumbnail: bool) -> io::Result<Vec<u8>> {
    static DECODER: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _permit = DECODER
        .lock()
        .map_err(|_| io::Error::other("Preview unavailable"))?;
    let mut reader = image::ImageReader::open(path)?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(256 * 1024 * 1024);
    limits.max_image_width = Some(32_768);
    limits.max_image_height = Some(32_768);
    reader.limits(limits);
    let decoded = reader.decode().map_err(io::Error::other)?;
    let side = if thumbnail { 80 } else { 2048 };
    let small = decoded.thumbnail(side.min(decoded.width()), side.min(decoded.height()));
    let mut output = io::Cursor::new(Vec::new());
    small
        .to_rgba8()
        .write_to(&mut output, image::ImageFormat::Png)
        .map_err(io::Error::other)?;
    Ok(output.into_inner())
}

fn preview(root: &Path, path: &Path, offset: u64, thumbnail: bool) -> io::Result<Vec<u8>> {
    let m = checked(root, path)?;
    let ext = path
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let image = match ext.as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "webp" => true,
        "txt" | "md" | "log" | "csv" | "json" | "xml" | "ini" | "rs" | "js" | "css" | "html"
        | "toml" | "yaml" | "yml" => false,
        _ => return Err(io::Error::other("Unsupported preview format")),
    };
    let limit = if image { 8 * 1024 * 1024 } else { 512 * 1024 };
    if !m.is_file() || offset > m.len() || (image && offset != 0) || (thumbnail && !image) {
        return Err(io::Error::other("Preview size limit exceeded"));
    }
    if image && (thumbnail || m.len() > limit) {
        if ext == "gif" {
            return Err(io::Error::other("Preview size limit exceeded"));
        }
        return scaled_image(path, thumbnail);
    }
    let mut file = fs::File::open(path)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if image && bytes.len() as u64 > limit {
        return Err(io::Error::other("Preview size limit exceeded"));
    }
    if !image && bytes.len() as u64 > limit {
        bytes.truncate(limit as usize);
        // Leave an incomplete UTF-8 codepoint for the next page.
        let start = bytes.len() - 4;
        if let Some(i) = (start..bytes.len())
            .rev()
            .find(|&i| bytes[i] & 0xc0 != 0x80)
            && let Err(err) = std::str::from_utf8(&bytes[i..])
            && err.error_len().is_none()
        {
            bytes.truncate(i);
        }
    }
    Ok(bytes)
}

#[tauri::command]
pub async fn preview_bytes(
    app: tauri::AppHandle,
    path: String,
    offset: Option<u64>,
    thumbnail: Option<bool>,
) -> Result<tauri::ipc::Response, String> {
    let root = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        preview(
            &root,
            Path::new(&path),
            offset.unwrap_or(0),
            thumbnail.unwrap_or(false),
        )
    })
    .await
    .map_err(|e| e.to_string())?
    .map(tauri::ipc::Response::new)
    .map_err(|e| e.to_string())
}

#[cfg(windows)]
fn known(name: &str) -> Result<PathBuf, String> {
    use windows::Win32::{System::Com::CoTaskMemFree, UI::Shell::*};
    let id = match name {
        "desktop" => FOLDERID_Desktop,
        "downloads" => FOLDERID_Downloads,
        "documents" => FOLDERID_Documents,
        _ => return Err("Unknown folder".into()),
    };
    unsafe {
        let raw = SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None).map_err(|e| e.to_string())?;
        let path = raw.to_string();
        CoTaskMemFree(Some(raw.0.cast()));
        path.map(PathBuf::from).map_err(|e| e.to_string())
    }
}
#[cfg(not(windows))]
fn known(name: &str) -> Result<PathBuf, String> {
    let folder = match name {
        "desktop" => "Desktop",
        "downloads" => "Downloads",
        "documents" => "Documents",
        _ => return Err("Unknown folder".into()),
    };
    Ok(PathBuf::from(crate::explorer::home_directory()?).join(folder))
}

#[cfg(windows)]
fn launch(path: &Path, reveal: bool) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
        core::{PCWSTR, w},
    };
    if reveal {
        let mut child = std::process::Command::new(
            Path::new(&std::env::var_os("SystemRoot").ok_or("Windows missing")?)
                .join("explorer.exe"),
        )
        .arg("/select,")
        .arg(path)
        .spawn()
        .map_err(|e| e.to_string())?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    } else {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let status = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                PCWSTR(wide.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if status.0 as isize <= 32 {
            return Err("No associated application".into());
        }
    }
    Ok(())
}
#[cfg(not(windows))]
fn launch(_: &Path, _: bool) -> Result<(), String> {
    Err("Windows only".into())
}

#[cfg(windows)]
fn drag_out(path: &Path) -> Result<String, String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        Win32::{
            System::{
                Com::IDataObject,
                Ole::{DROPEFFECT_COPY, OleInitialize, OleUninitialize},
            },
            UI::Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName, SHDoDragDrop},
        },
        core::PCWSTR,
    };
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // A dedicated STA owns the shell objects and the drag loop. Never offer move or deletion.
    std::thread::Builder::new()
        .name("fileworks-drag".into())
        .spawn(move || {
            struct Apartment;
            impl Drop for Apartment {
                fn drop(&mut self) {
                    unsafe { OleUninitialize() }
                }
            }
            unsafe {
                OleInitialize(None)?;
                let _apartment = Apartment;
                let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None)?;
                let data: IDataObject = item.BindToHandler(None, &BHID_DataObject)?;
                SHDoDragDrop(None, &data, None, DROPEFFECT_COPY)?;
                windows::core::Result::Ok(String::new())
            }
        })
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|_| "Drag interrupted".to_owned())?
        .map_err(|e| e.to_string())
}

fn portable(data: &str) -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("No executable folder")?;
    let file = dir.join("FileWorks.preferences.json");
    if file.try_exists().map_err(|e| e.to_string())? {
        let m = file.symlink_metadata().map_err(|e| e.to_string())?;
        if !m.is_file() || crate::explorer::is_link(&m) || m.len() > 262144 {
            return Err("Invalid preferences".into());
        }
    }
    if data.is_empty() {
        return if file.exists() {
            fs::read_to_string(file).map_err(|e| e.to_string())
        } else {
            Ok(String::new())
        };
    }
    if data.len() > 262144 {
        return Err("Invalid preferences".into());
    }
    let values: std::collections::BTreeMap<String, String> =
        serde_json::from_str(data).map_err(|e| e.to_string())?;
    if values.keys().any(|k| {
        !matches!(
            k.as_str(),
            "fw.folders"
                | "fw.tags"
                | "fw.profiles"
                | "fw.archive.fast"
                | "fw.archive.format"
                | "fileworks.theme"
                | "fw.thumbs"
                | "fw.targets"
        ) && !k.starts_with("fw.key.")
    }) {
        return Err("Invalid preferences".into());
    }
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    std::io::Write::write_all(&mut tmp, data.as_bytes()).map_err(|e| e.to_string())?;
    tmp.as_file().sync_all().map_err(|e| e.to_string())?;
    tmp.persist(file).map_err(|e| e.to_string())?;
    Ok(String::new())
}

#[cfg(windows)]
fn power(app: &tauri::AppHandle, action: &str) -> Result<String, String> {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
    let _guard = crate::file_ops::OPERATION_LOCK
        .try_lock()
        .map_err(|_| "Operation engine is busy")?;
    let prompt = if action == "sleep" {
        crate::localize(
            "Put this computer to sleep now?",
            "Bilgisayar uykuya alınsın mı?",
        )
    } else {
        crate::localize(
            "Shut down now? Save your work first.",
            "Bilgisayar kapatılsın mı? Önce çalışmalarınızı kaydedin.",
        )
    };
    if !app
        .dialog()
        .message(prompt)
        .buttons(MessageDialogButtons::OkCancel)
        .blocking_show()
    {
        return Ok(String::new());
    }
    let ok = if action == "sleep" {
        // Request ordinary sleep without forcing suspension or disabling wake events.
        unsafe { windows::Win32::System::Power::SetSuspendState(false, false, false) }
    } else {
        let dir = std::env::var_os("SystemRoot").ok_or("Missing Windows directory")?;
        std::process::Command::new(PathBuf::from(dir).join("System32/shutdown.exe"))
            .args(["/s", "/t", "0"])
            .status()
            .map_err(|e| e.to_string())?
            .success()
    };
    if ok {
        Ok(String::new())
    } else {
        Err("Windows power request failed".into())
    }
}

#[tauri::command]
pub async fn workspace_action(
    app: tauri::AppHandle,
    action: String,
    path: String,
    name: String,
) -> Result<String, String> {
    let root = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    let path = PathBuf::from(path);
    tauri::async_runtime::spawn_blocking(move || {
        let msg = |e: io::Error| e.to_string();
        match action.as_str() {
            "portable" => portable(&name),
            #[cfg(windows)]
            "sleep" | "shutdown" => power(&app, &action),
            "kind" | "drag" => {
                let m = checked(&root, &path).map_err(msg)?;
                let kind = if m.is_dir() {
                    "directory"
                } else if m.is_file() {
                    "file"
                } else {
                    return Err("Unsupported file type".into());
                };
                if action == "kind" {
                    return Ok(kind.into());
                }
                #[cfg(windows)]
                {
                    drag_out(&path)
                }
                #[cfg(not(windows))]
                {
                    Err("Windows only".into())
                }
            }
            "size" => folder_size(&root, &path)
                .map(|n| n.to_string())
                .map_err(msg),
            "known" => Ok(known(&name)?.to_string_lossy().into_owned()),
            "mkdir" => {
                let _guard = crate::file_ops::OPERATION_LOCK
                    .try_lock()
                    .map_err(|_| "Operation engine is busy")?;
                let _lock = crate::process_lock::acquire(&root.join("journal"))?;
                Ok(new_folder(&root, &path, &name)
                    .map_err(msg)?
                    .to_string_lossy()
                    .into_owned())
            }
            "open" | "reveal" => {
                let m = checked(&root, &path).map_err(msg)?;
                if action == "open" {
                    let ext = path
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    if !m.is_file()
                        || !matches!(
                            ext.as_str(),
                            "jpg"
                                | "jpeg"
                                | "png"
                                | "gif"
                                | "webp"
                                | "txt"
                                | "md"
                                | "pdf"
                                | "docx"
                                | "pptx"
                                | "xlsx"
                                | "csv"
                                | "mp3"
                                | "mp4"
                                | "wav"
                                | "mkv"
                                | "mov"
                                | "avi"
                                | "odt"
                                | "rtf"
                        )
                    {
                        return Err("Use Show in Explorer for this file type".into());
                    }
                }
                launch(&path, action == "reveal")?;
                Ok(String::new())
            }
            _ => Err("Unknown action".to_owned()),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folder_size_counts_nested_files_and_rejects_private_data() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path();
        let root = p.join("state");
        let dir = p.join("folder");
        fs::create_dir_all(dir.join("child")).unwrap();
        fs::write(dir.join("child/a"), b"0123").unwrap();
        fs::write(dir.join("b"), b"456").unwrap();
        assert_eq!(folder_size(&root, &dir).unwrap(), 7);
        assert!(folder_size(&root, p).is_err());
    }
    #[test]
    fn creates_only_new_child_folders() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path();
        let state = tempfile::tempdir().unwrap();
        let root = state.path().join("private");
        for name in ["..", "C:bad", "a/b", "a\\b", "CON", ""] {
            assert!(new_folder(&root, p, name).is_err(), "{name}");
        }
        assert!(new_folder(&root, p, "Örnek").unwrap().is_dir());
        assert!(new_folder(&root, p, "Örnek").is_err());
    }
    #[test]
    fn preview_limits_and_protection() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path();
        let state = tempfile::tempdir().unwrap();
        let root = state.path().join("private");
        fs::create_dir(&root).unwrap();
        let file = p.join("a.txt");
        fs::write(&file, b"text").unwrap();
        assert_eq!(preview(&root, &file, 0, false).unwrap(), b"text");
        let mut data = vec![b'a'; 524287];
        data.extend_from_slice("ğson".as_bytes());
        fs::write(&file, &data).unwrap();
        let first = preview(&root, &file, 0, false).unwrap();
        assert_eq!(first.len(), 524287);
        let next = preview(&root, &file, first.len() as u64, false).unwrap();
        assert_eq!(next, "ğson".as_bytes());
        assert!(preview(&root, &file, u64::MAX, false).is_err());
        let image = p.join("large.jpg");
        fs::File::create(&image)
            .unwrap()
            .set_len(9 * 1024 * 1024)
            .unwrap();
        assert!(preview(&root, &image, 0, false).is_err());
        let large = p.join("large.png");
        image::RgbaImage::new(160, 100).save(&large).unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&large)
            .unwrap()
            .set_len(12 * 1024 * 1024)
            .unwrap();
        for (thumb, width) in [(true, 80), (false, 160)] {
            let bytes = preview(&root, &large, 0, thumb).unwrap();
            assert_eq!(image::load_from_memory(&bytes).unwrap().width(), width);
        }
        assert!(preview(&root, &large, 1, true).is_err());
        for x in [root.join("secret.txt"), p.join("a.exe")] {
            fs::write(&x, b"hidden").unwrap();
            assert!(preview(&root, &x, 0, false).is_err());
        }
    }
}
