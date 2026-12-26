use super::contract::{MAX_ENTRIES, invalid, register_output, validate_path};
use super::{DeliveryReview, MAX_FILE_BYTES, MAX_TOTAL_BYTES};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io;

pub(super) const MAX_METADATA_BYTES: u64 = 4 * 1024 * 1024;
const RECEIPT_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReceiptFile {
    pub path: String,
    pub bytes: u64,
    pub blake3: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeliveryReceipt {
    version: u32,
    contract_blake3: String,
    files: Vec<ReceiptFile>,
}

impl DeliveryReceipt {
    pub(super) fn from_review(review: &DeliveryReview) -> io::Result<Self> {
        let mut files: Vec<_> = review
            .manifest()
            .iter()
            .map(|item| ReceiptFile {
                path: item.output.clone(),
                bytes: item.bytes,
                blake3: item.blake3.clone(),
            })
            .collect();
        files.sort_unstable_by(|first, second| first.path.cmp(&second.path));
        let receipt = Self {
            version: RECEIPT_VERSION,
            contract_blake3: blake3::hash(&review.contract().to_json()?)
                .to_hex()
                .to_string(),
            files,
        };
        receipt.validate()?;
        Ok(receipt)
    }

    pub fn files(&self) -> &[ReceiptFile] {
        &self.files
    }

    pub fn contract_blake3(&self) -> &str {
        &self.contract_blake3
    }

    /// Compare this ID with one received over a trusted channel to detect a
    /// replacement of both the payload and embedded receipt.
    pub fn id(&self) -> io::Result<String> {
        Ok(blake3::hash(&self.to_json()?).to_hex().to_string())
    }

    /// Validate a detached Ed25519 signature using a sender key obtained independently.
    pub fn verify_sender_signature(
        &self,
        trusted_public_key: &str,
        signature: &str,
    ) -> io::Result<()> {
        crate::core::signed_metadata::verify(
            b"FileWorks delivery receipt v1\0",
            &self.to_json()?,
            signature,
            trusted_public_key,
        )
    }

    pub fn from_json(bytes: &[u8]) -> io::Result<Self> {
        let receipt: Self = decode(bytes)?;
        receipt.validate()?;
        Ok(receipt)
    }

    pub fn to_json(&self) -> io::Result<Vec<u8>> {
        self.validate()?;
        encode(self)
    }

    pub(super) fn validate(&self) -> io::Result<()> {
        if self.version != RECEIPT_VERSION || !valid_digest(&self.contract_blake3) {
            return Err(invalid("Unsupported or invalid delivery receipt"));
        }
        if self.files.is_empty() || self.files.len() > MAX_ENTRIES {
            return Err(invalid("Invalid receipt entry count"));
        }

        let mut outputs = HashMap::new();
        let mut remaining = MAX_TOTAL_BYTES;
        let mut prior = "";
        for file in &self.files {
            validate_path(&file.path)?;
            // Include room for the package's files/ prefix.
            if file.path.len() > 4090
                || file.path.as_str() <= prior
                || file.bytes > MAX_FILE_BYTES.min(remaining)
                || !valid_digest(&file.blake3)
            {
                return Err(invalid("Invalid or unordered receipt entry"));
            }
            register_output(&mut outputs, &file.path)?;
            remaining -= file.bytes;
            prior = &file.path;
        }
        Ok(())
    }
}

pub(super) fn valid_digest(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

pub(super) fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> io::Result<T> {
    if bytes.len() as u64 > MAX_METADATA_BYTES {
        return Err(invalid("Delivery metadata exceeds the size limit"));
    }
    Ok(serde_json::from_slice(bytes)?)
}

pub(super) fn encode<T: Serialize>(value: &T) -> io::Result<Vec<u8>> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() as u64 > MAX_METADATA_BYTES {
        return Err(invalid("Delivery metadata exceeds the size limit"));
    }
    Ok(bytes)
}
