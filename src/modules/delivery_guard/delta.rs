use super::contract::invalid;
use super::package::{
    Envelope, OpenPackage, PublishedDelivery, journaled_export, publish_package, verify_delivery,
    zip_destination,
};
use super::{
    DeliveryReceipt, DeliveryReview, ReceiptFile, ReviewAcknowledgement, Root, check_cancelled,
};
use crate::core::journal::Journal;
use crate::core::tracked::TrackedOperation;
use serde::Serialize;
use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeltaChangeKind {
    Added,
    Changed,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeltaChange {
    pub path: String,
    pub kind: DeltaChangeKind,
    pub previous_bytes: Option<u64>,
    pub target_bytes: Option<u64>,
}

#[derive(Debug)]
struct Difference {
    changes: Vec<DeltaChange>,
    payload: Vec<ReceiptFile>,
}

impl Difference {
    fn between(base: &DeliveryReceipt, target: &DeliveryReceipt) -> Self {
        let mut before = base.files().iter().peekable();
        let mut after = target.files().iter().peekable();
        let mut changes = Vec::new();
        let mut payload = Vec::new();
        while before.peek().is_some() || after.peek().is_some() {
            let (previous, next) = match (before.peek(), after.peek()) {
                (Some(old), Some(new)) if old.path < new.path => (before.next(), None),
                (Some(old), Some(new)) if old.path == new.path => (before.next(), after.next()),
                (_, Some(_)) => (None, after.next()),
                (_, None) => (before.next(), None),
            };
            let (path, kind) = match (previous, next) {
                (Some(old), Some(new)) if old == new => continue,
                (Some(_), Some(new)) => (&new.path, DeltaChangeKind::Changed),
                (None, Some(new)) => (&new.path, DeltaChangeKind::Added),
                (Some(old), None) => (&old.path, DeltaChangeKind::Removed),
                (None, None) => break,
            };
            changes.push(DeltaChange {
                path: path.clone(),
                kind,
                previous_bytes: previous.map(|file| file.bytes),
                target_bytes: next.map(|file| file.bytes),
            });
            if let Some(next) = next {
                payload.push(next.clone());
            }
        }
        Self { changes, payload }
    }
}

#[derive(Debug)]
pub struct DeltaReview {
    delivery: DeliveryReview,
    output: PathBuf,
    baseline_path: PathBuf,
    baseline_id: String,
    target: DeliveryReceipt,
    difference: Difference,
}

impl DeltaReview {
    pub fn prepare(
        delivery: DeliveryReview,
        file_name: &str,
        baseline: &Path,
        expected_baseline_id: Option<&str>,
        cancel: &AtomicBool,
    ) -> io::Result<Self> {
        let output = zip_destination(&delivery.destination, file_name)?;
        crate::core::operations::validate_destination(&output)?;
        let baseline = std::path::absolute(baseline)?;
        let verified = verify_delivery(&baseline, expected_baseline_id, cancel)?;
        if !verified.verified() {
            return Err(invalid("Baseline delivery failed verification"));
        }
        let target = delivery.recipient_preview()?;
        let difference = Difference::between(&verified.receipt, &target);
        Ok(Self {
            delivery,
            output,
            baseline_path: baseline,
            baseline_id: verified.receipt_id,
            target,
            difference,
        })
    }

    pub fn destination(&self) -> &Path {
        &self.output
    }

    pub fn baseline_id(&self) -> &str {
        &self.baseline_id
    }

    pub fn target(&self) -> &DeliveryReceipt {
        &self.target
    }

    pub fn changes(&self) -> &[DeltaChange] {
        &self.difference.changes
    }

    pub fn delivery(&self) -> &DeliveryReview {
        &self.delivery
    }

    /// Export only additions and changes after the sender has reviewed the diff.
    pub fn approve_and_export(
        self,
        acknowledgement: ReviewAcknowledgement,
        journal: &Journal,
        cancel: &AtomicBool,
    ) -> io::Result<TrackedOperation<PublishedDelivery>> {
        let baseline = verify_delivery(&self.baseline_path, Some(&self.baseline_id), cancel)?;
        if !baseline.verified() {
            return Err(invalid("Baseline changed after delta review"));
        }
        let approved = self.delivery.approve(acknowledgement, cancel)?;
        let envelope = Envelope::new(self.target, Some(self.baseline_id));
        approved.export_payload(
            &self.output,
            envelope,
            &self.difference.payload,
            journal,
            cancel,
        )
    }
}

#[derive(Debug)]
pub struct DeltaApplication {
    baseline_path: PathBuf,
    delta_path: PathBuf,
    baseline: Envelope,
    delta: Envelope,
    root: Root,
    output: PathBuf,
    difference: Difference,
}

impl DeltaApplication {
    /// Verify both inputs and bind an unused destination for the new delivery.
    pub fn review(
        baseline_path: &Path,
        delta_path: &Path,
        destination: &Path,
        cancel: &AtomicBool,
    ) -> io::Result<Self> {
        let baseline_path = std::path::absolute(baseline_path)?;
        let delta_path = std::path::absolute(delta_path)?;
        let destination = std::path::absolute(destination)?;
        let root = Root::inspect(
            destination
                .parent()
                .ok_or_else(|| invalid("Missing delivery destination parent"))?,
        )?;
        let name = destination
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| invalid("Expected a Unicode ZIP filename"))?;
        let output = zip_destination(&root, name)?;
        crate::core::operations::validate_destination(&output)?;

        let mut baseline = OpenPackage::open(&baseline_path, cancel)?;
        let mut delta = OpenPackage::open(&delta_path, cancel)?;
        let base = baseline.package.envelope.clone();
        let target = delta.package.envelope.clone();
        if base.baseline.is_some()
            || target.baseline.as_deref() != Some(base.receipt.id()?.as_str())
        {
            return Err(invalid("Delta requires a different baseline delivery"));
        }
        let difference = Difference::between(&base.receipt, &target.receipt);
        baseline.package.check_layout(base.receipt.files())?;
        delta.package.check_layout(&difference.payload)?;
        if !baseline
            .package
            .verify_payload(base.receipt.files(), cancel)?
            .is_empty()
            || !delta
                .package
                .verify_payload(&difference.payload, cancel)?
                .is_empty()
        {
            return Err(invalid("Baseline or delta content failed verification"));
        }
        baseline.verify_handle()?;
        delta.verify_handle()?;
        Ok(Self {
            baseline_path,
            delta_path,
            baseline: base,
            delta: target,
            root,
            output,
            difference,
        })
    }

    pub fn target(&self) -> &DeliveryReceipt {
        &self.delta.receipt
    }

    pub fn changes(&self) -> &[DeltaChange] {
        &self.difference.changes
    }

    pub fn destination(&self) -> &Path {
        &self.output
    }

    /// Publish a new ZIP. The original delivery and delta are retained.
    pub fn apply(
        self,
        journal: &Journal,
        cancel: &AtomicBool,
    ) -> io::Result<TrackedOperation<PublishedDelivery>> {
        check_cancelled(cancel)?;
        let mut baseline = OpenPackage::open(&self.baseline_path, cancel)?;
        let mut delta = OpenPackage::open(&self.delta_path, cancel)?;
        if baseline.package.envelope != self.baseline || delta.package.envelope != self.delta {
            return Err(invalid(
                "Baseline or delta changed after application review",
            ));
        }
        baseline
            .package
            .check_layout(self.baseline.receipt.files())?;
        delta.package.check_layout(&self.difference.payload)?;

        let changed: BTreeSet<_> = self
            .difference
            .changes
            .iter()
            .map(|file| file.path.as_str())
            .collect();
        // Old entries being removed or replaced are verified even though they
        // do not contribute bytes to the new package.
        for old in self.baseline.receipt.files() {
            if changed.contains(old.path.as_str()) {
                baseline.package.transfer(old, &mut io::sink(), cancel)?;
            }
        }

        let envelope = Envelope::new(self.delta.receipt, None);
        let inputs = [self.baseline_path, self.delta_path];
        let package_id =
            envelope.package_id(envelope.receipt.files().iter().map(|file| &file.path))?;
        journaled_export(journal, &inputs, &self.output, package_id, cancel, || {
            publish_package(
                &self.output,
                &self.root,
                &envelope,
                envelope.receipt.files(),
                |writer| {
                    for file in envelope.receipt.files() {
                        let package = if changed.contains(file.path.as_str()) {
                            &mut delta.package
                        } else {
                            &mut baseline.package
                        };
                        writer.add(file, |output| package.transfer(file, output, cancel))?;
                    }
                    baseline.verify_handle()?;
                    delta.verify_handle()
                },
                cancel,
            )
        })
    }
}
