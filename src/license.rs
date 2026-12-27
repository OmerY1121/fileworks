//! Paid decisions live in native code. The renderer supplies neither plan nor device.
pub mod beta;
pub mod integrity;
pub mod online;
use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::PathBuf,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Plan {
    Free,
    Personal,
    Pro,
}

#[derive(Debug, Clone, Copy)]
pub enum Feature {
    Studio,
    Batch,
    FileFlow,
    DeliveryExport,
}

impl Feature {
    fn minimum(self) -> Plan {
        match self {
            Self::Studio | Self::Batch => Plan::Personal,
            Self::FileFlow | Self::DeliveryExport => Plan::Pro,
        }
    }

    fn check(self, plan: Plan) -> Result<(), String> {
        let required = self.minimum();
        if plan < required {
            return Err(format!("FileWorks {required:?} required"));
        }
        Ok(())
    }

    pub fn require(self) -> Result<(), String> {
        integrity::check()?;
        self.check(current())
    }
}

const INVALID: &str = "Invalid or untrusted FileWorks license";
const STORAGE: &str = "License storage unavailable";
const DEVICE: &str = "Device identity unavailable";
const LIMIT: usize = 512;

fn decode<const N: usize>(s: &str) -> Result<[u8; N], &'static str> {
    if s.len() != N * 2 || !s.is_ascii() {
        return Err(INVALID);
    }
    let mut out = [0; N];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(|_| INVALID)?;
    }
    Ok(out)
}

#[cfg(windows)]
fn machine() -> Result<String, &'static str> {
    use windows_sys::{Win32::System::Registry::*, core::w};
    let mut data = [0u16; 64];
    let mut size = std::mem::size_of_val(&data) as u32;
    // SAFETY: constant NUL-terminated names and byte capacity of the writable buffer.
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Microsoft\\Cryptography"),
            w!("MachineGuid"),
            RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,
            std::ptr::null_mut(),
            data.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if rc != 0 {
        return Err(DEVICE);
    }
    String::from_utf16(&data[..data.iter().position(|&v| v == 0).ok_or(DEVICE)?])
        .map_err(|_| DEVICE)
}

#[cfg(not(windows))]
fn machine() -> Result<String, &'static str> {
    fs::read_to_string("/etc/machine-id").map_err(|_| DEVICE)
}

pub fn device() -> Result<String, &'static str> {
    let id = machine()?.trim().replace('-', "").to_ascii_lowercase();
    if decode::<16>(&id).map_err(|_| DEVICE)? == [0; 16] {
        return Err(DEVICE);
    }
    Ok(format!(
        "{:x}",
        Sha256::digest(format!("FileWorks/device/v1/{id}"))
    ))
}

fn path() -> Result<PathBuf, &'static str> {
    let root = if cfg!(windows) {
        "LOCALAPPDATA"
    } else {
        "HOME"
    };
    let dir = PathBuf::from(std::env::var_os(root).ok_or(STORAGE)?);
    if !dir.is_absolute() {
        return Err(STORAGE);
    }
    Ok(dir.join(".fileworks").join("license.v1"))
}

// Signed ASCII, strictly ordered fields. No JSON reserialization, no client key input.
#[derive(Debug)]
struct Grant<'a> {
    id: &'a str,
    revision: u64,
    plan: Plan,
    issued: Option<u64>,
}

// Evaluation policy for paid sandbox receipts. Revocation and refresh
// must still accept expired and legacy receipts as proof of identity.
const PAID_OFFLINE: u64 = 30 * 86400;

impl Grant<'_> {
    fn valid_at(&self, now: u64) -> bool {
        self.issued.is_some_and(|issued| {
            now.saturating_add(300) >= issued && now.saturating_sub(issued) < PAID_OFFLINE
        })
    }
}

fn verify<'a>(token: &'a str, device: &str, key: &str) -> Result<Grant<'a>, &'static str> {
    if token.len() > LIMIT {
        return Err(INVALID);
    }
    let (payload, sig) = token.rsplit_once('|').ok_or(INVALID)?;
    let public = VerifyingKey::from_bytes(&decode(key)?).map_err(|_| INVALID)?;
    public
        .verify_strict(payload.as_bytes(), &Signature::from_bytes(&decode(sig)?))
        .map_err(|_| INVALID)?;
    let mut fields = payload.split('|');
    let dated = match fields.next() {
        Some("FileWorks/v2") => true,
        Some("FileWorks/v1") => false,
        _ => return Err(INVALID),
    };
    let id = fields.next().ok_or(INVALID)?;
    decode::<16>(id)?;
    if fields.next() != Some(device) {
        return Err("License belongs to another device");
    }
    let revision = fields
        .next()
        .ok_or(INVALID)?
        .parse::<u64>()
        .map_err(|_| INVALID)?;
    let plan = match fields.next() {
        Some("personal") => Plan::Personal,
        Some("pro") => Plan::Pro,
        Some("revoked") => Plan::Free,
        _ => return Err(INVALID),
    };
    let issued = if dated {
        let value = fields.next().ok_or(INVALID)?;
        if value.len() != 10 || !value.bytes().all(|c| c.is_ascii_digit()) || value.starts_with('0')
        {
            return Err(INVALID);
        }
        Some(value.parse().map_err(|_| INVALID)?)
    } else {
        None
    };
    if revision == 0 || fields.next().is_some() {
        return Err(INVALID);
    }
    Ok(Grant {
        id,
        revision,
        plan,
        issued,
    })
}

fn read_token() -> Result<String, &'static str> {
    let file = fs::File::open(path()?).map_err(|_| STORAGE)?;
    if !file.metadata().map_err(|_| STORAGE)?.is_file() {
        return Err(STORAGE);
    }
    let mut token = String::new();
    file.take((LIMIT + 1) as u64)
        .read_to_string(&mut token)
        .map_err(|_| STORAGE)?;
    Ok(token)
}

const KEY: Option<&str> = option_env!("FILEWORKS_LICENSE_PUBLIC_KEY");

fn paid_access(grant: &Grant<'_>) -> Option<u64> {
    let now = beta::now()?;
    let marker = path()
        .ok()?
        .with_file_name(format!("paid-clock-{}", grant.id));
    (grant.plan != Plan::Free && grant.valid_at(now) && beta::clock_ok(&marker, now)).then_some(now)
}

pub fn current() -> Plan {
    if beta::until().is_some() {
        return Plan::Pro;
    }
    active_paid().map_or(Plan::Free, |(plan, _)| plan)
}

fn active_paid() -> Option<(Plan, u64)> {
    let key = KEY?;
    let token = read_token().ok()?;
    let id = device().ok()?;
    let grant = verify(&token, &id, key).ok()?;
    paid_access(&grant)?;
    history_allows(&grant, &id, key)
        .ok()?
        .is_file()
        .then_some((grant.plan, grant.issued? + PAID_OFFLINE))
}

pub fn paid_until() -> Option<u64> {
    active_paid().map(|(_, until)| until)
}

pub fn status() -> &'static str {
    if beta::until().is_some() {
        return "Beta";
    }
    match current() {
        Plan::Free => "Free",
        Plan::Personal => "Personal",
        Plan::Pro => "Pro",
    }
}

fn check_revision(old: &Grant<'_>, new: &Grant<'_>) -> Result<(), &'static str> {
    if old.id == new.id
        && (new.revision < old.revision
            || (new.revision == old.revision && (new.plan != old.plan || new.issued < old.issued)))
    {
        return Err("Stale license response");
    }
    Ok(())
}

pub fn install(token: &str) -> Result<Plan, &'static str> {
    install_checked(token, None)
}

fn install_checked(token: &str, expected: Option<&str>) -> Result<Plan, &'static str> {
    integrity::check()?;
    let key = KEY.ok_or("License authority not configured in this build")?;
    let device = device()?;
    let grant = verify(token, &device, key)?;
    let path = path()?;
    let dir = path.parent().ok_or(STORAGE)?;
    fs::create_dir_all(dir).map_err(|_| STORAGE)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("license.lock"))
        .map_err(|_| STORAGE)?;
    lock.try_lock().map_err(|_| STORAGE)?;
    let previous = read_token();
    if let Some(value) = expected
        && previous.as_deref() != Ok(value)
    {
        return Err("License changed during refresh");
    }
    if let Ok(previous) = previous
        && let Ok(old) = verify(&previous, &device, key)
    {
        check_revision(&old, &grant)?;
    }
    // Retain the last signed revision even after switching to another purchase.
    if grant.plan != Plan::Free && expected.is_some() {
        let now = beta::now().ok_or("clock")?;
        if !grant
            .issued
            .is_some_and(|issued| now.abs_diff(issued) <= 300)
        {
            return Err("clock");
        }
        persist_token(
            dir,
            &dir.join(format!("paid-clock-{}", grant.id)),
            &now.to_string(),
        )?;
    }
    if grant.plan != Plan::Free && paid_access(&grant).is_none() {
        return Err("Connect to renew this license or check the system clock");
    }
    let history = history_allows(&grant, &device, key)?;
    persist_token(dir, &history, token)?;
    persist_token(dir, &path, token)?;
    Ok(grant.plan)
}

fn history_allows(grant: &Grant<'_>, device: &str, key: &str) -> Result<PathBuf, &'static str> {
    let history = path()?.with_file_name(format!("revision-{}", grant.id));
    if history.try_exists().map_err(|_| STORAGE)? {
        let mut text = String::new();
        fs::File::open(&history)
            .map_err(|_| STORAGE)?
            .take((LIMIT + 1) as u64)
            .read_to_string(&mut text)
            .map_err(|_| STORAGE)?;
        let saved = verify(&text, device, key)?;
        if saved.id != grant.id {
            return Err(INVALID);
        }
        check_revision(&saved, grant)?;
    }
    Ok(history)
}

fn persist_token(
    dir: &std::path::Path,
    path: &std::path::Path,
    token: &str,
) -> Result<(), &'static str> {
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|_| STORAGE)?;
    tmp.write_all(token.as_bytes()).map_err(|_| STORAGE)?;
    tmp.as_file().sync_all().map_err(|_| STORAGE)?;
    tmp.persist(path).map_err(|_| STORAGE)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn signed(plan: &str) -> (String, String) {
        let secret = SigningKey::from_bytes(&[33; 32]);
        let message = format!("FileWorks/v1|{}|device|2|{plan}", "ab".repeat(16));
        let hex = |b: &[u8]| {
            b.iter()
                .map(|v| format!("{v:02x}"))
                .collect::<Vec<_>>()
                .join("")
        };
        (
            format!(
                "{message}|{}",
                hex(&secret.sign(message.as_bytes()).to_bytes())
            ),
            hex(secret.verifying_key().as_bytes()),
        )
    }

    #[test]
    fn access_matrix() {
        for feature in [
            Feature::FileFlow,
            Feature::DeliveryExport,
            Feature::Studio,
            Feature::Batch,
        ] {
            assert!(feature.check(Plan::Free).is_err());
            assert!(feature.check(Plan::Pro).is_ok());
            assert_eq!(
                feature.check(Plan::Personal).is_ok(),
                matches!(feature, Feature::Studio | Feature::Batch)
            );
        }
    }

    #[test]
    fn paid_window_requires_signed_time_and_never_extends_on_replay() {
        let (token, key) = signed("pro");
        let legacy = verify(&token, "device", &key).unwrap();
        let issued = 1800000000;
        assert!(!legacy.valid_at(issued));
        let current = Grant {
            issued: Some(issued),
            ..legacy
        };
        assert!(current.valid_at(issued + PAID_OFFLINE - 1));
        assert!(!current.valid_at(issued + PAID_OFFLINE));
        assert!(!current.valid_at(issued - 301));
        assert!(check_revision(&current, &legacy).is_err());
        assert!(check_revision(&legacy, &current).is_ok());
        assert!(
            check_revision(
                &current,
                &Grant {
                    issued: Some(issued - 1),
                    ..current
                }
            )
            .is_err()
        );
    }

    #[test]
    fn signed_device_only() {
        let (token, key) = signed("personal");
        assert_eq!(verify(&token, "device", &key).unwrap().plan, Plan::Personal);
        assert!(verify(&token, "other", &key).is_err());
        assert!(verify(&token.replace("personal", "pro"), "device", &key).is_err());
        assert!(verify(&token, "device", &"00".repeat(32)).is_err());
        assert!(verify(&signed("beta").0, "device", &key).is_err());
        assert!(verify(&"X".repeat(513), "device", &key).is_err());
        assert!(verify("garbage", "device", &key).is_err());
    }

    #[test]
    fn revoked_blocks_old_response() {
        let (token, key) = signed("revoked");
        let revoked = verify(&token, "device", &key).unwrap();
        assert_eq!(revoked.plan, Plan::Free);
        assert!(check_revision(&revoked, &revoked).is_ok());
        for revision in [1, 2] {
            assert!(
                check_revision(
                    &revoked,
                    &Grant {
                        id: revoked.id,
                        revision,
                        plan: Plan::Pro,
                        issued: None,
                    }
                )
                .is_err()
            );
        }
    }
}

#[cfg(all(test, feature = "free-beta"))]
#[test]
fn beta_build_alone_cannot_grant_access() {
    if KEY.is_none() && beta::end().is_none() {
        assert_eq!(status(), "Free");
        assert!(Feature::FileFlow.require().is_err());
        assert!(Feature::DeliveryExport.require().is_err());
        assert!(Feature::Studio.require().is_err());
        assert!(Feature::Batch.require().is_err());
    }
}
