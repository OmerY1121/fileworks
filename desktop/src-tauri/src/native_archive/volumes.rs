use super::*;
use fileonaut::core::identity::fingerprint_file;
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
fn u64at(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}
fn absolute(starts: &[u64], disk: u64, offset: u64) -> Result<u64> {
    let index = usize::try_from(disk)?;
    let pos = starts
        .get(index)
        .ok_or("Missing ZIP volume")?
        .checked_add(offset)
        .ok_or("Bad ZIP offset")?;
    if starts.get(index + 1).is_some_and(|end| pos >= *end) {
        return Err("Bad disk offset".into());
    }
    Ok(pos)
}

// ZIP64 fields appear in sentinel order. Preserve sizes and unrelated extras,
// replacing the volume-local offset with the absolute position in the joined ZIP.
fn relocate(header: &mut [u8; 46], extra: &mut Vec<u8>, starts: &[u64], start: u64) -> Result<()> {
    let mut disk = u16at(header, 34) as u64;
    let mut offset = u32at(header, 42);
    let wide_offset = offset == u32::MAX as u64;
    let wide_disk = disk == 65535;
    let sizes = [24, 20]
        .iter()
        .filter(|&&i| u32at(header, i) == u32::MAX as u64)
        .count()
        * 8;
    let mut pos = 0;
    let mut wide = None;
    while pos < extra.len() {
        if extra.len() - pos < 4 {
            return Err("Truncated ZIP extra".into());
        }
        let end = pos + 4 + u16at(extra, pos + 2);
        if end > extra.len() {
            return Err("Invalid ZIP extra".into());
        }
        if u16at(extra, pos) == 1 {
            if wide.is_some() {
                return Err("Duplicate ZIP64 extra".into());
            }
            wide = Some(pos..end);
        }
        pos = end;
    }
    let mut payload = Vec::new();
    if wide_offset || wide_disk || sizes != 0 {
        let range = wide.ok_or("Missing ZIP64 extra")?;
        let data = &extra[range.start + 4..range.end];
        if data.len() != sizes + 8 * usize::from(wide_offset) + 4 * usize::from(wide_disk) {
            return Err("Invalid ZIP64 extra".into());
        }
        payload.extend_from_slice(&data[..sizes]);
        if wide_offset {
            offset = u64at(data, sizes);
        }
        if wide_disk {
            disk = u32at(data, data.len() - 4);
        }
        extra.drain(range);
    } else if let Some(range) = wide {
        extra.drain(range);
    }
    let local = absolute(starts, disk, offset)?;
    if local >= start {
        return Err("Invalid local ZIP header".into());
    }
    header[34..36].fill(0);
    header[42..46].copy_from_slice(&u32::try_from(local).unwrap_or(u32::MAX).to_le_bytes());
    if local >= u32::MAX as u64 {
        payload.extend(local.to_le_bytes());
        if u16at(header, 6) < 45 {
            header[6..8].copy_from_slice(&45u16.to_le_bytes());
        }
    }
    if !payload.is_empty() {
        extra.extend([1, 0, payload.len() as u8, 0]);
        extra.extend(payload);
    }
    header[30..32].copy_from_slice(&u16::try_from(extra.len())?.to_le_bytes());
    Ok(())
}

fn normalize(f: &mut fs::File, starts: &[u64], parent: &Path) -> Result<()> {
    let n = f.metadata()?.len();
    let mut tail = vec![0; n.min(65577) as usize];
    f.seek(SeekFrom::End(-(tail.len() as i64)))?;
    f.read_exact(&mut tail)?;
    let i = (0..tail.len().saturating_sub(21))
        .rev()
        .find(|&i| &tail[i..i + 4] == b"PK\x05\x06" && i + 22 + u16at(&tail, i + 20) == tail.len())
        .ok_or("Invalid ZIP directory")?;
    let end = n - (tail.len() - i) as u64;
    let (prefix, e) = tail.split_at_mut(i);
    let locator = prefix
        .last_chunk::<20>()
        .filter(|v| &v[..4] == b"PK\x06\x07");
    let (count, start, size, stop) = if let Some(loc) = locator {
        if u32at(loc, 16) != starts.len() as u64 {
            return Err("Missing ZIP64 volume".into());
        }
        let pos = absolute(starts, u32at(loc, 4), u64at(loc, 8))?;
        let mut z = [0; 56];
        f.seek(SeekFrom::Start(pos))?;
        f.read_exact(&mut z)?;
        let length = u64at(&z, 4);
        if &z[..4] != b"PK\x06\x06"
            || length < 44
            || pos.checked_add(length).and_then(|n| n.checked_add(32)) != Some(end)
            || u32at(&z, 16) != u32at(loc, 4)
        {
            return Err("Invalid ZIP64 directory".into());
        }
        // V1 extensions are tagged with a 16-bit ID and 32-bit size. Walk
        // without allocating payloads. The rebuilt directory has new offsets.
        let mut left = length - 44;
        if left > 0 && u16at(&z, 14) >= 62 {
            return Err(
                "Encrypted or compressed ZIP directory requires the original archiver".into(),
            );
        }
        let mut fields = 0;
        while left > 0 {
            if left < 6 || fields >= 65536 {
                return Err("Invalid ZIP64 extension".into());
            }
            let mut tag = [0; 6];
            f.read_exact(&mut tag)?;
            let bytes = u32at(&tag, 2);
            left = left
                .checked_sub(6 + bytes)
                .ok_or("Invalid ZIP64 extension")?;
            f.seek(SeekFrom::Current(bytes as i64))?;
            fields += 1;
        }
        (
            u64at(&z, 32),
            absolute(starts, u32at(&z, 20), u64at(&z, 48))?,
            u64at(&z, 40),
            pos,
        )
    } else {
        if u16at(e, 4) + 1 != starts.len() {
            return Err("Missing ZIP volume".into());
        }
        (
            u16at(e, 10) as u64,
            absolute(starts, u16at(e, 6) as u64, u32at(e, 16))?,
            u32at(e, 12),
            end,
        )
    };
    if start.checked_add(size) != Some(stop) || count > explorer_limits().max_entries {
        return Err("Invalid ZIP directory size".into());
    }
    let mut cd = tempfile::tempfile_in(parent)?;
    f.seek(SeekFrom::Start(start))?;
    for _ in 0..count {
        let mut h = [0; 46];
        f.read_exact(&mut h)?;
        if &h[..4] != b"PK\x01\x02" {
            return Err("Invalid ZIP entry".into());
        }
        let mut name = vec![0; u16at(&h, 28)];
        let mut extra = vec![0; u16at(&h, 30)];
        let mut comment = vec![0; u16at(&h, 32)];
        f.read_exact(&mut name)?;
        f.read_exact(&mut extra)?;
        f.read_exact(&mut comment)?;
        relocate(&mut h, &mut extra, starts, start)?;
        for data in [&h[..], &name, &extra, &comment] {
            cd.write_all(data)?;
        }
    }
    if f.stream_position()? != stop {
        return Err("Invalid directory length".into());
    }
    let len = cd.stream_position()?;
    cd.rewind()?;
    f.seek(SeekFrom::Start(start))?;
    io::copy(&mut cd, f)?;
    e[4..8].fill(0);
    for index in [8, 10] {
        e[index..index + 2]
            .copy_from_slice(&u16::try_from(count).unwrap_or(u16::MAX).to_le_bytes());
    }
    e[12..16].copy_from_slice(&u32::try_from(len).unwrap_or(u32::MAX).to_le_bytes());
    e[16..20].copy_from_slice(&u32::try_from(start).unwrap_or(u32::MAX).to_le_bytes());
    if locator.is_some() || count >= 65535 || len.max(start) >= u32::MAX as u64 {
        let pos = f.stream_position()?;
        f.write_all(b"PK\x06\x06")?;
        f.write_all(&44u64.to_le_bytes())?;
        f.write_all(&[45, 0, 45, 0])?;
        for value in [0, count, count, len, start] {
            f.write_all(&value.to_le_bytes())?;
        }
        f.write_all(b"PK\x06\x07\0\0\0\0")?;
        f.write_all(&pos.to_le_bytes())?;
        f.write_all(&1u32.to_le_bytes())?;
    }
    f.write_all(e)?;
    let end = f.stream_position()?;
    f.set_len(end)?;
    Ok(())
}

pub(super) fn combine(root: &Path, first: &Path, dest: &Path, password: &str) -> Result<()> {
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
        normalize(temp.as_file_mut(), &starts, parent)?;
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
            let mut entry = zip.by_index_decrypt(i, password.as_bytes())?;
            limits.reserve_entry(entry.size())?;
            let n = entry.size();
            if io::copy(&mut (&mut entry).take(n.saturating_add(1)), &mut io::sink())? != n {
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
        .with_max_header_count(explorer_limits().max_entries)
        .with_max_header_bytes(64 * 1024 * 1024)
        .with_max_total_output_bytes(explorer_limits().max_total_bytes);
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
        combine(&root, &part, &p.join("joined.zip"), "").unwrap();
    }
    #[test]
    fn encrypted_zip64_split_requires_password() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path();
        let state = tempfile::tempdir().unwrap();
        let root = state.path();
        let source = p.join("file");
        fs::write(&source, b"test-data").unwrap();
        let zip = p.join("a.zip");
        run(root, &[source], &zip, "secret", true).unwrap();
        let bytes = fs::read(&zip).unwrap();
        let end = bytes.len() - 22;
        let offset = u32at(&bytes, end + 16) as usize;
        let part = p.join("a.z01");
        fs::write(&part, &bytes[..offset]).unwrap();
        let mut last = bytes[offset..end].to_vec();
        let size = last.len() as u64;
        last.extend(b"PK\x06\x06");
        last.extend(53u64.to_le_bytes());
        last.extend([45, 0, 45, 0]);
        for v in [1u32, 1] {
            last.extend(v.to_le_bytes());
        }
        for v in [1, 1, size, 0] {
            last.extend(v.to_le_bytes());
        }
        last.extend([0xfa, 0xfe, 3, 0, 0, 0, 1, 2, 3]);
        last.extend(b"PK\x06\x07");
        last.extend(1u32.to_le_bytes());
        last.extend(size.to_le_bytes());
        last.extend(2u32.to_le_bytes());
        last.extend(b"PK\x05\x06");
        last.extend([255; 16]);
        last.extend([0; 2]);
        fs::write(&zip, last).unwrap();
        let out = p.join("out.zip");
        assert!(combine(root, &part, &out, "wrong").is_err());
        assert!(!out.exists());
        let valid = fs::read(&zip).unwrap();
        let mut broken = valid.clone();
        broken[size as usize + 58] = 4;
        fs::write(&zip, broken).unwrap();
        assert!(combine(root, &part, &out, "secret").is_err());
        assert!(!out.exists());
        fs::write(&zip, valid).unwrap();
        combine(root, &part, &out, "secret").unwrap();
        let dest = p.join("extracted");
        run(root, &[out], &dest, "secret", false).unwrap();
        assert_eq!(fs::read(dest.join("file")).unwrap(), b"test-data");
    }
    #[test]
    fn promoted_offset_keeps_other_extra_fields() {
        let mut h = [0; 46];
        h[34] = 1;
        h[42] = 4;
        let mut extra = vec![2, 0, 1, 0, 99];
        relocate(&mut h, &mut extra, &[0, 1 << 32], (1 << 32) + 100).unwrap();
        assert_eq!(u32at(&h, 42), u32::MAX as u64);
        assert_eq!(u64at(&extra, 9), (1 << 32) + 4);
        assert_eq!(extra[..5], [2, 0, 1, 0, 99]);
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
        combine(&root, &parts.join("example.bin.001"), &target, "").unwrap();
        assert_eq!(fs::read(target).unwrap(), b"abcdefg");
        fs::remove_file(parts.join("example.bin.002")).unwrap();
        assert!(paths(&root, &parts.join("example.bin.001")).is_err());
        assert!(paths(&root, &dir.join("x.part2.rar")).is_err());
    }
}
