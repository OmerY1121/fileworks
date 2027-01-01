pub mod tools;
mod volumes;
// Native, bounded archive reader. Never use archive names as absolute paths.
use crate::workspace_actions::checked;
use fileonaut::core::{
    archive::{ArchiveBudget, ArchiveLimits, validate_entry_path},
    directory_move,
    journal::Journal,
};
use sevenz_rust2::{ArchiveEntry, ArchiveReader, ArchiveWriter, Password, encoder_options::*};
use std::{
    fs,
    io::{self, BufReader, Read, Write},
    path::{Path, PathBuf},
};
use tauri::Manager;

const CODEC_MEMORY: u64 = 128 * 1024 * 1024;
const BUFFER: usize = 256 * 1024;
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
fn explorer_limits() -> ArchiveLimits {
    ArchiveLimits {
        max_entries: fileonaut::core::archive::MAX_INDEX_ENTRIES,
        ..ArchiveLimits::default()
    }
}
fn budget() -> ArchiveBudget {
    ArchiveBudget::new(explorer_limits())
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

fn rar_name(name: &[u8], dir: bool) -> io::Result<PathBuf> {
    let name = std::str::from_utf8(name).map_err(io::Error::other)?;
    validate_entry_path(&name.replace('\\', "/"), dir)
}

struct RarFile {
    file: fs::File,
    remaining: u64,
}
impl Write for RarFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() as u64 > self.remaining {
            return Err(io::Error::other("Archive size mismatch"));
        }
        let n = self.file.write(buf)?;
        self.remaining -= n as u64;
        if self.remaining == 0 {
            self.file.sync_all()?;
        }
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

fn unpack(src: &Path, folder: &Path, password: &str) -> Result<()> {
    unpack_selected(src, folder, password, None)
}
fn unpack_selected(
    src: &Path,
    folder: &Path,
    password: &str,
    selected: Option<&Path>,
) -> Result<()> {
    let mut output = Output {
        folder,
        budget: budget(),
    };
    let file = fs::File::open(src)?;
    match ext(src).as_str() {
        "zip" => {
            let mut zip = zip::ZipArchive::new(file)?;
            if zip.len() > explorer_limits().max_entries as usize {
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
            let mut reader = ArchiveReader::new_with_memory_limit(
                file,
                Password::new(password),
                (CODEC_MEMORY / 1024) as usize,
            )?;
            use sevenz_rust2::EntryDecision;
            let mut found = false;
            reader.for_each_entries_with_decision(|e, r| {
                if found {
                    return Ok(EntryDecision::Stop);
                }
                if e.windows_attributes() & 0x400 != 0 {
                    return Err(io::Error::other("Links are unsupported").into());
                }
                let relative = validate_entry_path(&e.name().replace('\\', "/"), e.is_directory())?;
                if selected.is_none_or(|s| s == relative) {
                    output.item(e.name(), e.is_directory(), e.size(), r)?;
                    found = selected.is_some();
                } else {
                    output.budget.reserve_entry(e.size())?;
                }
                Ok(EntryDecision::Continue)
            })?;
        }
        "rar" => {
            let limits = explorer_limits();
            let options = rars::ArchiveReadOptions::with_password(password.as_bytes())
                .with_max_header_count(limits.max_entries)
                .with_max_header_bytes(64 * 1024 * 1024)
                .with_max_reader_workspace_bytes(CODEC_MEMORY)
                .with_max_member_output_bytes(limits.max_file_bytes)
                .with_max_total_output_bytes(limits.max_total_bytes);
            let archive = rars::ArchiveReader::read_reader_with_options(file, options)?;
            // Approve every member before accepting any data from the decoder.
            let mut selected_index = None;
            let mut sizes = std::collections::HashMap::new();
            for (index, item) in archive.members().enumerate() {
                let m = item.meta;
                if m.is_redirection || m.is_split_before || m.is_split_after {
                    return Err("Unsupported link or split archive".into());
                }
                let relative = rar_name(&m.name, m.is_directory)?;
                if selected == Some(relative.as_path()) {
                    selected_index = Some(index);
                }
                output.budget.reserve_entry(m.unpacked_size)?;
                if sizes
                    .insert(relative, (m.is_directory, m.unpacked_size))
                    .is_some()
                {
                    return Err("Duplicate file name".into());
                }
            }
            if let Some(name) = selected {
                let size = sizes.get(name).ok_or("Unknown member")?.1;
                space(folder, size)?;
                if size <= 32 * 1024 * 1024 {
                    let data = archive
                        .read_member_at_with_options(
                            selected_index.ok_or("Unknown member")?,
                            options.with_max_member_output_bytes(32 * 1024 * 1024),
                        )?
                        .ok_or("Missing RAR payload")?;
                    if data.len() as u64 != size {
                        return Err("Invalid RAR member".into());
                    }
                    let target = folder.join(name);
                    fs::create_dir_all(target.parent().ok_or("Invalid target")?)?;
                    let mut f = fs::File::create_new(target)?;
                    f.write_all(&data)?;
                    f.sync_all()?;
                    return Ok(());
                }
            } else {
                space(folder, output.budget.bytes())?;
            }
            let mut pending = sizes.clone();
            archive.extract_to_with_options(options, |entry| {
                let name = rar_name(&entry.name, entry.is_directory)?;
                let path = folder.join(&name);
                let Some((dir, size)) = pending.remove(&name) else {
                    return Err(io::Error::other("Unexpected RAR member").into());
                };
                if selected.is_some_and(|s| s != name) {
                    return Ok(Box::new(io::sink()));
                }
                if dir != entry.is_directory {
                    return Err(io::Error::other("RAR type mismatch").into());
                }
                if dir {
                    fs::create_dir_all(&path)?;
                    return Ok(Box::new(io::sink()));
                }
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent)?;
                }
                Ok(Box::new(RarFile {
                    file: fs::File::create_new(path)?,
                    remaining: size,
                }))
            })?;
            for (name, (dir, size)) in sizes {
                if selected.is_some_and(|s| s != name) {
                    continue;
                }
                let path = folder.join(name);
                if dir {
                    fs::create_dir_all(path)?;
                } else if fs::metadata(path)?.len() != size {
                    return Err("Archive size mismatch".into());
                }
            }
        }
        _ => return Err("Unsupported archive".into()),
    }
    Ok(())
}

// Feed both encoders from a bounded reader. Check the opened file and its
// directory entry again before allowing the staged archive to be published.
fn stream_source(
    root: &Path,
    path: &Path,
    size: u64,
    encode: impl FnOnce(&mut dyn Read) -> Result<()>,
) -> Result<()> {
    if !checked(root, path)?.is_file() {
        return Err("Source changed".into());
    }
    let id = fileonaut::core::identity::file_identity(path)?;
    let file = fs::File::open(path)?;
    let before = file.metadata()?;
    if before.len() != size {
        return Err("Source changed".into());
    }
    let mut reader = BufReader::with_capacity(BUFFER, &file).take(size + 1);
    encode(&mut reader)?;
    let after = file.metadata()?;
    if reader.limit() != 1
        || after.len() != size
        || before.modified()? != after.modified()?
        || fileonaut::core::identity::file_identity(path)? != id
    {
        return Err("Source changed".into());
    }
    Ok(())
}

fn pack(root: &Path, paths: &[PathBuf], dest: &Path, password: &str, fast: bool) -> Result<()> {
    let mut entries = Vec::new();
    let mut budget = budget();
    let mut names = std::collections::HashSet::new();
    let mut name_bytes = 0usize;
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
        name_bytes = name_bytes.saturating_add(name.len() + usize::from(meta.is_dir()));
        // Larger indexes must also fit the directory reader’s name budget.
        if budget.entries() >= ArchiveLimits::default().max_entries && name_bytes > 16 * 1024 * 1024
        {
            return Err("Archive directory too large".into());
        }
        if !names.insert(name.to_lowercase()) {
            return Err("Duplicate file name".into());
        }
        budget.reserve_entry(if meta.is_dir() { 0 } else { meta.len() })?;
        if meta.is_dir() {
            for child in fs::read_dir(&path)? {
                if pending.len() + entries.len() >= explorer_limits().max_entries as usize {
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
    match ext(dest).as_str() {
        "7z" => {
            let mut writer = ArchiveWriter::new(out.as_file_mut())?;
            if fast && password.is_empty() {
                writer.set_content_methods(vec![Lzma2Options::from_level(1).into()]);
            }
            if !password.is_empty() {
                writer.set_encrypt_header(true);
                writer.set_content_methods(vec![
                    AesEncoderOptions::new(Password::new(password)).into(),
                    Lzma2Options::from_level(if fast { 1 } else { 3 }).into(),
                ]);
            }
            for (name, path, dir, size) in entries {
                if dir {
                    writer
                        .push_archive_entry::<fs::File>(ArchiveEntry::new_directory(&name), None)?;
                } else {
                    stream_source(root, &path, size, |reader| {
                        writer.push_archive_entry(ArchiveEntry::new_file(&name), Some(reader))?;
                        Ok(())
                    })?;
                }
            }
            writer.finish()?;
        }
        "zip" => {
            let mut writer = zip::ZipWriter::new(out.as_file_mut());
            let opts =
                zip::write::SimpleFileOptions::default().compression_level(fast.then_some(1));
            for (name, path, dir, size) in entries {
                if dir {
                    writer.add_directory(name, opts)?;
                } else {
                    // Reserve ZIP64 headers early for near-4 GiB incompressible files.
                    let opts = opts.large_file(size >= 4_000_000_000);
                    writer.start_file(
                        name,
                        if password.is_empty() {
                            opts
                        } else {
                            opts.with_aes_encryption(zip::AesMode::Aes256, password)
                        },
                    )?;
                    stream_source(root, &path, size, |reader| {
                        io::copy(reader, &mut writer)?;
                        Ok(())
                    })?;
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

#[cfg(test)]
#[test]
fn large_index_obeys_explicit_and_default_limits() {
    let mut extended = budget();
    let mut standard = ArchiveBudget::new(ArchiveLimits::default());
    for i in 0..explorer_limits().max_entries {
        if i < 100_000 {
            standard.reserve_entry(1).unwrap();
        }
        extended.reserve_entry(1).unwrap();
    }
    assert!(standard.reserve_entry(1).is_err());
    assert!(extended.reserve_entry(1).is_err());
    assert_eq!(extended.entries(), 250_000);
}

#[cfg(test)]
fn run(root: &Path, paths: &[PathBuf], dest: &Path, password: &str, create: bool) -> Result<()> {
    run_profile(root, paths, dest, password, create, false, false)
}
fn run_profile(
    root: &Path,
    paths: &[PathBuf],
    dest: &Path,
    password: &str,
    create: bool,
    fast: bool,
    here: bool,
) -> Result<()> {
    if paths.is_empty()
        || paths.len() > explorer_limits().max_entries as usize
        || password.len() > 1024
    {
        return Err("Invalid selection".into());
    }
    if here && (create || paths[0].parent() != Some(dest)) {
        return Err("Invalid extraction directory".into());
    }
    let parent = if here {
        dest
    } else {
        tools::destination(root, dest)?
    };
    if !checked(root, parent)?.is_dir() {
        return Err("Choose a new destination".into());
    }

    if create {
        return pack(root, paths, dest, password, fast);
    }
    let src = &paths[0];
    if paths.len() != 1 || !checked(root, src)?.is_file() {
        return Err("Invalid archive".into());
    }
    let identity = fileonaut::core::identity::file_identity(src)?;
    let tmp = tempfile::tempdir_in(parent)?;
    if ext(src) == "rar"
        && src.file_stem().and_then(|s| s.to_str()).is_some_and(|s| {
            s.to_ascii_lowercase()
                .rsplit_once(".part")
                .is_some_and(|(_, n)| n.parse::<usize>().is_ok())
        })
    {
        volumes::rar(root, src, tmp.path(), password)?;
    } else {
        unpack(src, tmp.path(), password)?;
    }
    if identity != fileonaut::core::identity::file_identity(src)? {
        return Err("Source changed".into());
    }
    if here {
        let mut outputs = Vec::new();
        for entry in fs::read_dir(tmp.path())? {
            let entry = entry?;
            let target = dest.join(entry.file_name());
            tools::destination(root, &target)?;
            outputs.push((entry.path(), target));
        }
        for (entry, target) in outputs {
            if checked(root, &entry)?.is_dir() {
                tools::publish(root, &entry, &target)?;
            } else {
                tempfile::TempPath::try_from_path(entry)?.persist_noclobber(target)?;
            }
        }
        return Ok(());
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
pub async fn archive_estimate(
    app: tauri::AppHandle,
    paths: Vec<PathBuf>,
    fast: bool,
) -> std::result::Result<u64, String> {
    use fileonaut::core::archive::advisor::{CompressionGoal, advise_compression};
    let root = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        for p in &paths {
            checked(&root, p).map_err(|e| e.to_string())?;
        }
        advise_compression(
            &paths,
            if fast {
                CompressionGoal::Speed
            } else {
                CompressionGoal::Compatibility
            },
            explorer_limits(),
        )
        .map(|a| a.estimated_payload_bytes)
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn native_archive(
    app: tauri::AppHandle,
    paths: Vec<PathBuf>,
    destination: PathBuf,
    password: String,
    create: bool,
    fast: Option<bool>,
    here: Option<bool>,
) -> std::result::Result<(), String> {
    let root = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = crate::file_ops::OPERATION_LOCK
            .try_lock()
            .map_err(|_| "Operation engine is busy")?;
        let _lock = crate::process_lock::acquire(&root.join("journal"))?;
        run_profile(
            &root,
            &paths,
            &destination,
            &password,
            create,
            fast.unwrap_or(false),
            here.unwrap_or(false),
        )
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn here_checks_conflicts_before_publishing() {
        let dir = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let root = state.path().to_owned();
        let src = dir.path().join("sample");
        let zip = dir.path().join("a.zip");
        fs::write(&src, b"original").unwrap();
        run(&root, std::slice::from_ref(&src), &zip, "", true).unwrap();
        let extract = || {
            run_profile(
                &root,
                std::slice::from_ref(&zip),
                dir.path(),
                "",
                false,
                false,
                true,
            )
        };
        fs::write(&src, b"existing").unwrap();
        assert!(extract().is_err());
        assert_eq!(fs::read(&src).unwrap(), b"existing");
        fs::remove_file(&src).unwrap();
        extract().unwrap();
        assert_eq!(fs::read(&src).unwrap(), b"original");
    }
    #[test]
    fn stream_refuses_partial_reads_or_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("demo.bin");
        let root = tmp.path().join("state");
        fs::write(&file, b"example").unwrap();
        assert!(stream_source(&root, &file, 7, |_| Ok(())).is_err());
        assert!(
            stream_source(&root, &file, 7, |r| {
                io::copy(r, &mut io::sink())?;
                fs::write(&file, b"changed-size")?;
                Ok(())
            })
            .is_err()
        );
    }

    #[test]
    fn large_stream_roundtrip() {
        use std::io::{Seek, SeekFrom};
        let tmp = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let root = state.path().join("private");
        let p = tmp.path();
        let size = 129 * 1024 * 1024;
        let path = p.join("large.bin");
        let mut f = fs::File::create(&path).unwrap();
        f.seek(SeekFrom::Start(size - 4)).unwrap();
        f.write_all(b"test").unwrap();
        drop(f);
        let archive = p.join("data.zip");
        run(&root, std::slice::from_ref(&path), &archive, "", true).unwrap();
        let dest = p.join("output");
        run(&root, &[archive], &dest, "", false).unwrap();
        let copy = dest.join("large.bin");
        assert_eq!(fs::metadata(&copy).unwrap().len(), size);
        assert_eq!(
            fileonaut::core::identity::fingerprint_file(path)
                .unwrap()
                .hash,
            fileonaut::core::identity::fingerprint_file(copy)
                .unwrap()
                .hash
        );
    }
    #[test]
    fn large_stored_zip_input_is_streamed() {
        let temp = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let archive = temp.path().join("large.zip");
        let size = 129 * 1024 * 1024;
        let mut writer = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
        writer
            .start_file(
                "large.bin",
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
        io::copy(&mut io::repeat(42).take(size), &mut writer).unwrap();
        drop(writer.finish().unwrap());
        assert!(archive.metadata().unwrap().len() > size);
        let dest = temp.path().join("out");
        run(&state.path().join("private"), &[archive], &dest, "", false).unwrap();
        let path = dest.join("large.bin");
        assert_eq!(path.metadata().unwrap().len(), size);
        let mut f = fs::File::open(path).unwrap();
        let mut buf = [0u8; 65536];
        loop {
            let n = f.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            assert!(buf[..n].iter().all(|&byte| byte == 42));
        }
    }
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
            if suffix == "7z" {
                assert!(tools::browse(&root, &archive, None).is_err());
            }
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
        // This legacy RAR 2 fixture stores the literal bytes below in test.txt.
        // An application rename must not change the extracted payload.
        let original = b"FileWorks";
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
        let state = tempfile::tempdir().unwrap();
        let root = state.path().join("private");
        let out = temp.path().join("chosen");
        tools::browse(&root, &source, Some((&out, 0, "test.txt", ""))).unwrap();
        assert_eq!(fs::read(out.join("test.txt")).unwrap(), original);
        unpack(&source, &dest, "").unwrap();
        assert_eq!(fs::read(dest.join("test.txt")).unwrap(), original);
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
