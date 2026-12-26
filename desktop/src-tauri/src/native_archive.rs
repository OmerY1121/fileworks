// Native, bounded archive reader. Never use archive names as absolute paths.
use crate::workspace_actions::checked;
use fileworks::core::{
    archive::{ArchiveBudget, ArchiveLimits, validate_entry_path},
    directory_move,
    journal::Journal,
};
use sevenz_rust2::{ArchiveEntry, ArchiveReader, ArchiveWriter, Password, encoder_options::*};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tauri::Manager;

const MAX: u64 = 128 * 1024 * 1024;
const COUNT: usize = 4096;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn space(folder: &Path, bytes: u64) -> io::Result<()> {
    if fs2::available_space(folder)? < bytes.saturating_add(64 * 1024 * 1024) {
        return Err(io::Error::new(
            io::ErrorKind::StorageFull,
            "Not enough free space",
        ));
    }
    Ok(())
}
fn budget() -> ArchiveBudget {
    ArchiveBudget::new(ArchiveLimits {
        max_entries: COUNT as u64,
        max_file_bytes: MAX,
        max_total_bytes: MAX,
    })
}
fn ext(p: &Path) -> String {
    p.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}
struct Output<'a> {
    folder: &'a Path,
    budget: ArchiveBudget,
}
impl Output<'_> {
    fn item(&mut self, name: &str, dir: bool, size: u64, input: &mut dyn Read) -> io::Result<()> {
        self.budget.reserve_entry(size)?;
        space(self.folder, size)?;
        let target = self
            .folder
            .join(validate_entry_path(&name.replace('\\', "/"), dir)?);
        if dir {
            return fs::create_dir_all(target);
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut file = fs::File::create_new(target)?;
        if io::copy(&mut input.take(size + 1), &mut file)? != size {
            return Err(io::Error::other("Archive size mismatch"));
        }
        file.sync_all()
    }
}

fn unpack(src: &Path, folder: &Path, password: &str) -> Result<()> {
    let mut output = Output {
        folder,
        budget: budget(),
    };
    let file = fs::File::open(src)?;
    match ext(src).as_str() {
        "zip" => {
            let mut zip = zip::ZipArchive::new(file)?;
            if zip.len() > COUNT {
                return Err("Too many entries".into());
            }
            for i in 0..zip.len() {
                let mut entry = zip.by_index_decrypt(i, password.as_bytes())?;
                if entry.is_symlink() {
                    return Err("Links are unsupported".into());
                }
                let name = entry.name()?.into_owned();
                output.item(&name, entry.is_dir(), entry.size(), &mut entry)?;
            }
        }
        "7z" => {
            let mut reader =
                ArchiveReader::new_with_memory_limit(file, Password::new(password), 131072)?;
            reader.for_each_entries(|e, r| {
                if e.windows_attributes() & 0x400 != 0 {
                    return Err(io::Error::other("Links are unsupported").into());
                }
                output.item(e.name(), e.is_directory(), e.size(), r)?;
                Ok(true)
            })?;
        }
        "rar" => {
            let mut bytes = Vec::new();
            file.take(MAX + 1).read_to_end(&mut bytes)?;
            if bytes.len() as u64 > MAX {
                return Err("Archive too large".into());
            }
            let options = rars::ArchiveReadOptions::with_password(password.as_bytes())
                .with_max_header_count(COUNT as u64)
                .with_max_header_bytes(8 * 1024 * 1024)
                .with_max_reader_workspace_bytes(MAX)
                .with_max_member_output_bytes(MAX)
                .with_max_total_output_bytes(MAX);
            let archive = rars::ArchiveReader::read_owned_with_options(bytes, options)?;
            for (index, item) in archive.members().enumerate() {
                let m = item.meta;
                if m.is_redirection || m.is_split_before || m.is_split_after {
                    return Err("Unsupported link or split archive".into());
                }
                let name = std::str::from_utf8(&m.name)?;
                let data = if m.is_directory {
                    Vec::new()
                } else {
                    archive
                        .read_member_at_with_options(index, options)?
                        .ok_or("Unreadable entry")?
                };
                output.item(name, m.is_directory, m.unpacked_size, &mut data.as_slice())?;
            }
        }
        _ => return Err("Unsupported archive".into()),
    }
    Ok(())
}

fn pack(root: &Path, paths: &[PathBuf], dest: &Path, password: &str) -> Result<()> {
    let mut entries = Vec::new();
    let mut budget = budget();
    let mut names = std::collections::HashSet::new();
    let mut pending = Vec::new();
    for path in paths {
        pending.push((path.clone(), String::new()));
    }
    while let Some((path, prefix)) = pending.pop() {
        let meta = checked(root, &path)?;
        if !meta.is_file() && !meta.is_dir() {
            return Err("Unsupported file".into());
        }
        let name = prefix
            + path
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or("Invalid name")?;
        validate_entry_path(&name, meta.is_dir())?;
        if !names.insert(name.to_lowercase()) {
            return Err("Duplicate file name".into());
        }
        budget.reserve_entry(if meta.is_dir() { 0 } else { meta.len() })?;
        if meta.is_dir() {
            for child in fs::read_dir(&path)? {
                if pending.len() + entries.len() >= COUNT {
                    return Err("Too many entries".into());
                }
                pending.push((child?.path(), format!("{name}/")));
            }
        }
        entries.push((name, path, meta.is_dir(), meta.len()));
    }
    let parent = dest.parent().ok_or("Invalid destination")?;
    space(parent, budget.bytes() + 8 * 1024 * 1024)?;
    let mut out = tempfile::NamedTempFile::new_in(parent)?;
    let source = |path: &Path, size: u64| -> Result<io::Cursor<Vec<u8>>> {
        if !checked(root, path)?.is_file() {
            return Err("Source changed".into());
        }
        let original = fileworks::core::identity::file_identity(path)?;
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(size + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 != size || fileworks::core::identity::file_identity(path)? != original
        {
            return Err("Source changed".into());
        }
        Ok(io::Cursor::new(bytes))
    };
    match ext(dest).as_str() {
        "7z" => {
            let mut writer = ArchiveWriter::new(out.as_file_mut())?;
            if !password.is_empty() {
                writer.set_content_methods(vec![
                    AesEncoderOptions::new(Password::new(password)).into(),
                    Lzma2Options::from_level(3).into(),
                ]);
            }
            for (name, path, dir, size) in entries {
                if dir {
                    writer
                        .push_archive_entry::<fs::File>(ArchiveEntry::new_directory(&name), None)?;
                } else {
                    writer.push_archive_entry(
                        ArchiveEntry::new_file(&name),
                        Some(source(&path, size)?),
                    )?;
                }
            }
            writer.finish()?;
        }
        "zip" => {
            let mut writer = zip::ZipWriter::new(out.as_file_mut());
            let opts = zip::write::SimpleFileOptions::default();
            for (name, path, dir, size) in entries {
                if dir {
                    writer.add_directory(name, opts)?;
                } else {
                    writer.start_file(
                        name,
                        if password.is_empty() {
                            opts
                        } else {
                            opts.with_aes_encryption(zip::AesMode::Aes256, password)
                        },
                    )?;
                    writer.write_all(source(&path, size)?.get_ref())?;
                }
            }
            writer.finish()?;
        }
        _ => return Err("Choose ZIP or 7Z".into()),
    }
    out.as_file().sync_all()?;
    out.persist_noclobber(dest)?;
    Ok(())
}

fn run(root: &Path, paths: &[PathBuf], dest: &Path, password: &str, create: bool) -> Result<()> {
    if paths.is_empty() || paths.len() > COUNT || password.len() > 1024 {
        return Err("Invalid selection".into());
    }
    let parent = dest.parent().ok_or("Invalid destination")?;
    if !checked(root, parent)?.is_dir() || dest.try_exists()? {
        return Err("Choose a new destination".into());
    }
    validate_entry_path(
        dest.file_name()
            .and_then(|x| x.to_str())
            .ok_or("Invalid name")?,
        false,
    )?;
    crate::protected_data::protect(root, dest)?;
    if create {
        return pack(root, paths, dest, password);
    }
    let src = &paths[0];
    if paths.len() != 1 || !checked(root, src)?.is_file() || fs::metadata(src)?.len() > MAX {
        return Err("Invalid or oversized archive".into());
    }
    let identity = fileworks::core::identity::file_identity(src)?;
    let tmp = tempfile::tempdir_in(parent)?;
    unpack(src, tmp.path(), password)?;
    if identity != fileworks::core::identity::file_identity(src)? {
        return Err("Source changed".into());
    }
    let plan = directory_move::plan_directory_move(tmp.path(), dest)?;
    let journal = Journal::open(root.join("journal"))?;
    let tracked = directory_move::execute_directory_move(&journal, &plan)?;
    tracked.result?;
    if let Some(e) = tracked.journal_error {
        return Err(e.into());
    }
    Ok(())
}

#[tauri::command]
pub async fn native_archive(
    app: tauri::AppHandle,
    paths: Vec<PathBuf>,
    destination: PathBuf,
    password: String,
    create: bool,
) -> std::result::Result<(), String> {
    let root = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = crate::file_ops::OPERATION_LOCK
            .try_lock()
            .map_err(|_| "Operation engine is busy")?;
        let _lock = crate::process_lock::acquire(&root.join("journal"))?;
        run(&root, &paths, &destination, &password, create).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn password_roundtrip_and_wrong_password_cleanup() {
        for suffix in ["zip", "7z"] {
            let temp = tempfile::tempdir().unwrap();
            let p = temp.path();
            let state = tempfile::tempdir().unwrap();
            let root = state.path().join("private");
            let file = p.join("sample.txt");
            fs::write(&file, b"sample data").unwrap();
            let archive = p.join(format!("sample.{suffix}"));
            let dest = p.join("unpacked");
            run(&root, &[file], &archive, "secret", true).unwrap();
            let inputs = [archive];
            assert!(run(&root, &inputs, &dest, "bad", false).is_err());
            assert!(!dest.exists());
            run(&root, &inputs, &dest, "secret", false).unwrap();
            assert_eq!(fs::read(dest.join("sample.txt")).unwrap(), b"sample data");
            assert!(run(&root, &inputs, &dest, "secret", false).is_err());
        }
    }
    #[test]
    fn directories_and_empty_files_roundtrip() {
        for suffix in ["zip", "7z"] {
            let tmp = tempfile::tempdir().unwrap();
            let state = tempfile::tempdir().unwrap();
            let p = tmp.path();
            let root = state.path().join("state");
            let folder = p.join("folder");
            fs::create_dir_all(folder.join("empty")).unwrap();
            fs::write(folder.join("test.txt"), b"").unwrap();
            let archive = p.join(format!("test.{suffix}"));
            let dest = p.join("restored");
            run(&root, &[folder], &archive, "", true).unwrap();
            run(&root, &[archive], &dest, "", false).unwrap();
            assert!(dest.join("folder/empty").is_dir());
            assert!(dest.join("folder/test.txt").is_file());
        }
    }
    #[test]
    fn reads_stored_rar_without_external_software() {
        // A single stored RAR 2 member named test.txt.
        let rar = [
            82, 97, 114, 33, 26, 7, 0, 207, 144, 115, 0, 0, 13, 0, 0, 0, 0, 0, 0, 0, 54, 167, 116,
            0, 128, 40, 0, 9, 0, 0, 0, 9, 0, 0, 0, 2, 145, 183, 12, 97, 0, 0, 0, 0, 20, 48, 8, 0,
            32, 0, 0, 0, 116, 101, 115, 116, 46, 116, 120, 116, 70, 105, 108, 101, 87, 111, 114,
            107, 115, 4, 176, 123, 0, 0, 7, 0,
        ];
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("test.rar");
        let dest = temp.path().join("output");
        fs::create_dir(&dest).unwrap();
        fs::write(&source, rar).unwrap();
        unpack(&source, &dest, "").unwrap();
        assert_eq!(fs::read(dest.join("test.txt")).unwrap(), b"FileWorks");
    }
    #[test]
    fn unsafe_names_and_bad_rar_do_not_publish() {
        let temp = tempfile::tempdir().unwrap();
        let p = temp.path();
        let mut out = Output {
            folder: p,
            budget: budget(),
        };
        for name in ["../file", "C:/bad", "a\\..\\file", "/root", "CON"] {
            assert!(out.item(name, false, 0, &mut io::empty()).is_err());
        }
        let src = p.join("broken.rar");
        fs::write(&src, b"not rar").unwrap();
        assert!(run(&p.join("private"), &[src], &p.join("out"), "", false).is_err());
        assert!(!p.join("out").exists());
    }
}
