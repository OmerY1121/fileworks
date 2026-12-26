use super::contract::{MAX_ENTRIES, invalid, register_output, validate_path};
use super::receipt::{
    DeliveryReceipt, MAX_METADATA_BYTES, ReceiptFile, decode, encode, valid_digest,
};
use super::{CancelledRead, MAX_FILE_BYTES, MAX_TOTAL_BYTES, Root, check_cancelled};
use crate::core::archive::{
    ArchiveLimits, preflight_zip, seekable_space_writer, write_new_file_checked,
};
use crate::core::hashing::{HashAlgorithm, hash_snapshot, open_checked, verify_checked};
use crate::core::identity::{file_identity, identity_from_handle};
use crate::core::journal::{Journal, OperationOutcome};
use crate::core::tracked::TrackedOperation;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{File, Metadata};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const METADATA_NAME: &str = "deliveryguard.json";
const FILE_PREFIX: &str = "files/";
const PACKAGE_VERSION: u32 = 1;
const ZIP_LIMITS: ArchiveLimits = ArchiveLimits {
    max_entries: MAX_ENTRIES as u64 + 1,
    max_file_bytes: MAX_FILE_BYTES,
    max_total_bytes: MAX_TOTAL_BYTES + MAX_METADATA_BYTES,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Envelope {
    version: u32,
    pub receipt: DeliveryReceipt,
    /// Present in a delta. The receipt describes the entire target delivery.
    pub baseline: Option<String>,
}

impl Envelope {
    pub fn new(receipt: DeliveryReceipt, baseline: Option<String>) -> Self {
        Self {
            version: PACKAGE_VERSION,
            receipt,
            baseline,
        }
    }

    pub fn package_id(
        &self,
        paths: impl IntoIterator<Item = impl AsRef<str>>,
    ) -> io::Result<String> {
        let mut digest = blake3::Hasher::new();
        digest.update(&encode(self)?);
        for path in paths {
            digest.update(b"\0");
            digest.update(path.as_ref().as_bytes());
        }
        Ok(digest.finalize().to_hex().to_string())
    }

    fn from_json(bytes: &[u8]) -> io::Result<Self> {
        let envelope: Self = decode(bytes)?;
        if envelope.version != PACKAGE_VERSION
            || envelope
                .baseline
                .as_deref()
                .is_some_and(|id| !valid_digest(id))
        {
            return Err(invalid("Unsupported or invalid delivery package metadata"));
        }
        envelope.receipt.validate()?;
        Ok(envelope)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationIssue {
    Missing,
    Changed,
    Unexpected,
    Unreadable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileDiscrepancy {
    pub path: String,
    pub issue: VerificationIssue,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeliveryVerification {
    pub receipt: DeliveryReceipt,
    pub receipt_id: String,
    pub discrepancies: Vec<FileDiscrepancy>,
}

impl DeliveryVerification {
    pub fn verified(&self) -> bool {
        self.discrepancies.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishedDelivery {
    pub path: PathBuf,
    pub bytes: u64,
    pub receipt_id: String,
}

#[derive(Clone, Copy)]
struct IndexedFile {
    index: usize,
    bytes: u64,
}

pub(super) struct Package<R> {
    zip: ZipArchive<R>,
    pub envelope: Envelope,
    files: BTreeMap<String, IndexedFile>,
}

impl<R: Read + Seek> Package<R> {
    fn read(mut reader: R, cancel: &AtomicBool) -> io::Result<Self> {
        check_cancelled(cancel)?;
        preflight_zip(&mut reader, ZIP_LIMITS)?;
        let mut zip = ZipArchive::new(reader).map_err(io::Error::other)?;
        if zip.len() > MAX_ENTRIES + 1
            || zip.has_duplicate_names()
            || zip.has_overlapping_entries().map_err(io::Error::other)?
        {
            return Err(invalid("Invalid delivery ZIP layout"));
        }

        let mut metadata = None;
        let mut files = BTreeMap::new();
        let mut remaining = MAX_TOTAL_BYTES;
        for index in 0..zip.len() {
            check_cancelled(cancel)?;
            let mut entry = zip.by_index(index).map_err(io::Error::other)?;
            if entry.encrypted()
                || entry.is_dir()
                || entry.is_symlink()
                || entry
                    .unix_mode()
                    .is_some_and(|mode| !matches!(mode & 0o170000, 0 | 0o100000))
                || entry.compression() != CompressionMethod::Stored
                || entry.size() != entry.compressed_size()
            {
                return Err(invalid("Unsupported delivery ZIP entry"));
            }
            let name = std::str::from_utf8(entry.name_raw())
                .map_err(|_| invalid("Delivery ZIP entry is not UTF-8"))?;
            let bytes = entry.size();
            if name == METADATA_NAME {
                if bytes > MAX_METADATA_BYTES {
                    return Err(invalid("Delivery metadata exceeds the size limit"));
                }
                let mut document = Vec::with_capacity(bytes as usize);
                let mut reader = CancelledRead {
                    reader: &mut entry,
                    cancelled: cancel,
                };
                (&mut reader).take(bytes + 1).read_to_end(&mut document)?;
                if document.len() as u64 != bytes || metadata.is_some() {
                    return Err(invalid("Invalid delivery metadata entry"));
                }
                metadata = Some(Envelope::from_json(&document)?);
            } else {
                let path = name
                    .strip_prefix(FILE_PREFIX)
                    .ok_or_else(|| invalid("Unexpected ZIP entry outside files/"))?;
                validate_path(path)?;
                if name.len() > 4096 || bytes > MAX_FILE_BYTES.min(remaining) {
                    return Err(invalid("Delivery ZIP entry exceeds its limits"));
                }
                remaining -= bytes;
                if files
                    .insert(path.to_owned(), IndexedFile { index, bytes })
                    .is_some()
                {
                    return Err(invalid("Duplicate delivery file"));
                }
            }
        }

        let mut names = std::collections::HashMap::new();
        for path in files.keys() {
            register_output(&mut names, path)?;
        }
        Ok(Self {
            zip,
            envelope: metadata.ok_or_else(|| invalid("Missing delivery metadata"))?,
            files,
        })
    }

    pub fn check_layout(&self, expected: &[ReceiptFile]) -> io::Result<()> {
        if expected.len() != self.files.len()
            || expected.iter().any(|file| {
                self.files
                    .get(&file.path)
                    .is_none_or(|entry| entry.bytes != file.bytes)
            })
        {
            return Err(invalid("Delivery payload does not match its manifest"));
        }
        Ok(())
    }

    pub fn transfer(
        &mut self,
        expected: &ReceiptFile,
        output: &mut dyn Write,
        cancel: &AtomicBool,
    ) -> io::Result<()> {
        let file = self
            .files
            .get(&expected.path)
            .ok_or_else(|| invalid("Missing delivery file"))?;
        let entry = self.zip.by_index(file.index).map_err(io::Error::other)?;
        checked_transfer(entry, output, expected, cancel)
    }

    pub fn verify_payload(
        &mut self,
        expected: &[ReceiptFile],
        cancel: &AtomicBool,
    ) -> io::Result<Vec<FileDiscrepancy>> {
        let mut discrepancies = Vec::new();
        for expected in expected {
            check_cancelled(cancel)?;
            let issue = match self.files.get(&expected.path) {
                None => VerificationIssue::Missing,
                Some(actual) if actual.bytes != expected.bytes => VerificationIssue::Changed,
                Some(actual) => {
                    let read = self.zip.by_index(actual.index).map_err(io::Error::other);
                    match read.and_then(|entry| {
                        hash_snapshot(
                            CancelledRead {
                                reader: entry,
                                cancelled: cancel,
                            },
                            expected.bytes,
                            HashAlgorithm::Blake3,
                        )
                    }) {
                        Ok(digest) if digest == expected.blake3 => continue,
                        Ok(_) => VerificationIssue::Changed,
                        Err(_) => {
                            check_cancelled(cancel)?;
                            VerificationIssue::Unreadable
                        }
                    }
                }
            };
            discrepancies.push(FileDiscrepancy {
                path: expected.path.clone(),
                issue,
            });
        }
        for path in self.files.keys() {
            if expected
                .binary_search_by(|entry| entry.path.as_str().cmp(path))
                .is_err()
            {
                discrepancies.push(FileDiscrepancy {
                    path: path.clone(),
                    issue: VerificationIssue::Unexpected,
                });
            }
        }
        Ok(discrepancies)
    }
}

pub(super) struct OpenPackage {
    pub package: Package<File>,
    path: PathBuf,
    parent: Root,
    metadata: Metadata,
}

impl OpenPackage {
    pub fn open(path: &Path, cancel: &AtomicBool) -> io::Result<Self> {
        let path = std::path::absolute(path)?;
        let parent = Root::inspect(
            path.parent()
                .ok_or_else(|| invalid("Missing package parent"))?,
        )?;
        let (file, metadata) = open_checked(&path)?;
        let package = Package::read(file, cancel)?;
        Ok(Self {
            package,
            path,
            parent,
            metadata,
        })
    }

    pub fn verify_handle(self) -> io::Result<()> {
        let file = self.package.zip.into_inner();
        self.parent.verify()?;
        verify_checked(&self.path, &file, &self.metadata)?;
        if identity_from_handle(&file)? != file_identity(&self.path)? {
            return Err(invalid("Delivery package changed during verification"));
        }
        Ok(())
    }
}

/// Read and verify the recipient's delivery locally. Supply a separate receipt ID
/// if the sender shared one through a trusted channel.
pub fn verify_delivery(
    path: &Path,
    expected_receipt_id: Option<&str>,
    cancel: &AtomicBool,
) -> io::Result<DeliveryVerification> {
    let mut opened = OpenPackage::open(path, cancel)?;
    if opened.package.envelope.baseline.is_some() {
        return Err(invalid(
            "Verify a delta against its baseline before viewing the complete delivery",
        ));
    }
    let receipt = opened.package.envelope.receipt.clone();
    let receipt_id = receipt.id()?;
    if expected_receipt_id.is_some_and(|expected| expected != receipt_id) {
        return Err(invalid(
            "Delivery receipt ID does not match the expected ID",
        ));
    }
    let discrepancies = opened.package.verify_payload(receipt.files(), cancel)?;
    opened.verify_handle()?;
    check_cancelled(cancel)?;
    Ok(DeliveryVerification {
        receipt,
        receipt_id,
        discrepancies,
    })
}

/// Reconcile an interrupted publication with the expected package written to
/// the journal before staging. A missing or different output stays unresolved.
pub fn recover_delivery_publication(
    journal: &Journal,
    operation_id: &str,
    cancel: &AtomicBool,
) -> io::Result<Option<PublishedDelivery>> {
    let record = journal.get(operation_id)?;
    let expected = record
        .start
        .expected_delivery_package
        .as_deref()
        .filter(|_| record.unresolved())
        .ok_or_else(|| invalid("No unresolved delivery publication"))?;
    let path = record
        .start
        .destination
        .as_deref()
        .ok_or_else(|| invalid("Missing recorded delivery destination"))?;
    let mut opened = match OpenPackage::open(path, cancel) {
        Ok(opened) => opened,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    let envelope = &opened.package.envelope;
    if envelope.package_id(opened.package.files.keys())? != expected {
        return Err(invalid(
            "Output does not match the interrupted delivery publication",
        ));
    }
    let receipt = envelope.receipt.clone();
    let expected_payload: Vec<_> = receipt
        .files()
        .iter()
        .filter(|file| opened.package.files.contains_key(&file.path))
        .cloned()
        .collect();
    opened.package.check_layout(&expected_payload)?;
    if !opened
        .package
        .verify_payload(&expected_payload, cancel)?
        .is_empty()
    {
        return Err(invalid("Recovered delivery contents failed verification"));
    }
    let bytes = opened.metadata.len();
    opened.verify_handle()?;
    check_cancelled(cancel)?;
    let receipt_id = receipt.id()?;
    journal.finish(
        operation_id,
        OperationOutcome::Completed,
        Some(receipt_id.clone()),
        None,
    )?;
    Ok(Some(PublishedDelivery {
        path: path.to_path_buf(),
        bytes,
        receipt_id,
    }))
}

/// Hash exactly the bytes being written so source drift cannot enter a package.
pub(super) fn checked_transfer(
    reader: impl Read,
    output: &mut dyn Write,
    expected: &ReceiptFile,
    cancel: &AtomicBool,
) -> io::Result<()> {
    struct CopyRead<'a, R> {
        reader: R,
        output: &'a mut dyn Write,
    }
    impl<R: Read> Read for CopyRead<'_, R> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let bytes = self.reader.read(buf)?;
            self.output.write_all(&buf[..bytes])?;
            Ok(bytes)
        }
    }
    let reader = CancelledRead {
        reader,
        cancelled: cancel,
    };
    let digest = hash_snapshot(
        CopyRead { reader, output },
        expected.bytes,
        HashAlgorithm::Blake3,
    )?;
    if digest != expected.blake3 {
        return Err(invalid("Delivery content changed"));
    }
    Ok(())
}

pub(super) fn zip_destination(root: &Root, file_name: &str) -> io::Result<PathBuf> {
    validate_path(file_name)?;
    if file_name.contains('/') || !file_name.to_ascii_lowercase().ends_with(".zip") {
        return Err(invalid("Expected a single ZIP filename"));
    }
    root.verify()?;
    Ok(root.path.join(file_name))
}

pub(super) fn publish_package(
    destination: &Path,
    root: &Root,
    envelope: &Envelope,
    payload: &[ReceiptFile],
    operation: impl FnOnce(&mut PackageWriter<'_>) -> io::Result<()>,
    cancel: &AtomicBool,
) -> io::Result<PublishedDelivery> {
    let receipt_id = envelope.receipt.id()?;
    let metadata = encode(envelope)?;
    let (path, (), bytes) = write_new_file_checked(
        destination,
        |file, parent| {
            if super::directory_identity(parent)? != root.identity {
                return Err(invalid("Delivery destination changed"));
            }
            let mut zip = ZipWriter::new(seekable_space_writer(&mut *file, parent));
            zip.start_file(METADATA_NAME, entry_options())
                .map_err(io::Error::other)?;
            zip.write_all(&metadata)?;
            let mut writer = PackageWriter { zip: &mut zip };
            operation(&mut writer)?;
            zip.finish().map_err(io::Error::other)?.flush()?;
            file.seek(SeekFrom::Start(0))?;

            let mut staged = Package::read(file, cancel)?;
            if &staged.envelope != envelope {
                return Err(invalid("Staged delivery metadata changed"));
            }
            staged.check_layout(payload)?;
            if !staged.verify_payload(payload, cancel)?.is_empty() {
                return Err(invalid("Staged delivery failed verification"));
            }
            Ok(())
        },
        |_| {
            root.verify()?;
            check_cancelled(cancel)
        },
    )?;
    Ok(PublishedDelivery {
        path,
        bytes,
        receipt_id,
    })
}

fn entry_options() -> SimpleFileOptions {
    SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .large_file(true)
}

pub(super) struct PackageWriter<'a> {
    zip: &'a mut dyn EntryWriter,
}

impl PackageWriter<'_> {
    pub fn add(
        &mut self,
        entry: &ReceiptFile,
        transfer: impl FnOnce(&mut dyn Write) -> io::Result<()>,
    ) -> io::Result<()> {
        self.zip.start_payload(&entry.path)?;
        transfer(self.zip.as_write())
    }
}

trait EntryWriter {
    fn start_payload(&mut self, path: &str) -> io::Result<()>;
    fn as_write(&mut self) -> &mut dyn Write;
}

impl<W: Write + Seek> EntryWriter for ZipWriter<W> {
    fn start_payload(&mut self, path: &str) -> io::Result<()> {
        self.start_file(format!("{FILE_PREFIX}{path}"), entry_options())
            .map_err(io::Error::other)
    }
    fn as_write(&mut self) -> &mut dyn Write {
        self
    }
}

pub(super) fn journaled_export(
    journal: &Journal,
    inputs: &[PathBuf],
    destination: &Path,
    expected_package_id: String,
    cancel: &AtomicBool,
    publish: impl FnOnce() -> io::Result<PublishedDelivery>,
) -> io::Result<TrackedOperation<PublishedDelivery>> {
    check_cancelled(cancel)?;
    let operation_id =
        journal.begin_delivery_publication(inputs, destination, expected_package_id)?;
    let result = publish();
    let (outcome, hash, message) = match &result {
        Ok(output) => (
            OperationOutcome::Completed,
            Some(output.receipt_id.clone()),
            None,
        ),
        Err(error) => (
            if cancel.load(Ordering::Relaxed) {
                OperationOutcome::Cancelled
            } else {
                OperationOutcome::Failed
            },
            None,
            Some(error.to_string()),
        ),
    };
    let journal_error = journal.finish(&operation_id, outcome, hash, message).err();
    Ok(TrackedOperation {
        operation_id,
        result,
        journal_error,
    })
}
