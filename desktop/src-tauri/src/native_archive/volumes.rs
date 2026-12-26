use super::*;
use fileworks::core::identity::fingerprint_file;
use std::io::{Seek, SeekFrom};

fn paths(root: &Path, first: &Path) -> Result<Vec<PathBuf>> {
    let name = first
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("Invalid archive")?;
    let lower = name.to_ascii_lowercase();
    let mut list = Vec::new();
    let (stem, kind, width) = if lower.ends_with(".001") {
        (&name[..name.len() - 3], "raw", 3)
    } else if lower.ends_with(".z01") {
        (&name[..name.len() - 3], "zip", 2)
    } else if let Some(i) = lower.rfind(".part").filter(|_| lower.ends_with(".rar")) {
        let digits = &lower[i + 5..lower.len() - 4];
        if digits.parse::<usize>() != Ok(1) || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err("Select the first volume".into());
        }
        (&name[..i + 5], "rar", digits.len())
    } else {
        return Err("Select the first volume".into());
    };
    for i in 1..=100_000 {
        let p = if i == 1 {
            first.to_owned()
        } else {
            first.with_file_name(match kind {
                "zip" => format!("{stem}z{i:02}"),
                "rar" => format!("{stem}{i:0width$}.rar"),
                _ => format!("{stem}{i:03}"),
            })
        };
        if !p.try_exists()? {
            break;
        }
        if !checked(root, &p)?.is_file() {
            return Err("Invalid volume".into());
        }
        list.push(p);
    }
    if kind == "raw" {
        for entry in fs::read_dir(first.parent().ok_or("Invalid volume path")?)? {
            let name = entry?.file_name();
            if name
                .to_str()
                .and_then(|s| s.strip_prefix(stem))
                .is_some_and(|n| {
                    n.len() >= 3
                        && n.bytes().all(|b| b.is_ascii_digit())
                        && n.parse::<usize>().unwrap_or(usize::MAX) > list.len()
                })
            {
                return Err("Missing volume".into());
            }
        }
    }
    if kind == "zip" {
        let last = first.with_extension("zip");
        if !checked(root, &last)?.is_file() {
            return Err("Missing final ZIP".into());
        }
        list.push(last);
    }
    if list.is_empty() || list.len() >= 100_000 {
        return Err("Invalid volume count".into());
    }
    Ok(list)
}

fn u16at(b: &[u8], i: usize) -> usize {
    u16::from_le_bytes([b[i], b[i + 1]]) as usize
}
fn u32at(b: &[u8], i: usize) -> u64 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as u64
}
// Convert standard split ZIP offsets in a private temporary file. ZIP64 spans fail closed.
fn normalize(f: &mut fs::File, starts: &[u64]) -> Result<()> {
    let n = f.metadata()?.len();
    let mut tail = vec![0; n.min(65557) as usize];
    f.seek(SeekFrom::End(-(tail.len() as i64)))?;
    f.read_exact(&mut tail)?;
    let i = (0..tail.len().saturating_sub(21))
        .rev()
        .find(|&i| &tail[i..i + 4] == b"PK\x05\x06" && i + 22 + u16at(&tail, i + 20) == tail.len())
        .ok_or("Invalid ZIP directory")?;
    let end = n - (tail.len() - i) as u64;
    let e = &mut tail[i..];
    let count = u16at(e, 10);
    let start = starts.get(u16at(e, 6)).ok_or("Missing ZIP volume")? + u32at(e, 16);
    if u16at(e, 4) + 1 != starts.len() || count == 65535 || start + u32at(e, 12) != end {
        return Err("Unsupported split ZIP or missing volume".into());
    }
    let mut off = start;
    for _ in 0..count {
        let mut header = [0u8; 46];
        f.seek(SeekFrom::Start(off))?;
        f.read_exact(&mut header)?;
        if &header[..4] != b"PK\x01\x02" {
            return Err("Invalid central directory".into());
        }
        let local =
            starts.get(u16at(&header, 34)).ok_or("Missing ZIP volume")? + u32at(&header, 42);
        if local >= start {
            return Err("Invalid ZIP offset".into());
        }
        header[34..36].fill(0);
        header[42..46].copy_from_slice(&u32::try_from(local)?.to_le_bytes());
        f.seek(SeekFrom::Start(off))?;
        f.write_all(&header)?;
        off += 46 + (u16at(&header, 28) + u16at(&header, 30) + u16at(&header, 32)) as u64;
    }
    if off != end {
        return Err("Invalid directory length".into());
    }
    e[4..8].fill(0);
    e[8..10].copy_from_slice(&(count as u16).to_le_bytes());
    e[16..20].copy_from_slice(&u32::try_from(start)?.to_le_bytes());
    f.seek(SeekFrom::Start(end))?;
    f.write_all(e)?;
    Ok(())
}

pub(super) fn combine(root: &Path, first: &Path, dest: &Path) -> Result<()> {
    let parent = tools::destination(root, dest)?;
    let parts = paths(root, first)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    let mut starts = Vec::new();
    for p in parts {
        let meta = checked(root, &p)?;
        space(parent, meta.len())?;
        starts.push(temp.stream_position()?);
        stream_source(root, &p, meta.len(), |input| {
            io::copy(input, &mut temp)?;
            Ok(())
        })?;
    }
    if ext(first) == "z01" {
        normalize(temp.as_file_mut(), &starts)?;
    }
    temp.as_file().sync_all()?;
    let stem = first
        .file_stem()
        .and_then(|x| x.to_str())
        .ok_or("Invalid name")?;
    if ext(first) == "z01" || stem.to_ascii_lowercase().ends_with(".zip") {
        let mut zip = zip::ZipArchive::new(temp.reopen()?)?;
        let mut limits = budget();
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i)?;
            limits.reserve_entry(entry.size())?;
            let n = entry.size();
            if io::copy(&mut (&mut entry).take(n + 1), &mut io::sink())? != n {
                return Err("Invalid ZIP member".into());
            }
        }
    }
    temp.persist_noclobber(dest)?;
    Ok(())
}
pub(super) fn number(root: &Path, source: &Path, dest: &Path, chunk: u64) -> Result<()> {
    let parent = tools::destination(root, dest)?;
    let meta = checked(root, source)?;
    if !meta.is_file() || chunk == 0 || meta.len().div_ceil(chunk) > 99999 {
        return Err("Invalid part size".into());
    }
    let before = fingerprint_file(source)?;
    let name = source
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("Invalid name")?;
    space(parent, before.bytes)?;
    let tmp = tempfile::tempdir_in(parent)?;
    stream_source(root, source, before.bytes, |input| {
        for i in 0..before.bytes.div_ceil(chunk).max(1) {
            let mut f = fs::File::create_new(tmp.path().join(format!("{name}.{:03}", i + 1)))?;
            let n = (before.bytes - i * chunk).min(chunk);
            if io::copy(&mut input.take(n), &mut f)? != n {
                return Err("Source changed".into());
            }
            f.sync_all()?;
        }
        Ok(())
    })?;
    if fingerprint_file(source)? != before {
        return Err("Source changed".into());
    }
    tools::publish(root, tmp.path(), dest)
}
struct Writer {
    file: fs::File,
    folder: PathBuf,
}
impl Write for Writer {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        space(&self.folder, b.len() as u64)?;
        self.file.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.sync_all()
    }
}
pub(super) fn rar(root: &Path, first: &Path, folder: &Path, password: &str) -> Result<()> {
    let list = paths(root, first)?;
    if list.len() > 512 {
        return Err("Too many simultaneous RAR volumes".into());
    }
    let options = rars::ArchiveReadOptions::with_password(password.as_bytes())
        .with_max_reader_workspace_bytes(CODEC_MEMORY)
        .with_max_header_count(100_000)
        .with_max_header_bytes(64 * 1024 * 1024)
        .with_max_total_output_bytes(ArchiveLimits::default().max_total_bytes);
    let mut volumes = vec![];
    for path in list {
        let archive =
            rars::ArchiveReader::read_reader_with_options(fs::File::open(path)?, options)?;
        if archive.members().any(|m| m.meta.is_redirection) {
            return Err("Links are unsupported".into());
        }
        volumes.push(archive);
    }
    if volumes
        .last()
        .is_some_and(|a| a.has_next_volume() == Some(true))
    {
        return Err("Missing RAR volume".into());
    }
    let mut limits = budget();
    rars::extract_volumes_to_with_options(&volumes, options, |e| {
        limits.reserve_entry(0)?;
        let target = folder.join(rar_name(&e.name, e.is_directory)?);
        if e.is_directory {
            fs::create_dir_all(target)?;
            return Ok(Box::new(io::sink()));
        }
        if let Some(p) = target.parent() {
            fs::create_dir_all(p)?
        }
        Ok(Box::new(Writer {
            file: fs::File::create_new(target)?,
            folder: folder.to_owned(),
        }))
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn split_zip_roundtrip() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path();
        let state = tempfile::tempdir().unwrap();
        let root = state.path().to_owned();
        let source = p.join("file");
        fs::write(&source, b"ok").unwrap();
        let zip = p.join("test.zip");
        run(&root, &[source], &zip, "", true).unwrap();
        let mut bytes = fs::read(&zip).unwrap();
        let end = bytes.len() - 22;
        let offset = u32at(&bytes, end + 16) as usize;
        bytes[end + 4] = 1;
        bytes[end + 6] = 1;
        bytes[end + 16..end + 20].fill(0);
        let part = p.join("test.z01");
        fs::write(&part, &bytes[..offset]).unwrap();
        fs::write(&zip, &bytes[offset..]).unwrap();
        combine(&root, &part, &p.join("joined.zip")).unwrap();
    }
    #[test]
    fn standard_roundtrip() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path();
        let root = p.join("private");
        let dir = p.join("work");
        fs::create_dir(&dir).unwrap();
        let source = dir.join("example.bin");
        fs::write(&source, b"abcdefg").unwrap();
        let parts = dir.join("parts");
        number(&root, &source, &parts, 3).unwrap();
        let target = dir.join("output");
        combine(&root, &parts.join("example.bin.001"), &target).unwrap();
        assert_eq!(fs::read(target).unwrap(), b"abcdefg");
        fs::remove_file(parts.join("example.bin.002")).unwrap();
        assert!(paths(&root, &parts.join("example.bin.001")).is_err());
        assert!(paths(&root, &dir.join("x.part2.rar")).is_err());
    }
}
