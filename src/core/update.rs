//! Signed offline updates for the Windows current-user installer.
pub mod github;
use super::archive::write_new_file_checked;
use super::hashing::{HashAlgorithm, hash_snapshot, open_checked, verify_checked};
use super::operations::validate_parent;
use super::signed_metadata::{decode_hex, verify};
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};

const DOMAIN: &[u8] = b"FileWorks update manifest v1\0";
const MAX_MANIFEST: u64 = 16 * 1024;
const MAX_INSTALLER: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateManifest {
    pub schema: u32,
    pub product: String,
    pub version: String,
    pub channel: String,
    pub target: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignedUpdate {
    manifest: UpdateManifest,
    signature: String,
}

#[derive(Debug)]
pub struct VerifiedUpdate(UpdateManifest);

fn invalid(text: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, text)
}

impl VerifiedUpdate {
    pub fn read(
        path: &Path,
        trusted_keys: &[&str],
        current_version: &str,
        channel: &str,
        target: &str,
    ) -> io::Result<Self> {
        validate_parent(
            path.parent()
                .ok_or_else(|| invalid("Missing update manifest parent"))?,
        )?;
        let (mut file, metadata) = open_checked(path)?;
        if metadata.len() > MAX_MANIFEST {
            return Err(invalid("Update manifest exceeds size limit"));
        }
        let mut document = Vec::new();
        (&mut file)
            .take(MAX_MANIFEST + 1)
            .read_to_end(&mut document)?;
        verify_checked(path, &file, &metadata)?;
        Self::parse(&document, trusted_keys, current_version, channel, target)
    }

    pub fn parse(
        document: &[u8],
        trusted_keys: &[&str],
        current_version: &str,
        channel: &str,
        target: &str,
    ) -> io::Result<Self> {
        if document.len() as u64 > MAX_MANIFEST || trusted_keys.is_empty() {
            return Err(invalid(
                "Update trust is not configured or manifest is oversized",
            ));
        }
        let SignedUpdate {
            manifest,
            signature,
        } = serde_json::from_slice(document)?;
        let canonical = serde_json::to_vec(&manifest)?;
        if !trusted_keys
            .iter()
            .any(|key| verify(DOMAIN, &canonical, &signature, key).is_ok())
        {
            return Err(invalid("Update signature is invalid or untrusted"));
        }
        let version = semver::Version::parse(&manifest.version).map_err(io::Error::other)?;
        let current = semver::Version::parse(current_version).map_err(io::Error::other)?;
        if manifest.schema != 1
            || manifest.product != "com.fileworks.desktop"
            || manifest.channel != channel
            || !matches!(channel, "beta" | "stable")
            || manifest.target != target
            || target != "windows-x86_64-nsis"
            || version.cmp_precedence(&current).is_le()
            || (channel == "stable" && !version.pre.is_empty())
            || !(1..=MAX_INSTALLER).contains(&manifest.bytes)
        {
            return Err(invalid(
                "Update is incompatible, oversized, or is not newer",
            ));
        }
        decode_hex::<32>(&manifest.sha256)?;
        Ok(Self(manifest))
    }

    pub fn manifest(&self) -> &UpdateManifest {
        &self.0
    }

    /// Stage a copy at a new path. Verification failure preserves the selected installer.
    pub fn stage(&self, source: &Path, destination: &Path) -> io::Result<PathBuf> {
        validate_parent(
            source
                .parent()
                .ok_or_else(|| invalid("Missing installer parent"))?,
        )?;
        let (mut input, metadata) = open_checked(source)?;
        if metadata.len() != self.0.bytes {
            return Err(invalid("Installer size does not match the signed manifest"));
        }
        let (path, (), _) = write_new_file_checked(
            destination,
            |file, _| {
                let copied = io::copy(&mut (&mut input).take(self.0.bytes + 1), file)?;
                if copied != self.0.bytes {
                    return Err(invalid("Installer size changed during staging"));
                }
                verify_checked(source, &input, &metadata)?;
                file.flush()?;
                file.rewind()?;
                self.verify_stream(file)
            },
            |_| Ok(()),
        )?;
        Ok(path)
    }

    pub fn verify_stream(&self, input: impl Read) -> io::Result<()> {
        if hash_snapshot(input, self.0.bytes, HashAlgorithm::Sha256)? != self.0.sha256 {
            return Err(invalid("Installer hash does not match the signed manifest"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    fn sign(manifest: &UpdateManifest, seed: u8) -> (Vec<u8>, String) {
        let key = SigningKey::from_bytes(&[seed; 32]);
        let message = [DOMAIN, &serde_json::to_vec(manifest).unwrap()].concat();
        let signed = serde_json::json!({
            "manifest": manifest,
            "signature": hex(&key.sign(&message).to_bytes()),
        });
        (
            serde_json::to_vec(&signed).unwrap(),
            hex(&key.verifying_key().to_bytes()),
        )
    }

    fn manifest() -> UpdateManifest {
        UpdateManifest {
            schema: 1,
            product: "com.fileworks.desktop".into(),
            version: "0.9.1".into(),
            channel: "beta".into(),
            target: "windows-x86_64-nsis".into(),
            bytes: 3,
            sha256: super::super::hashing::hash_reader(&b"abc"[..], HashAlgorithm::Sha256).unwrap(),
        }
    }

    #[test]
    fn accepts_rotated_keys_and_rejects_untrusted_or_tampered_metadata() {
        let manifest = manifest();
        let (_, previous) = sign(&manifest, 1);
        let (document, current) = sign(&manifest, 2);
        let parse = |document: &[u8], keys: &[&str]| {
            VerifiedUpdate::parse(document, keys, "0.9.0", "beta", "windows-x86_64-nsis")
        };
        assert!(parse(&document, &[&previous, &current]).is_ok());
        assert!(parse(&document, &[&previous]).is_err());
        let mut tampered: serde_json::Value = serde_json::from_slice(&document).unwrap();
        tampered["manifest"]["version"] = "0.9.2".into();
        assert!(parse(&serde_json::to_vec(&tampered).unwrap(), &[&current]).is_err());
        assert!(parse(b"{", &[&current]).is_err());
    }

    #[test]
    fn first_stable_manifest_requires_stable_channel_and_older_client() {
        let stable = UpdateManifest {
            version: "1.0.0".into(),
            channel: "stable".into(),
            ..manifest()
        };
        let (document, key) = sign(&stable, 1);
        let parse = |current, channel| {
            VerifiedUpdate::parse(&document, &[&key], current, channel, "windows-x86_64-nsis")
        };
        assert!(parse("0.10.4", "stable").is_ok());
        assert!(parse("0.10.4", "beta").is_err());
        assert!(parse("1.0.0", "stable").is_err());
    }

    #[test]
    fn rejects_downgrades_wrong_channels_and_targets() {
        let (document, key) = sign(&manifest(), 1);
        for (current, channel, target) in [
            ("0.9.2", "beta", "windows-x86_64-nsis"),
            ("0.9.1+local", "beta", "windows-x86_64-nsis"),
            ("0.9.0", "stable", "windows-x86_64-nsis"),
            ("0.9.0", "beta", "windows-arm64-nsis"),
        ] {
            assert!(VerifiedUpdate::parse(&document, &[&key], current, channel, target).is_err());
        }
    }

    #[test]
    fn interrupted_or_wrong_installer_never_publishes() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let source = root.join("source.exe");
        let output = root.join("verified.exe");
        let (document, key) = sign(&manifest(), 1);
        let update =
            VerifiedUpdate::parse(&document, &[&key], "0.9.0", "beta", "windows-x86_64-nsis")
                .unwrap();
        for bytes in [b"ab".as_slice(), b"bad", b"abcd"] {
            std::fs::write(&source, bytes).unwrap();
            assert!(update.stage(&source, &output).is_err());
            assert!(!output.exists());
        }
        std::fs::write(&source, b"abc").unwrap();
        assert_eq!(update.stage(&source, &output).unwrap(), output);
        assert!(update.stage(&source, &output).is_err());
        assert_eq!(std::fs::read(output).unwrap(), b"abc");
    }
}
