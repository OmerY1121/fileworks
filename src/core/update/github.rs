//! Public GitHub Releases only. Neither renderer URLs nor repository credentials are accepted.
use super::{MAX_MANIFEST, VerifiedUpdate, invalid};
use semver::Version;
use serde::Deserialize;
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    prerelease: bool,
    draft: bool,
    body: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
}

pub struct Candidate {
    pub verified: VerifiedUpdate,
    pub notes: String,
    url: String,
}

#[cfg(windows)]
pub(crate) fn curl() -> io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut path = [0u16; 512];
    // SAFETY: length is the writable buffer capacity in UTF-16 units.
    let len = unsafe { GetSystemDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
    if len == 0 || len >= path.len() {
        return Err(invalid("Cannot locate Windows system directory"));
    }
    Ok(PathBuf::from(std::ffi::OsString::from_wide(&path[..len])).join("curl.exe"))
}

#[cfg(not(windows))]
pub(crate) fn curl() -> io::Result<PathBuf> {
    Ok(PathBuf::from("/usr/bin/curl"))
}

fn receive(
    mut input: impl Read,
    mut out: impl Write,
    limit: u64,
    mut progress: impl FnMut(u64),
) -> io::Result<()> {
    let mut buffer = [0; 65536];
    let mut total = 0;
    let mut last = 0;
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > limit {
            return Err(invalid("Update exceeds size limit"));
        }
        out.write_all(&buffer[..n])?;
        if total - last >= 512 * 1024 || total == limit {
            progress(total);
            last = total;
        }
    }
    Ok(())
}

fn fetch(url: &str, output: impl Write, limit: u64, progress: impl FnMut(u64)) -> io::Result<()> {
    let mut command = Command::new(curl()?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command
        .args([
            "-q",
            "--fail",
            "--silent",
            "--location",
            "--max-redirs",
            "4",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--connect-timeout",
            "10",
            "--max-time",
            if limit > 4 * 1024 * 1024 { "600" } else { "45" },
            "--user-agent",
            "Fileonaut-Updater",
            "--url",
            url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let result = receive(
        child.stdout.take().expect("piped output"),
        output,
        limit,
        progress,
    );
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    result?;
    if !status.success() {
        return Err(invalid(
            "GitHub download failed. Check the network and public release assets.",
        ));
    }
    Ok(())
}

fn metadata(url: &str, limit: u64) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    fetch(url, &mut out, limit, |_| {})?;
    Ok(out)
}

fn repository(repo: &str) -> io::Result<()> {
    if repo.split('/').count() != 2
        || repo.split('/').any(|p| {
            p.is_empty()
                || p.starts_with('.')
                || !p
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        })
    {
        return Err(invalid("Configure a public GitHub release repository"));
    }
    Ok(())
}

fn select(
    releases: Vec<Release>,
    channel: &str,
    current: &str,
) -> io::Result<Option<(Version, Release)>> {
    if !matches!(channel, "stable" | "beta") {
        return Err(invalid("Unknown channel"));
    }
    let old = Version::parse(current).map_err(io::Error::other)?;
    Ok(releases
        .into_iter()
        .filter_map(|r| {
            let version = Version::parse(r.tag_name.strip_prefix('v')?).ok()?;
            if r.draft
                || r.prerelease != (channel == "beta")
                || !version.build.is_empty()
                || !version.cmp_precedence(&old).is_gt()
                || (channel == "stable" && !version.pre.is_empty())
                || !r
                    .assets
                    .iter()
                    .any(|a| a.name == "Fileonaut-update.json" && a.size <= MAX_MANIFEST)
            {
                return None;
            }
            Some((version, r))
        })
        .max_by(|a, b| a.0.cmp_precedence(&b.0)))
}

pub fn check(channel: &str) -> io::Result<Option<Candidate>> {
    let repo = option_env!("FILEWORKS_UPDATE_REPO").unwrap_or_default();
    repository(repo)?;
    let keys: Vec<_> = option_env!("FILEWORKS_UPDATE_PUBLIC_KEYS")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .collect();
    if keys.is_empty() || !matches!(channel, "stable" | "beta") {
        return Err(invalid("Update trust or channel missing"));
    }
    let list = metadata(
        &format!("https://api.github.com/repos/{repo}/releases?per_page=50"),
        4 * 1024 * 1024,
    )?;
    let Some((version, release)) = select(serde_json::from_slice(&list)?, channel, crate::VERSION)?
    else {
        return Ok(None);
    };
    let base = format!("https://github.com/{repo}/releases/download/v{version}");
    let document = metadata(&format!("{base}/Fileonaut-update.json"), MAX_MANIFEST)?;
    let verified = VerifiedUpdate::parse(
        &document,
        &keys,
        crate::VERSION,
        channel,
        "windows-x86_64-nsis",
    )?;
    if verified.manifest().version != version.to_string()
        || !release
            .assets
            .iter()
            .any(|a| a.name == "Fileonaut-setup.exe" && a.size == verified.manifest().bytes)
    {
        return Err(invalid("Release and signed manifest disagree"));
    }
    Ok(Some(Candidate {
        verified,
        notes: release
            .body
            .unwrap_or_default()
            .chars()
            .take(4000)
            .collect(),
        url: format!("{base}/Fileonaut-setup.exe"),
    }))
}

impl Candidate {
    pub fn download(&self, directory: &Path, progress: impl FnMut(u64)) -> io::Result<PathBuf> {
        let expected = self.verified.manifest().bytes;
        let mut temp = tempfile::NamedTempFile::new_in(directory)?;
        fetch(&self.url, &mut temp, expected, progress)?;
        temp.as_file().sync_all()?;
        if temp.as_file().metadata()?.len() != expected {
            return Err(invalid("Incomplete update"));
        }
        temp.rewind()?;
        self.verified.verify_stream(&mut temp)?;
        let file = directory.join("Fileonaut-update.exe");
        temp.persist_noclobber(&file).map_err(|e| e.error)?;
        Ok(file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn release(tag: &str, beta: bool) -> Release {
        Release {
            tag_name: tag.into(),
            prerelease: beta,
            draft: false,
            body: None,
            assets: vec![Asset {
                name: "Fileonaut-update.json".into(),
                size: 200,
            }],
        }
    }
    #[test]
    fn filters_channel_and_orders_versions() {
        let mut draft = release("v10.0.0", false);
        draft.draft = true;
        let stable = select(
            vec![
                draft,
                release("v2.0.0", true),
                release("v1.9.0", false),
                release("v1.10.0", false),
                release("v2.0.0-beta.1", false),
            ],
            "stable",
            "1.8.0",
        )
        .unwrap()
        .unwrap();
        assert_eq!(stable.0.to_string(), "1.10.0");
        assert!(
            select(vec![release("v1.0.0", true)], "beta", "1.0.0")
                .unwrap()
                .is_none()
        );
        assert!(
            select(vec![release("v1.1.0", true)], "beta", "1.0.0")
                .unwrap()
                .is_some()
        );
        assert!(select(vec![], "other", "1.0.0").is_err());
    }
    #[test]
    fn direct_upgrade_from_last_public_beta_to_first_stable() {
        let releases = || vec![release("v1.0.0", false), release("v0.10.4", true)];
        let (version, _) = select(releases(), "stable", "0.10.4").unwrap().unwrap();
        assert_eq!(version.to_string(), "1.0.0");
        assert!(select(releases(), "beta", "0.10.4").unwrap().is_none());
        assert!(select(releases(), "stable", "1.0.0").unwrap().is_none());
    }
    #[test]
    fn no_arbitrary_url_or_tag() {
        for bad in ["", "owner/..", "a/b/c", "a/b?x", "https://evil", "a/b#x"] {
            assert!(repository(bad).is_err());
        }
        assert!(repository("owner/fileworks-releases").is_ok());
        assert!(
            select(vec![release("v2.0.0/../../x", false)], "stable", "1.0.0")
                .unwrap()
                .is_none()
        );
    }
    #[test]
    fn bounded_download_progress() {
        let mut out = Vec::new();
        let mut done = 0;
        receive(&b"abc"[..], &mut out, 3, |v| done = v).unwrap();
        assert_eq!((out, done), (b"abc".to_vec(), 3));
        assert!(receive(&b"abcd"[..], io::sink(), 3, |_| {}).is_err());
    }
}
