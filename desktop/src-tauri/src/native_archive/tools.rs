use super::*;
use fileonaut::core::identity::{file_identity, fingerprint_file};
use serde::{Deserialize, Serialize};

#[derive(Serialize)]
pub struct Member {
    index: usize,
    name: String,
    size: u64,
    dir: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Parts {
    bytes: u64,
    chunk: u64,
    hash: String,
}

pub(super) fn destination<'a>(root: &Path, dest: &'a Path) -> Result<&'a Path> {
    let parent = dest.parent().ok_or("Invalid destination")?;
    if !checked(root, parent)?.is_dir() || dest.try_exists()? {
        return Err("Choose a new destination".into());
    }
    validate_entry_path(
        dest.file_name()
            .and_then(|s| s.to_str())
            .ok_or("Invalid name")?,
        false,
    )?;
    crate::protected_data::protect(root, dest)?;
    Ok(parent)
}

pub(super) fn publish(root: &Path, tmp: &Path, dest: &Path) -> Result<()> {
    destination(root, dest)?;
    let plan = directory_move::plan_directory_move(tmp, dest)?;
    let journal = Journal::open(root.join("journal"))?;
    let tracked = directory_move::execute_directory_move(&journal, &plan)?;
    tracked.result?;
    if let Some(e) = tracked.journal_error {
        return Err(e.into());
    }
    Ok(())
}

pub(super) fn browse(
    root: &Path,
    path: &Path,
    selection: Option<(&Path, usize, &str, &str)>,
) -> Result<Vec<Member>> {
    browse_with_password(root, path, selection, "")
}
fn browse_with_password(
    root: &Path,
    path: &Path,
    selection: Option<(&Path, usize, &str, &str)>,
    list_password: &str,
) -> Result<Vec<Member>> {
    if !checked(root, path)?.is_file() {
        return Err("Invalid archive".into());
    }
    if matches!(ext(path).as_str(), "rar" | "7z") {
        let id = file_identity(path)?;
        let mut members = Vec::new();
        let mut budget = budget();
        let password = selection.map_or(list_password, |s| s.3);
        let mut names = 0usize;
        let mut add = |name: String, dir: bool, size: u64| -> Result<()> {
            budget.reserve_entry(size)?;
            names += name.len();
            if names > 16 * 1024 * 1024 {
                return Err("Archive directory too large".into());
            }
            members.push(Member {
                index: members.len(),
                name,
                size,
                dir,
            });
            Ok(())
        };
        let file = fs::File::open(path)?;
        if ext(path) == "7z" {
            let reader = ArchiveReader::new_with_memory_limit(
                file,
                Password::new(password),
                (CODEC_MEMORY / 1024) as usize,
            )?;
            for e in &reader.archive().files {
                if e.windows_attributes() & 0x400 != 0 {
                    return Err("Links are unsupported".into());
                }
                add(e.name().to_owned(), e.is_directory(), e.size())?;
            }
        } else {
            let options = rars::ArchiveReadOptions::with_password(password.as_bytes())
                .with_max_header_count(explorer_limits().max_entries)
                .with_max_header_bytes(64 * 1024 * 1024)
                .with_max_reader_workspace_bytes(CODEC_MEMORY);
            let archive = rars::ArchiveReader::read_reader_with_options(file, options)?;
            for item in archive.members() {
                let m = item.meta;
                if m.is_redirection || m.is_split_before || m.is_split_after {
                    return Err("Unsupported link or split archive".into());
                }
                add(
                    std::str::from_utf8(&m.name)?.to_owned(),
                    m.is_directory,
                    m.unpacked_size,
                )?;
            }
        }
        if let Some((dest, index, expected, _)) = selection {
            let member = members.get(index).ok_or("Unknown member")?;
            if member.dir || member.name != expected {
                return Err("Invalid selection".into());
            }
            let relative = validate_entry_path(&expected.replace(char::from(92), "/"), false)?;
            let tmp = tempfile::tempdir_in(destination(root, dest)?)?;
            unpack_selected(path, tmp.path(), password, Some(&relative))?;
            let output = tmp.path().join(relative);
            if file_identity(path)? != id
                || !output.is_file()
                || output.metadata()?.len() != member.size
            {
                return Err("Archive changed".into());
            }
            publish(root, tmp.path(), dest)?;
            return Ok(vec![]);
        }
        return Ok(members);
    }
    if ext(path) != "zip" {
        return Err("Invalid ZIP".into());
    }
    let id = file_identity(path)?;
    let mut zip = zip::ZipArchive::new(fs::File::open(path)?)?;
    if zip.len() > explorer_limits().max_entries as usize {
        return Err("Too many entries".into());
    }
    if let Some((dest, index, expected, password)) = selection {
        let parent = destination(root, dest)?;
        let mut entry = zip.by_index_decrypt(index, password.as_bytes())?;
        if entry.is_symlink() || entry.is_dir() || entry.name()? != expected {
            return Err("Invalid selection".into());
        }
        let tmp = tempfile::tempdir_in(parent)?;
        let mut output = Output {
            folder: tmp.path(),
            budget: budget(),
        };
        output.item(expected, false, entry.size(), &mut entry)?;
        if file_identity(path)? != id {
            return Err("Source changed".into());
        }
        publish(root, tmp.path(), dest)?;
        return Ok(vec![]);
    }
    let mut names = 0usize;
    let mut members = Vec::new();
    for index in 0..zip.len() {
        // A damaged local header must not hide independent healthy members.
        let Ok(entry) = zip.by_index_raw(index) else {
            continue;
        };
        if entry.is_symlink() {
            continue;
        }
        let Ok(name) = entry.name() else { continue };
        let dir = entry.is_dir();
        if validate_entry_path(&name.replace('\\', "/"), dir).is_err() {
            continue;
        }
        names += name.len();
        if names > 16 * 1024 * 1024 {
            return Err("ZIP directory too large".into());
        }
        members.push(Member {
            index,
            name: name.into_owned(),
            size: entry.size(),
            dir,
        });
    }
    Ok(members)
}

fn split(root: &Path, source: &Path, dest: &Path, chunk: u64) -> Result<()> {
    use fileonaut::core::hashing::{HashAlgorithm, hash_reader};
    let parent = destination(root, dest)?;
    let size = checked(root, source)?;
    if !size.is_file() || chunk == 0 || size.len().div_ceil(chunk) > 100_000 {
        return Err("Invalid part size".into());
    }
    let before = fingerprint_file(source)?;
    let manifest = serde_json::to_vec(&Parts {
        bytes: before.bytes,
        chunk,
        hash: before.hash.clone(),
    })?;
    let mut name = dest
        .file_name()
        .ok_or("Invalid destination")?
        .to_os_string();
    name.push(".fwpartial");
    let stage = parent.join(name);
    let marker = stage.join("parts.json");
    if !stage.try_exists()? {
        destination(root, &stage)?;
        let tmp = tempfile::tempdir_in(parent)?;
        let mut f = fs::File::create_new(tmp.path().join("parts.json"))?;
        f.write_all(&manifest)?;
        f.sync_all()?;
        drop(f);
        publish(root, tmp.path(), &stage)?;
    }
    let meta = checked(root, &marker)?;
    let mut previous = Vec::new();
    if !meta.is_file() || meta.len() > 4096 {
        return Err("Invalid parts".into());
    }
    fs::File::open(&marker)?
        .take(4097)
        .read_to_end(&mut previous)?;
    if previous != manifest {
        return Err("Previous transfer does not match this file or part size".into());
    }
    let id = directory_move::directory_identity(&stage)?;
    let count = before.bytes.div_ceil(chunk);
    let mut input = BufReader::new(fs::File::open(source)?);
    for i in 0..count {
        let n = chunk.min(before.bytes - i * chunk);
        let path = stage.join(format!("part.{i:06}"));
        if path.try_exists()? {
            let m = checked(root, &path)?;
            if !m.is_file()
                || m.len() != n
                || fingerprint_file(&path)?.hash
                    != hash_reader((&mut input).take(n), HashAlgorithm::Blake3)?
            {
                return Err("Parts checksum mismatch".into());
            }
        } else {
            space(parent, n)?;
            if directory_move::directory_identity(&stage)? != id {
                return Err("Destination changed".into());
            }
            let mut part = tempfile::NamedTempFile::new_in(parent)?;
            if io::copy(&mut (&mut input).take(n), &mut part)? != n {
                return Err("Source changed".into());
            }
            part.as_file().sync_all()?;
            part.persist_noclobber(&path)?;
        }
    }
    if fingerprint_file(source)? != before
        || directory_move::directory_identity(&stage)? != id
        || fs::read_dir(&stage)?
            .take(count as usize + 2)
            .collect::<io::Result<Vec<_>>>()?
            .len() as u64
            != count + 1
    {
        return Err("Source or destination changed".into());
    }
    publish(root, &stage, dest)
}

fn join(root: &Path, folder: &Path, dest: &Path) -> Result<()> {
    let parent = destination(root, dest)?;
    let path = folder.join("parts.json");
    let meta = checked(root, &path)?;
    if !meta.is_file() || meta.len() > 4096 {
        return Err("Invalid parts".into());
    }
    let m: Parts = serde_json::from_reader(fs::File::open(path)?.take(4097))?;
    if m.chunk == 0 || m.bytes.div_ceil(m.chunk) > 100_000 || m.hash.len() != 64 {
        return Err("Invalid parts".into());
    }
    space(parent, m.bytes)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    for i in 0..m.bytes.div_ceil(m.chunk) {
        let path = folder.join(format!("part.{i:06}"));
        let meta = checked(root, &path)?;
        let n = m.chunk.min(m.bytes - i * m.chunk);
        if !meta.is_file()
            || meta.len() != n
            || io::copy(&mut fs::File::open(path)?.take(n), &mut tmp)? != n
        {
            return Err("Invalid parts".into());
        }
    }
    tmp.as_file().sync_all()?;
    if fingerprint_file(tmp.path())?.hash != m.hash {
        return Err("Parts checksum mismatch".into());
    }
    destination(root, dest)?;
    tmp.persist_noclobber(dest)?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum Tool {
    RepairRar {
        destination: PathBuf,
        password: String,
    },
    Salvage {
        destination: PathBuf,
        #[serde(default)]
        password: String,
    },
    Verify {
        password: String,
    },
    List {
        password: Option<String>,
    },
    Number {
        destination: PathBuf,
        mib: u32,
    },
    Combine {
        destination: PathBuf,
        #[serde(default)]
        password: String,
    },
    Extract {
        destination: PathBuf,
        index: usize,
        name: String,
        password: String,
    },
    Split {
        destination: PathBuf,
        mib: u32,
    },
    Join {
        destination: PathBuf,
    },
}
#[tauri::command]
pub async fn archive_tool(
    app: tauri::AppHandle,
    path: PathBuf,
    tool: Tool,
) -> std::result::Result<Vec<Member>, String> {
    let root = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = crate::file_ops::OPERATION_LOCK
            .try_lock()
            .map_err(|_| "Operation engine is busy")?;
        let _lock = crate::process_lock::acquire(&root.join("journal"))?;
        match tool {
            Tool::RepairRar {
                destination,
                password,
            } => repair_rar(&root, &path, &destination, &password).map(|()| vec![]),
            Tool::Salvage {
                destination,
                password,
            } => salvage(&root, &path, &destination, &password),
            Tool::Verify { password } => verify_archive(&root, &path, &password).map(|()| vec![]),
            Tool::List { password } => {
                browse_with_password(&root, &path, None, password.as_deref().unwrap_or(""))
            }
            Tool::Number { destination, mib } => {
                volumes::number(&root, &path, &destination, u64::from(mib) << 20).map(|()| vec![])
            }
            Tool::Combine {
                destination,
                password,
            } => volumes::combine(&root, &path, &destination, &password).map(|()| vec![]),
            Tool::Extract {
                destination,
                index,
                name,
                password,
            } => browse(&root, &path, Some((&destination, index, &name, &password))),
            Tool::Split { destination, mib } => {
                split(&root, &path, &destination, u64::from(mib) << 20).map(|()| vec![])
            }
            Tool::Join { destination } => join(&root, &path, &destination).map(|()| vec![]),
        }
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

// Restrict the decoder to a fresh directory. Only a fully readable output
// can be published and the source is never passed as a repair destination.
fn repair_rar(root: &Path, path: &Path, dest: &Path, password: &str) -> Result<()> {
    if ext(path) != "rar"
        || ext(dest) != "rar"
        || !checked(root, path)?.is_file()
        || password.len() > 1024
    {
        return Err("Invalid RAR selection".into());
    }
    let parent = destination(root, dest)?;
    let before = fingerprint_file(path)?;
    space(parent, before.bytes)?;
    let tmp = tempfile::tempdir_in(parent)?;
    let repaired = tmp.path().join("verified.rar");
    let opts = rars::ArchiveReadOptions::with_password(password.as_bytes())
        .with_max_reader_workspace_bytes(CODEC_MEMORY)
        .with_max_header_count(explorer_limits().max_entries)
        .with_max_header_bytes(64 * 1024 * 1024)
        .with_max_total_output_bytes(explorer_limits().max_total_bytes);
    let report = rars::ArchiveReader::repair_path_to_path_with_options(path, &repaired, opts)?;
    if !report.changed {
        return Err("No repair needed".into());
    }
    verify_archive(root, &repaired, password)?;
    if before != fingerprint_file(path)? {
        return Err("Archive changed".into());
    }
    destination(root, dest)?;
    tempfile::TempPath::try_from_path(repaired)?.persist_noclobber(dest)?;
    Ok(())
}

// Opt-in local-header fallback for interrupted ZIP writers. Never scan arbitrary
// payload bytes for magic or infer a missing size. Publish only complete members.
fn salvage(root: &Path, path: &Path, dest: &Path, password: &str) -> Result<Vec<Member>> {
    if ext(path) != "zip" || !checked(root, path)?.is_file() {
        return Err("Invalid ZIP".into());
    }
    let before = fingerprint_file(path)?;
    let tmp = tempfile::tempdir_in(destination(root, dest)?)?;
    let mut limits = budget();
    let mut saved = Vec::new();
    let mut names = 0;
    let mut save = |mut item: zip::read::ZipFile<'_, BufReader<fs::File>>| -> Result<()> {
        let n = item.size();
        limits.reserve_entry(n)?;
        if item.is_dir() || item.is_symlink() {
            return Ok(());
        }
        let Ok(name) = item.name() else {
            return Ok(());
        };
        let Ok(relative) = validate_entry_path(&name.replace(char::from(92), "/"), false) else {
            return Ok(());
        };
        let name = name.into_owned();
        names += name.len();
        if names > 16 * 1024 * 1024 {
            return Err("Archive directory too large".into());
        }
        let target = tmp.path().join(relative);
        if target.try_exists()? {
            return Ok(());
        }
        space(tmp.path(), n)?;
        let mut file = tempfile::NamedTempFile::new_in(tmp.path())?;
        match io::copy(&mut (&mut item).take(n.saturating_add(1)), &mut file) {
            Ok(len) if len == n => {}
            Err(e) if e.kind() == io::ErrorKind::StorageFull => return Err(e.into()),
            _ => return Ok(()),
        }
        file.as_file().sync_all()?;
        fs::create_dir_all(target.parent().ok_or("Invalid target")?)?;
        file.persist_noclobber(target)?;
        saved.push(Member {
            index: saved.len(),
            name,
            size: n,
            dir: false,
        });
        Ok(())
    };
    // The index lets us skip a broken local header. If the index itself is
    // gone, consume only consecutive local records with supported headers.
    if let Ok(mut archive) = zip::ZipArchive::new(BufReader::new(fs::File::open(path)?)) {
        if archive.len() > explorer_limits().max_entries as usize {
            return Err("Too many entries".into());
        }
        for i in 0..archive.len() {
            if let Ok(item) = archive.by_index_decrypt(i, password.as_bytes()) {
                save(item)?;
            }
        }
    } else {
        let mut input = BufReader::new(fs::File::open(path)?);
        while let Ok(Some(item)) = zip::read::read_zipfile_from_stream_with_options(
            &mut input,
            zip::ZipReadOptions::new()
                .password((!password.is_empty()).then_some(password.as_bytes())),
        ) {
            save(item)?;
        }
    }
    if saved.is_empty() {
        return Err("No readable ZIP files found".into());
    }
    if before != fingerprint_file(path)? {
        return Err("Archive changed".into());
    }
    publish(root, tmp.path(), dest)?;
    Ok(saved)
}

fn verify_archive(root: &Path, path: &Path, password: &str) -> Result<()> {
    if !checked(root, path)?.is_file() {
        return Err("Invalid archive".into());
    }
    let id = file_identity(path)?;
    let file = fs::File::open(path)?;
    let mut limits = budget();
    match ext(path).as_str() {
        "zip" => {
            let mut zip = zip::ZipArchive::new(file)?;
            for i in 0..zip.len() {
                let mut entry = zip.by_index_decrypt(i, password.as_bytes())?;
                let n = entry.size();
                limits.reserve_entry(n)?;
                if io::copy(&mut (&mut entry).take(n.saturating_add(1)), &mut io::sink())? != n {
                    return Err("Invalid ZIP member".into());
                }
            }
        }
        "7z" => {
            let mut reader = ArchiveReader::new_with_memory_limit(
                file,
                Password::new(password),
                (CODEC_MEMORY / 1024) as usize,
            )?;
            reader.for_each_entries(|e, r| {
                limits.reserve_entry(e.size())?;
                if io::copy(&mut r.take(e.size().saturating_add(1)), &mut io::sink())? != e.size() {
                    return Err(io::Error::other("Invalid member").into());
                }
                Ok(true)
            })?;
        }
        "rar" => {
            let opts = rars::ArchiveReadOptions::with_password(password.as_bytes())
                .with_max_reader_workspace_bytes(CODEC_MEMORY)
                .with_max_header_count(explorer_limits().max_entries)
                .with_max_header_bytes(64 * 1024 * 1024)
                .with_max_total_output_bytes(explorer_limits().max_total_bytes);
            rars::ArchiveReader::read_reader_with_options(file, opts)?.test_with_options(opts)?;
        }
        _ => return Err("Unsupported archive".into()),
    }
    if id != file_identity(path)? {
        return Err("Archive changed".into());
    }
    Ok(())
}

#[tauri::command]
pub async fn preview_member(
    app: tauri::AppHandle,
    path: PathBuf,
    index: usize,
    name: String,
    password: String,
) -> std::result::Result<tauri::ipc::Response, String> {
    let root = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = crate::file_ops::OPERATION_LOCK
            .try_lock()
            .map_err(|_| "Operation engine is busy")?;
        preview(&root, &path, index, &name, &password)
            .map(tauri::ipc::Response::new)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

fn preview(root: &Path, path: &Path, index: usize, name: &str, password: &str) -> Result<Vec<u8>> {
    let entries = browse_with_password(root, path, None, password)?;
    let member = entries
        .iter()
        .find(|e| e.index == index && e.name == name && !e.dir)
        .ok_or("Unknown member")?;
    if member.size > 8 * 1024 * 1024 {
        return Err("Preview too large".into());
    }
    let relative = validate_entry_path(&name.replace('\\', "/"), false)?;
    let mut data = Vec::new();
    if ext(path) == "zip" {
        let mut zip = zip::ZipArchive::new(fs::File::open(path)?)?;
        let mut item = zip.by_index_decrypt(index, password.as_bytes())?;
        if item.name()? != name || item.is_symlink() {
            return Err("Archive changed".into());
        }
        (&mut item).take(member.size + 1).read_to_end(&mut data)?;
    } else {
        let tmp = tempfile::tempdir()?;
        unpack_selected(path, tmp.path(), password, Some(&relative))?;
        fs::File::open(tmp.path().join(relative))?
            .take(member.size + 1)
            .read_to_end(&mut data)?;
    }
    if data.len() as u64 != member.size {
        return Err("Invalid member".into());
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn split_join_checks_hash_and_no_clobber() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path();
        let state = tempfile::tempdir().unwrap();
        let root = state.path().join("private");
        let src = p.join("a.zip");
        let parts = p.join("parts");
        let dest = p.join("copy.zip");
        fs::write(&src, b"1234567").unwrap();
        split(&root, &src, &parts, 3).unwrap();
        let stage = p.join("parts.fwpartial");
        let first = file_identity(parts.join("part.000000")).unwrap();
        fs::rename(&parts, &stage).unwrap();
        fs::remove_file(stage.join("part.000002")).unwrap();
        assert!(split(&root, &src, &parts, 2).is_err());
        split(&root, &src, &parts, 3).unwrap();
        assert_eq!(file_identity(parts.join("part.000000")).unwrap(), first);
        join(&root, &parts, &dest).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"1234567");
        assert!(join(&root, &parts, &dest).is_err());
        fs::write(parts.join("part.000001"), b"abc").unwrap();
        assert!(join(&root, &parts, &p.join("bad")).is_err());
        assert!(!p.join("bad").exists());
    }
    #[test]
    fn fast_seven_zip_selection() {
        let t = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let root = state.path().join("private");
        let p = t.path();
        let archive = p.join("data.7z");
        let dest = p.join("out");
        fs::write(p.join("a"), b"a").unwrap();
        fs::write(p.join("b"), b"second").unwrap();
        run_profile(
            &root,
            &[p.join("a"), p.join("b")],
            &archive,
            "",
            true,
            true,
            false,
        )
        .unwrap();
        let entries = browse(&root, &archive, None).unwrap();
        let i = entries.iter().position(|m| m.name == "b").unwrap();
        verify_archive(&root, &archive, "").unwrap();
        assert_eq!(preview(&root, &archive, i, "b", "").unwrap(), b"second");
        browse(&root, &archive, Some((&dest, i, "b", ""))).unwrap();
        assert_eq!(fs::read(dest.join("b")).unwrap(), b"second");
        assert!(!dest.join("a").exists());
    }
    #[test]
    fn damaged_member_does_not_publish_or_block_healthy_member() {
        let state = tempfile::tempdir().unwrap();
        let root = state.path().join("private");
        let t = tempfile::tempdir().unwrap();
        let p = t.path();
        let path = p.join("broken.zip");
        let mut z = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        for name in ["bad", "good"] {
            z.start_file(
                name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
            z.write_all(b"fixture-bytes").unwrap();
        }
        z.finish().unwrap();
        let mut data = fs::read(&path).unwrap();
        let first = data
            .windows(13)
            .position(|v| v == b"fixture-bytes")
            .unwrap();
        data[first] ^= 1;
        fs::write(&path, data).unwrap();
        let dest = p.join("recovered");
        assert!(browse(&root, &path, Some((&dest, 0, "bad", ""))).is_err());
        assert!(!dest.exists());
        assert!(verify_archive(&root, &path, "").is_err());
        browse(&root, &path, Some((&dest, 1, "good", ""))).unwrap();
        assert_eq!(fs::read(dest.join("good")).unwrap(), b"fixture-bytes");
    }
    #[test]
    fn salvage_local_headers_skips_bad_crc_and_unsafe_paths() {
        let temp = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let p = temp.path();
        let src = p.join("broken.zip");
        let dest = p.join("saved");
        let mut z = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        for name in ["bad", "../escape", "docs/good"] {
            z.start_file(
                name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
            z.write_all(b"example").unwrap();
        }
        let mut bytes = z.finish().unwrap().into_inner();
        let cd = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        bytes.truncate(cd);
        bytes[33] ^= 1;
        fs::write(&src, bytes).unwrap();
        let result = salvage(state.path(), &src, &dest, "").unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(fs::read(dest.join("docs/good")).unwrap(), b"example");
        assert!(!dest.join("bad").exists());
        assert!(!p.join("escape").exists());
        assert!(salvage(state.path(), &src, &dest, "").is_err());
    }
    #[test]
    fn salvage_password_and_missing_local_header() {
        let t = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let src = t.path().join("test.zip");
        let mut z = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        for name in ["lost", "saved"] {
            z.start_file(
                name,
                zip::write::SimpleFileOptions::default()
                    .with_aes_encryption(zip::AesMode::Aes256, "secret"),
            )
            .unwrap();
            z.write_all(b"original").unwrap();
        }
        let mut data = z.finish().unwrap().into_inner();
        data[0] = 0;
        fs::write(&src, &data).unwrap();
        let dest = t.path().join("indexed");
        assert!(salvage(state.path(), &src, &dest, "wrong").is_err());
        assert!(!dest.exists());
        assert_eq!(
            salvage(state.path(), &src, &dest, "secret").unwrap().len(),
            1
        );
        assert_eq!(fs::read(dest.join("saved")).unwrap(), b"original");
        data[0] = b'P';
        data.truncate(data.windows(4).position(|w| w == b"PK\x01\x02").unwrap());
        fs::write(&src, &data).unwrap();
        let local = t.path().join("local");
        assert_eq!(
            salvage(state.path(), &src, &local, "secret").unwrap().len(),
            2
        );
        assert_eq!(fs::read(local.join("lost")).unwrap(), b"original");
    }
    #[test]
    fn rar_embedded_recovery_restores_bytes_and_preserves_input() {
        let temp = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let src = temp.path().join("damage.rar");
        let dest = temp.path().join("repair.rar");
        let mut builder = rars::Builder::new(rars::ArchiveVersion::Rar50)
            .store(true)
            .recovery_percent(Some(10));
        builder
            .add_bytes(b"sample".to_vec(), vec![31u8; 65536], None, None)
            .unwrap();
        let original = builder.to_bytes().unwrap();
        let mut damaged = original.clone();
        damaged[4096] ^= 0xff;
        fs::write(&src, &damaged).unwrap();
        assert!(verify_archive(state.path(), &src, "").is_err());
        repair_rar(state.path(), &src, &dest, "").unwrap();
        assert_eq!(fs::read(&src).unwrap(), damaged);
        assert_eq!(fs::read(&dest).unwrap(), original);
        assert!(repair_rar(state.path(), &src, &dest, "").is_err());
        let other = temp.path().join("invalid.rar");
        fs::write(&src, b"unrecoverable").unwrap();
        assert!(repair_rar(state.path(), &src, &other, "").is_err());
        assert!(!other.exists());
    }
    #[test]
    fn zip_member_only() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path();
        let state = tempfile::tempdir().unwrap();
        let root = state.path().join("private");
        let path = p.join("a.zip");
        let dest = p.join("out");
        let mut z = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        for name in ["a", "b/c", "../evil"] {
            z.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(b"abc").unwrap();
        }
        z.finish().unwrap();
        assert_eq!(browse(&root, &path, None).unwrap().len(), 2);
        assert_eq!(preview(&root, &path, 1, "b/c", "").unwrap(), b"abc");
        assert!(browse(&root, &path, Some((&dest, 1, "wrong", ""))).is_err());
        browse(&root, &path, Some((&dest, 1, "b/c", ""))).unwrap();
        assert!(!dest.join("a").exists());
        assert_eq!(fs::read(dest.join("b/c")).unwrap(), b"abc");
    }
}
