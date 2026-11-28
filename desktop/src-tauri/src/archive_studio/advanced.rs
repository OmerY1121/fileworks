use super::{StudioGoal, report_json, with_json_fields};

use fileworks::core::archive::ArchiveLimits;

use fileworks::core::archive::advisor::{CompressionGoal, advise_compression};

use fileworks::core::archive::diff::{
    DiffKind, EntrySummary, compare_archives, compare_archives_deep,
};

use fileworks::core::archive::manifest::{create_manifest, default_manifest_path};

use fileworks::core::archive::simulator::simulate_extraction;

use fileworks::core::archive::verification::{VerificationKind, verify_manifest};

use fileworks::core::archive::xray::analyze_archive;

use serde_json::{Value, json};

use std::io;
use std::path::{Path, PathBuf};

fn entry_summary(entry: Option<EntrySummary>) -> Value {
    match entry {
        Some(entry) => json!({
            "directory": entry.directory,
            "bytes": entry.bytes,
            "crc32": entry.crc32
        }),

        None => Value::Null,
    }
}

pub(super) fn diff(
    left: &Path,
    right: &Path,
    deep: bool,
    limits: ArchiveLimits,
) -> io::Result<Value> {
    let report = if deep {
        compare_archives_deep(left, right, limits)?
    } else {
        compare_archives(left, right, limits)?
    };

    let entries: Vec<Value> = report
        .entries
        .iter()
        .map(|entry| {
            json!({
                "name": entry.name,
                "kind": format!("{:?}", entry.kind),
                "left": entry_summary(entry.left),
                "right": entry_summary(entry.right)
            })
        })
        .collect();

    let added = report.count(DiffKind::Added);
    let removed = report.count(DiffKind::Removed);
    let changed = report.changed_count();

    Ok(with_json_fields(
        json!({
            "operation": "diff",
            "deep": deep,

            "left_format": report.left_format.extension(),
            "right_format": report.right_format.extension(),

            "left_integrity": format!("{:?}", report.left_integrity),
            "right_integrity": format!("{:?}", report.right_integrity),

            "left_bytes": report.left_bytes,
            "right_bytes": report.right_bytes,
            "size_delta": report.size_delta(),

            "added": added,
            "removed": removed,
            "changed": changed,

            "metadata_matches":
                report.count(DiffKind::MetadataMatch),

            "content_matches":
                report.count(DiffKind::ContentMatch),

            "unverified":
                report.count(DiffKind::SameSizeUnverified),

            "has_differences": added + removed + changed > 0,
        }),
        [("entries", Value::Array(entries))],
    ))
}

pub(super) fn manifest_create(
    source: &Path,
    destination: Option<&Path>,
    limits: ArchiveLimits,
) -> io::Result<Value> {
    let destination = match destination {
        Some(path) => path.to_path_buf(),
        None => default_manifest_path(source)?,
    };

    let result = create_manifest(source, &destination, limits)?;

    Ok(json!({
        "operation": "manifest_create",
        "destination": result.destination,
        "entries": result.entries,
        "manifest_bytes": result.manifest_bytes,
        "algorithm": "SHA-256"
    }))
}

pub(super) fn manifest_verify(
    source: &Path,
    manifest: &Path,
    limits: ArchiveLimits,
) -> io::Result<Value> {
    let report = verify_manifest(source, manifest, limits)?;

    let entries: Vec<Value> = report
        .entries
        .iter()
        .map(|entry| {
            json!({
                "path": entry.path,
                "kind": format!("{:?}", entry.kind),
                "expected_bytes": entry.expected_bytes,
                "actual_bytes": entry.actual_bytes
            })
        })
        .collect();

    Ok(with_json_fields(
        json!({
            "operation": "manifest_verify",
            "verified": report.is_verified(),
            "format_changed": report.format_changed(),

            "expected_format": report.expected_format,
            "actual_format": report.actual_format,
            "expected_bytes": report.expected_bytes,
            "actual_bytes": report.actual_bytes,

            "counts": {
                "verified":
                    report.count(VerificationKind::Verified),

                "modified":
                    report.count(VerificationKind::Modified),

                "missing":
                    report.count(VerificationKind::Missing),

                "unexpected":
                    report.count(VerificationKind::Unexpected),

                "type_changed":
                    report.count(VerificationKind::TypeChanged),

                "size_changed":
                    report.count(VerificationKind::SizeChanged)
            },
        }),
        [("entries", Value::Array(entries))],
    ))
}

pub(super) fn xray(source: &Path, verify: bool, limits: ArchiveLimits) -> io::Result<Value> {
    let report = analyze_archive(source, limits, verify)?;

    let findings: Vec<Value> = report
        .findings
        .iter()
        .map(|finding| {
            json!({
                "severity": format!("{:?}", finding.severity),
                "kind": format!("{:?}", finding.kind),
                "count": finding.count,
                "examples": finding.examples
            })
        })
        .collect();

    Ok(with_json_fields(
        json!({
            "operation": "xray",
            "format_mismatch": report.detection.mismatch(),
            "finding_groups": findings.len(),
            "heuristic_only": true,
            "antivirus_scan": false
        }),
        [
            ("archive", report_json(&report.archive)),
            ("findings", Value::Array(findings)),
        ],
    ))
}

pub(super) fn simulate(
    source: &Path,
    destination: &Path,
    limits: ArchiveLimits,
) -> io::Result<Value> {
    let report = simulate_extraction(source, destination, limits)?;

    Ok(with_json_fields(
        json!({
            "operation": "simulate",
            "destination": report.destination,

            "destination_status":
                format!("{:?}", report.destination_status),

            "format_mismatch": report.detection.mismatch(),

            "planned_files": report.planned_files,
            "planned_directories": report.planned_directories,

            "space": {
                "required_bytes": report.space.required_bytes,
                "available_bytes": report.space.available_bytes,
                "reserved_bytes": report.space.reserved_bytes,
                "usable_bytes": report.space.usable_bytes(),
                "missing_bytes": report.space.missing_bytes(),
                "sufficient": report.space.sufficient()
            },

            "can_attempt_extraction":
                report.can_attempt_extraction(),

            "read_only": true
        }),
        [("archive", report_json(&report.archive))],
    ))
}

pub(super) fn advise(
    sources: &[PathBuf],
    goal: StudioGoal,
    limits: ArchiveLimits,
) -> io::Result<Value> {
    let goal = match goal {
        StudioGoal::Compatibility => CompressionGoal::Compatibility,

        StudioGoal::Speed => CompressionGoal::Speed,

        StudioGoal::SmallestSize => CompressionGoal::SmallestSize,

        StudioGoal::UnixCompatibility => CompressionGoal::UnixCompatibility,
    };

    let advice = advise_compression(sources, goal, limits)?;

    Ok(json!({
        "operation": "advise",
        "format": advice.format.extension(),

        "compression":
            format!("{:?}", advice.compression)
                .to_ascii_lowercase(),

        "original_bytes": advice.original_bytes,

        "estimated_payload_bytes":
            advice.estimated_payload_bytes,

        "estimated_saved_bytes":
            advice.estimated_saved_bytes(),

        "estimated_savings_percent":
            advice.estimated_savings_percent(),

        "sample_coverage_percent":
            advice.sample_coverage_percent(),

        "files": advice.files,
        "directories": advice.directories,
        "sampled_files": advice.sampled_files,
        "sampled_bytes": advice.sampled_bytes,
        "represented_bytes": advice.represented_bytes,

        "expansion_policy_fallback":
            advice.expansion_policy_fallback,

        "estimate_only": true
    }))
}
