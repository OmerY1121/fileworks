use super::contract::invalid;
use super::package::{
    Envelope, PublishedDelivery, checked_transfer, journaled_export, publish_package,
    zip_destination,
};
use super::{
    ApprovedDelivery, DeliveryReceipt, DeliveryReview, ReceiptFile, ReviewAcknowledgement,
    path_error,
};
use crate::core::directory_move::directory_identity;
use crate::core::hashing::{open_checked, verify_checked};
use crate::core::identity::{file_identity, identity_from_handle};
use crate::core::journal::Journal;
use crate::core::operations::validate_parent;
use crate::core::tracked::TrackedOperation;
use std::collections::HashMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

impl DeliveryReview {
    /// The recipient-visible tree, without sender-local paths or exclusions.
    /// The original review retains the sender's findings and omissions.
    pub fn recipient_preview(&self) -> io::Result<DeliveryReceipt> {
        DeliveryReceipt::from_review(self)
    }
}

/// Review of the final ZIP path and recipient-visible payload.
#[derive(Debug)]
pub struct DeliveryExport {
    review: DeliveryReview,
    output: PathBuf,
}

impl DeliveryExport {
    pub fn prepare(review: DeliveryReview, file_name: &str) -> io::Result<Self> {
        let output = zip_destination(&review.destination, file_name)?;
        crate::core::operations::validate_destination(&output)?;
        Ok(Self { review, output })
    }

    pub fn review(&self) -> &DeliveryReview {
        &self.review
    }

    pub fn destination(&self) -> &Path {
        &self.output
    }

    pub fn approve_and_export(
        self,
        acknowledgement: ReviewAcknowledgement,
        journal: &Journal,
        cancel: &AtomicBool,
    ) -> io::Result<TrackedOperation<PublishedDelivery>> {
        let receipt = self.review.recipient_preview()?;
        let payload = receipt.files().to_vec();
        self.review
            .approve(acknowledgement, cancel)?
            .export_payload(
                &self.output,
                Envelope::new(receipt, None),
                &payload,
                journal,
                cancel,
            )
    }
}

impl ApprovedDelivery {
    pub(super) fn export_payload(
        self,
        destination: &Path,
        envelope: Envelope,
        payload: &[ReceiptFile],
        journal: &Journal,
        cancel: &AtomicBool,
    ) -> io::Result<TrackedOperation<PublishedDelivery>> {
        let review = self.review();
        review.destination.verify()?;
        let selected: HashMap<_, _> = review
            .manifest
            .iter()
            .zip(&review.fingerprints)
            .map(|(entry, fingerprint)| (entry.output.as_str(), (entry, fingerprint)))
            .collect();

        journaled_export(
            journal,
            std::slice::from_ref(&review.source.path),
            destination,
            envelope.package_id(payload.iter().map(|file| &file.path))?,
            cancel,
            || {
                publish_package(
                    destination,
                    &review.destination,
                    &envelope,
                    payload,
                    |writer| {
                        for expected in payload {
                            let &(item, fingerprint) = selected
                                .get(expected.path.as_str())
                                .ok_or_else(|| invalid("Delivery payload was not approved"))?;
                            writer.add(expected, |output| {
                                transfer_source(review, item, fingerprint, expected, output, cancel)
                                    .map_err(|err| path_error(&item.source, err))
                            })?;
                        }
                        review.source.verify()
                    },
                    cancel,
                )
            },
        )
    }
}

fn transfer_source(
    review: &DeliveryReview,
    item: &super::ManifestEntry,
    fingerprint: &crate::core::identity::FileFingerprint,
    expected: &ReceiptFile,
    output: &mut dyn Write,
    cancel: &AtomicBool,
) -> io::Result<()> {
    let path = review.source.path.join(&item.source);
    let parent = path
        .parent()
        .ok_or_else(|| invalid("Missing delivery source parent"))?;
    validate_parent(parent)?;
    let parent_identity = directory_identity(parent)?;
    let (mut file, metadata) = open_checked(&path)?;
    if metadata.len() != fingerprint.bytes || identity_from_handle(&file)? != fingerprint.identity {
        return Err(invalid("Delivery source changed after approval"));
    }
    checked_transfer(&mut file, output, expected, cancel)?;
    validate_parent(parent)?;
    verify_checked(&path, &file, &metadata)?;
    if directory_identity(parent)? != parent_identity
        || file_identity(&path)? != fingerprint.identity
    {
        return Err(invalid("Delivery source changed while packaging"));
    }
    Ok(())
}
