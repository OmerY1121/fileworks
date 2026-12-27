// Account-free evaluation. No perpetual entitlement is embedded in a beta binary.
use super::*;
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const DAY: u64 = 86400;
const LENGTH: u64 = 60 * DAY;
const OFFLINE: u64 = 14 * DAY;
const PUBLIC: Option<&str> = option_env!("FILEWORKS_BETA_PUBLIC_KEY");

pub fn end() -> Option<u64> {
    if !cfg!(feature = "free-beta") {
        return None;
    }
    let start = option_env!("FILEWORKS_BETA_START")?.parse::<u64>().ok()?;
    start.checked_add(LENGTH)
}

pub(super) fn now() -> Option<u64> {
    static ANCHOR: OnceLock<(u64, Instant)> = OnceLock::new();
    let clock = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    let (base, at) = ANCHOR.get_or_init(|| (clock, Instant::now()));
    Some(clock.max(base.saturating_add(at.elapsed().as_secs())))
}

#[derive(Debug)]
struct Lease {
    issued: u64,
    until: u64,
}

fn verify_lease(
    text: &str,
    device: &str,
    key: &str,
    end: u64,
    time: u64,
) -> Result<Lease, &'static str> {
    if text.len() > LIMIT {
        return Err(INVALID);
    }
    let (body, sig) = text.rsplit_once('|').ok_or(INVALID)?;
    VerifyingKey::from_bytes(&decode(key)?)
        .map_err(|_| INVALID)?
        .verify_strict(body.as_bytes(), &Signature::from_bytes(&decode(sig)?))
        .map_err(|_| INVALID)?;
    let mut parts = body.split('|');
    if parts.next() != Some("FileWorks/beta/v1") || parts.next() != Some(device) {
        return Err(INVALID);
    }
    let mut number = || {
        parts
            .next()
            .ok_or(INVALID)?
            .parse::<u64>()
            .map_err(|_| INVALID)
    };
    let start = number()?;
    let issued = number()?;
    let until = number()?;
    if parts.next().is_some()
        || start.checked_add(LENGTH) != Some(end)
        || issued < start
        || issued >= until
        || until > end
        || until - issued > OFFLINE
        || time < start
        || time >= until
        || time.saturating_add(300) < issued
    {
        return Err(INVALID);
    }
    Ok(Lease { issued, until })
}

// A best-effort local high-water mark survives application restarts. The
// issuer can restore access after the user corrects an accidentally fast clock.
pub(super) fn clock_ok(marker: &std::path::Path, time: u64) -> bool {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let Ok(_guard) = LOCK.lock() else {
        return false;
    };
    let last = match fs::File::open(marker) {
        Ok(file) => {
            let mut value = String::new();
            if file.take(21).read_to_string(&mut value).is_err() {
                return false;
            }
            let Ok(last) = value.parse::<u64>() else {
                return false;
            };
            last
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
        Err(_) => return false,
    };
    if time.saturating_add(300) < last {
        return false;
    }
    time <= last.saturating_add(300)
        || marker
            .parent()
            .is_some_and(|dir| persist_token(dir, marker, &time.to_string()).is_ok())
}

fn cached(end: u64, time: u64) -> Option<Lease> {
    if time < end - LENGTH {
        return None;
    }
    let path = path().ok()?.with_file_name("beta.v1");
    let file = fs::File::open(&path).ok()?;
    let marker = path.with_file_name(format!("beta-clock-{end}"));
    if !marker.is_file()
        || !clock_ok(
            &marker,
            if time >= end {
                end.saturating_add(301)
            } else {
                time
            },
        )
        || time >= end
    {
        return None;
    }
    integrity::check().ok()?;
    let mut token = String::new();
    file.take(LIMIT as u64 + 1)
        .read_to_string(&mut token)
        .ok()?;
    verify_lease(&token, &device().ok()?, PUBLIC?, end, time).ok()
}

pub fn until() -> Option<u64> {
    cached(end()?, now()?).map(|lease| lease.until)
}

pub(super) fn refresh(force: bool) -> Result<(), &'static str> {
    let Some(end) = end() else {
        return Ok(());
    };
    let time = now().ok_or("clock")?;
    if time >= end || time < end - LENGTH {
        return Ok(());
    }
    let old = cached(end, time);
    if !force
        && old
            .as_ref()
            .is_some_and(|l| time < l.issued + DAY || l.until == end)
    {
        return Ok(());
    }
    let id = device()?;
    let response = online::post("beta", serde_json::json!({"device":id,"start":end-LENGTH}))?;
    let result: serde_json::Value = serde_json::from_str(&response).map_err(|_| INVALID)?;
    let token = result["receipt"].as_str().ok_or(INVALID)?;
    let time = now().ok_or("clock")?;
    let lease = verify_lease(token, &id, PUBLIC.ok_or("setup")?, end, time)?;
    // A delayed response must not reset the persisted clock after a rollback.
    if time.abs_diff(lease.issued) > 300 {
        return Err("clock");
    }
    if old.is_some_and(|l| l.issued > lease.issued) {
        return Err(INVALID);
    }
    let file = path()?.with_file_name("beta.v1");
    let dir = file.parent().ok_or(STORAGE)?;
    fs::create_dir_all(dir).map_err(|_| STORAGE)?;
    persist_token(dir, &file, token)?;
    persist_token(
        dir,
        &dir.join(format!("beta-clock-{end}")),
        &time.to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    #[test]
    fn detects_clock_rollback_after_restart() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("clock");
        assert!(clock_ok(&marker, 1000));
        assert!(clock_ok(&marker, 2000));
        assert!(!clock_ok(&marker, 1000));
        assert!(clock_ok(&marker, 1950));
    }

    #[test]
    fn signed_lease_requires_exact_device_campaign_and_deadline() {
        let key = SigningKey::from_bytes(&[54; 32]);
        let hex = |b: &[u8]| {
            b.iter()
                .map(|v| format!("{v:02x}"))
                .collect::<Vec<_>>()
                .join("")
        };
        let public = hex(key.verifying_key().as_bytes());
        let start = 1800000000;
        let end = start + LENGTH;
        // Shared known answer with the Python WSGI issuer.
        let python = "FileWorks/beta/v1|aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa|1800000000|1800000000|1801209600|77009287db6dc194b3d56114217e59cf3365fc8f48a8008ee309e6e2eb3c5d48be3d5641627a32cb4920e33a8ac86ad58a32201b08d3ba99f4257f7520facf0c";
        assert!(verify_lease(python, &"a".repeat(64), &public, end, start).is_ok());
        let sign = |issued: u64, until: u64| {
            let body = format!("FileWorks/beta/v1|device|{start}|{issued}|{until}");
            format!("{body}|{}", hex(&key.sign(body.as_bytes()).to_bytes()))
        };
        let token = sign(start, start + OFFLINE);
        assert!(verify_lease(&token, "device", &public, end, start).is_ok());
        for (id, limit, clock) in [
            ("other", end, start),
            ("device", end + 1, start),
            ("device", end, start + OFFLINE),
            ("device", end, start - 1),
        ] {
            assert!(verify_lease(&token, id, &public, limit, clock).is_err());
        }
        for bad in [
            sign(start, start + OFFLINE + 1),
            sign(end - 100, end + 1),
            sign(start + 301, start + 500),
            token.replace("device", "other"),
        ] {
            assert!(verify_lease(&bad, "device", &public, end, start).is_err());
        }
        let last = sign(end - 10, end);
        assert!(verify_lease(&last, "device", &public, end, end - 1).is_ok());
        assert!(verify_lease(&last, "device", &public, end, end).is_err());
    }
}
