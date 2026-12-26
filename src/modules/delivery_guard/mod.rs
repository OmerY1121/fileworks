//! Local DeliveryGuard planning, verified packaging and delta delivery.

mod contract;
mod delivery;
pub use delivery::DeliveryExport;
mod delta;
mod inspection;
mod package;
mod receipt;

pub use contract::{DeliveryContract, DeliveryMapping, FindingPolicy};
pub use delta::{DeltaApplication, DeltaChange, DeltaChangeKind, DeltaReview};
pub use inspection::{ContentCoverage, DependencyCoverage, Finding, FindingKind};
pub use package::{
    DeliveryVerification, FileDiscrepancy, PublishedDelivery, VerificationIssue,
    recover_delivery_publication, verify_delivery,
};
pub use receipt::{DeliveryReceipt, ReceiptFile};

use crate::core::{
    directory_move::directory_identity,
    hashing::{HashAlgorithm, hash_snapshot, open_checked, verify_checked},
    identity::{FileFingerprint, FileIdentity, file_identity, identity_from_handle},
    operations::validate_parent,
};
use contract::invalid;
use inspection::{
    INSPECTION_BYTES, inspect_content, inspect_dependencies, inspect_metadata, inspect_names,
};
use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_FILE_BYTES: u64 = crate::core::STREAM_BYTE_RANGE;
const MAX_TOTAL_BYTES: u64 = crate::core::STREAM_BYTE_RANGE;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ManifestEntry {
    pub source: String,
    pub output: String,
    pub bytes: u64,
    pub blake3: String,
    pub content_coverage: ContentCoverage,
    pub dependency_coverage: DependencyCoverage,
    pub findings: Vec<Finding>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Root {
    path: PathBuf,
    identity: FileIdentity,
}

impl Root {
    fn inspect(path: &Path) -> io::Result<Self> {
        if !path.is_absolute() || path.components().any(|part| part == Component::ParentDir) {
            return Err(invalid(
                "Delivery roots must be absolute without parent traversal",
            ));
        }
        validate_parent(path)?;
        let identity = directory_identity(path)?;
        Ok(Self {
            path: path.to_path_buf(),
            identity,
        })
    }

    fn verify(&self) -> io::Result<()> {
        if Self::inspect(&self.path)? != *self {
            return Err(invalid("A reviewed delivery root changed"));
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct DeliveryReview {
    contract: DeliveryContract,
    source: Root,
    destination: Root,
    manifest: Vec<ManifestEntry>,
    fingerprints: Vec<FileFingerprint>,
}

#[derive(Debug, Clone, Copy, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewAcknowledgement {
    pub findings: bool,
    pub incomplete_scan: bool,
}

impl ManifestEntry {
    pub fn incomplete_scan(&self) -> bool {
        self.content_coverage != ContentCoverage::CompleteUtf8
            || self.dependency_coverage == DependencyCoverage::Unresolved
            || (self.dependency_coverage == DependencyCoverage::UnsupportedFormat
                && [&self.source, &self.output].into_iter().any(|name| {
                    let ext = Path::new(name)
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .unwrap_or_default();
                    matches!(
                        ext.to_ascii_lowercase().as_str(),
                        "pdf"
                            | "docx"
                            | "docm"
                            | "xlsx"
                            | "xlsm"
                            | "pptx"
                            | "pptm"
                            | "zip"
                            | "7z"
                            | "tar"
                            | "svg"
                            | "html"
                            | "css"
                            | "obj"
                            | "mtl"
                            | "glb"
                    )
                }))
    }
}

impl DeliveryReview {
    pub fn contract(&self) -> &DeliveryContract {
        &self.contract
    }

    pub fn destination(&self) -> &Path {
        &self.destination.path
    }

    pub fn manifest(&self) -> &[ManifestEntry] {
        &self.manifest
    }

    /// Acknowledge the findings on this exact review, then recheck source files
    /// and the destination without making filesystem changes.
    pub fn approve(
        self,
        acknowledgement: ReviewAcknowledgement,
        cancelled: &AtomicBool,
    ) -> io::Result<ApprovedDelivery> {
        if self.manifest.iter().any(|entry| !entry.findings.is_empty())
            && (!acknowledgement.findings || self.contract.finding_policy() == FindingPolicy::Block)
        {
            return Err(invalid("Delivery findings prevent approval"));
        }
        if !acknowledgement.incomplete_scan
            && self.manifest.iter().any(ManifestEntry::incomplete_scan)
        {
            return Err(invalid(
                "Acknowledge files with incomplete scan coverage before approval",
            ));
        }
        self.revalidate(cancelled)?;
        Ok(ApprovedDelivery(self))
    }

    fn revalidate(&self, cancelled: &AtomicBool) -> io::Result<()> {
        let current = review_delivery(
            &self.contract,
            &self.source.path,
            &self.destination.path,
            cancelled,
        )?;
        if *self != current {
            return Err(invalid("Delivery changed since review"));
        }
        Ok(())
    }
}

/// An in-memory approval. Revalidate before beginning any later publication.
#[derive(Debug)]
pub struct ApprovedDelivery(DeliveryReview);

impl ApprovedDelivery {
    pub fn review(&self) -> &DeliveryReview {
        &self.0
    }

    pub fn revalidate(&self, cancelled: &AtomicBool) -> io::Result<()> {
        self.0.revalidate(cancelled)
    }
}

pub fn review_delivery(
    contract: &DeliveryContract,
    source_root: &Path,
    destination_root: &Path,
    cancelled: &AtomicBool,
) -> io::Result<DeliveryReview> {
    check_cancelled(cancelled)?;
    let source = Root::inspect(source_root)?;
    let destination = Root::inspect(destination_root)?;
    let excluded: HashSet<_> = contract.exclusions().iter().map(String::as_str).collect();
    let selected: Vec<_> = contract
        .mappings()
        .iter()
        .filter(|entry| !excluded.contains(entry.source.as_str()))
        .collect();
    let delivered = selected.iter().map(|entry| entry.output.as_str()).collect();

    let mut manifest = Vec::with_capacity(selected.len());
    let mut fingerprints = Vec::with_capacity(selected.len());
    let mut remaining = MAX_TOTAL_BYTES;
    for entry in selected {
        check_cancelled(cancelled)?;
        let output = destination.path.join(&entry.output);
        ensure_output_available(&destination.path, &output)
            .map_err(|err| path_error(&entry.output, err))?;
        let (item, fingerprint) = inspect_file(&source, entry, &delivered, remaining, cancelled)
            .map_err(|err| path_error(&entry.source, err))?;
        remaining -= fingerprint.bytes;
        manifest.push(item);
        fingerprints.push(fingerprint);
    }
    source.verify()?;
    destination.verify()?;
    check_cancelled(cancelled)?;

    Ok(DeliveryReview {
        contract: contract.clone(),
        source,
        destination,
        manifest,
        fingerprints,
    })
}

fn ensure_output_available(root: &Path, path: &Path) -> io::Result<()> {
    for ancestor in path.ancestors().take_while(|p| *p != root) {
        match fs::symlink_metadata(ancestor) {
            Ok(_) if ancestor == path => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "Delivery output exists",
                ));
            }
            Ok(_) => return validate_parent(ancestor),
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

fn inspect_file(
    root: &Root,
    entry: &DeliveryMapping,
    delivered: &HashSet<&str>,
    remaining: u64,
    cancelled: &AtomicBool,
) -> io::Result<(ManifestEntry, FileFingerprint)> {
    let path = root.path.join(&entry.source);
    let parent = path
        .parent()
        .ok_or_else(|| invalid("Missing source parent"))?;
    validate_parent(parent)?;
    let parent_identity = directory_identity(parent)?;
    let (mut file, metadata) = open_checked(&path)?;
    let identity = identity_from_handle(&file)?;
    let bytes = metadata.len();
    if bytes > MAX_FILE_BYTES.min(remaining) {
        return Err(invalid("Delivery byte limit exceeded"));
    }

    // Read the inspection prefix once and feed it into the same manifest hash.
    let mut prefix = vec![0; bytes.min(INSPECTION_BYTES as u64) as usize];
    file.read_exact(&mut prefix)?;
    let mut reader = CancelledRead {
        reader: prefix.as_slice().chain(&mut file),
        cancelled,
    };
    let blake3 = hash_snapshot(&mut reader, bytes, HashAlgorithm::Blake3)?;
    let complete = bytes == prefix.len() as u64;
    let mut findings = inspect_names(&entry.source, &entry.output, &metadata);
    let content_coverage = inspect_content(&prefix, complete, &mut findings);
    inspect_metadata(&entry.source, &prefix, &mut file, cancelled, &mut findings);
    check_cancelled(cancelled)?;
    verify_checked(&path, &file, &metadata)?;
    validate_parent(parent)?;
    if directory_identity(parent)? != parent_identity || file_identity(&path)? != identity {
        return Err(invalid("Delivery source changed during review"));
    }
    let dependency_coverage = inspect_dependencies(
        &entry.source,
        &entry.output,
        complete.then_some(prefix.as_slice()),
        delivered,
        &mut findings,
    );
    Ok((
        ManifestEntry {
            source: entry.source.clone(),
            output: entry.output.clone(),
            bytes,
            blake3: blake3.clone(),
            content_coverage,
            dependency_coverage,
            findings,
        },
        FileFingerprint {
            identity,
            bytes,
            hash: blake3,
        },
    ))
}

fn path_error(path: &str, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{path}: {error}"))
}

fn check_cancelled(cancelled: &AtomicBool) -> io::Result<()> {
    if cancelled.load(Ordering::Relaxed) {
        // Readers retry Interrupted automatically.
        return Err(io::Error::other("Delivery operation cancelled"));
    }
    Ok(())
}

struct CancelledRead<'a, R> {
    reader: R,
    cancelled: &'a AtomicBool,
}

impl<R: Read> Read for CancelledRead<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        check_cancelled(self.cancelled)?;
        self.reader.read(buf)
    }
}

#[cfg(test)]
mod tests;
