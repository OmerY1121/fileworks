//! Detached signature over the final binary, including the bundled Tauri frontend.
use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};
use std::{fs, io::Read, sync::OnceLock};

const DOMAIN: &[u8] = b"FileWorks executable v1\0";
const INVALID: &str = "Invalid FileWorks executable signature";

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

fn verify_binary(input: impl Read, sig: &str, key: &str) -> Result<(), &'static str> {
    let mut hasher = Sha256::new();
    std::io::copy(&mut input.take(u64::MAX), &mut hasher).map_err(|_| INVALID)?;
    let payload = [DOMAIN, &hasher.finalize()[..]].concat();
    VerifyingKey::from_bytes(&decode(key)?)
        .map_err(|_| INVALID)?
        .verify_strict(&payload, &Signature::from_bytes(&decode(sig.trim())?))
        .map_err(|_| INVALID)
}

pub fn check() -> Result<(), &'static str> {
    static RESULT: OnceLock<Result<(), &'static str>> = OnceLock::new();
    *RESULT.get_or_init(|| {
        let Some(key) = option_env!("FILEWORKS_INTEGRITY_PUBLIC_KEY") else {
            return Ok(());
        };
        let exe = std::env::current_exe().map_err(|_| INVALID)?;
        let mut name = exe.as_os_str().to_owned();
        name.push(".fw.sig");
        let mut sig = String::new();
        fs::File::open(name)
            .map_err(|_| INVALID)?
            .take(132)
            .read_to_string(&mut sig)
            .map_err(|_| INVALID)?;
        if sig.len() > 130 {
            return Err(INVALID);
        }
        verify_binary(fs::File::open(exe).map_err(|_| INVALID)?, &sig, key)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    #[test]
    fn changed_executable_or_sidecar_fails() {
        let key = SigningKey::from_bytes(&[8; 32]);
        let payload = [DOMAIN, &Sha256::digest(b"app")[..]].concat();
        let hex = |b: &[u8]| {
            b.iter()
                .map(|v| format!("{v:02x}"))
                .collect::<Vec<_>>()
                .concat()
        };
        let sig = hex(&key.sign(&payload).to_bytes());
        let pk = hex(key.verifying_key().as_bytes());
        assert!(verify_binary(&b"app"[..], &sig, &pk).is_ok());
        assert!(verify_binary(&b"app!"[..], &sig, &pk).is_err());
        assert!(verify_binary(&b"app"[..], "bad", &pk).is_err());
    }
}
