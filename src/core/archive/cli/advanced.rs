use super::{EXIT_DIFFERENCES, EXIT_FAILURE, EXIT_SUCCESS, require_count, usage};

use crate::core::archive::ArchiveLimits;
use crate::core::archive::advisor::{CompressionGoal, advise_compression};
use crate::core::archive::diff::{DiffKind, compare_archives, compare_archives_deep};
use crate::core::archive::manifest::{create_manifest, default_manifest_path};
use crate::core::archive::simulator::simulate_extraction;
use crate::core::archive::verification::{VerificationKind, verify_manifest};
use crate::core::archive::xray::analyze_archive;

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

fn run_diff(
    args: &[OsString],
    output: &mut impl Write,
    limits: ArchiveLimits,
    deep: bool,
) -> io::Result<u8> {
    require_count(args, 2, "Expected two archive paths")?;

    let left = Path::new(&args[0]);
    let right = Path::new(&args[1]);

    let report = if deep {
        compare_archives_deep(left, right, limits)?
    } else {
        compare_archives(left, right, limits)?
    };

    let added = report.count(DiffKind::Added);
    let removed = report.count(DiffKind::Removed);
    let changed = report.changed_count();

    writeln!(output, "Mode: {}", if deep { "Deep" } else { "Quick" })?;

    writeln!(output, "Left format: {:?}", report.left_format)?;
    writeln!(output, "Right format: {:?}", report.right_format)?;
    writeln!(output, "Added: {added}")?;
    writeln!(output, "Removed: {removed}")?;
    writeln!(output, "Changed: {changed}")?;

    writeln!(
        output,
        "Metadata matches: {}",
        report.count(DiffKind::MetadataMatch)
    )?;

    writeln!(
        output,
        "Content matches: {}",
        report.count(DiffKind::ContentMatch)
    )?;

    writeln!(
        output,
        "Same size, unverified: {}",
        report.count(DiffKind::SameSizeUnverified)
    )?;

    writeln!(output, "Size delta: {}", report.size_delta())?;

    for entry in &report.entries {
        writeln!(output, "{:?}\t{:?}", entry.kind, entry.name,)?;
    }

    if !deep {
        writeln!(output, "Quick comparison does not prove content equality.")?;
    }

    if added + removed + changed > 0 {
        Ok(EXIT_DIFFERENCES)
    } else {
        Ok(EXIT_SUCCESS)
    }
}

fn run_manifest_create(
    args: &[OsString],
    output: &mut impl Write,
    limits: ArchiveLimits,
) -> io::Result<u8> {
    if !(1..=2).contains(&args.len()) {
        return Err(usage("Usage: archive manifest-create <archive> [output]"));
    }

    let archive = Path::new(&args[0]);

    let destination = match args.get(1) {
        Some(path) => PathBuf::from(path.as_os_str()),
        None => default_manifest_path(archive)?,
    };

    let result = create_manifest(archive, &destination, limits)?;

    writeln!(output, "Manifest created")?;
    writeln!(output, "Destination: {:?}", result.destination)?;
    writeln!(output, "Entries: {}", result.entries)?;
    writeln!(output, "Manifest bytes: {}", result.manifest_bytes)?;

    Ok(EXIT_SUCCESS)
}

fn run_manifest_verify(
    args: &[OsString],
    output: &mut impl Write,
    limits: ArchiveLimits,
) -> io::Result<u8> {
    require_count(
        args,
        2,
        "Usage: archive manifest-verify <archive> <manifest>",
    )?;

    let report = verify_manifest(Path::new(&args[0]), Path::new(&args[1]), limits)?;

    writeln!(output, "Expected format: {}", report.expected_format)?;

    writeln!(output, "Actual format: {}", report.actual_format)?;

    writeln!(output, "Format changed: {}", report.format_changed())?;

    for kind in [
        VerificationKind::Verified,
        VerificationKind::Modified,
        VerificationKind::Missing,
        VerificationKind::Unexpected,
        VerificationKind::TypeChanged,
        VerificationKind::SizeChanged,
    ] {
        writeln!(output, "{kind:?}: {}", report.count(kind))?;
    }

    for entry in &report.entries {
        writeln!(output, "{:?}\t{:?}", entry.kind, entry.path,)?;
    }

    if report.is_verified() {
        writeln!(output, "Integrity: VERIFIED")?;

        Ok(EXIT_SUCCESS)
    } else {
        writeln!(output, "Integrity: DIFFERENCES DETECTED")?;

        Ok(EXIT_DIFFERENCES)
    }
}

fn run_xray(args: &[OsString], output: &mut impl Write, limits: ArchiveLimits) -> io::Result<u8> {
    let verify = match args {
        [_] => false,

        [_, flag] if flag == "--verify" => true,

        _ => {
            return Err(usage("Usage: archive xray <archive> [--verify]"));
        }
    };

    let report = analyze_archive(Path::new(&args[0]), limits, verify)?;

    writeln!(output, "Archive X-Ray")?;
    writeln!(output, "Format: {:?}", report.archive.format)?;
    writeln!(output, "Integrity: {:?}", report.archive.integrity)?;
    writeln!(output, "Files: {}", report.archive.file_count())?;

    writeln!(output, "Format mismatch: {}", report.detection.mismatch())?;

    writeln!(output, "Finding groups: {}", report.findings.len())?;

    for finding in &report.findings {
        writeln!(
            output,
            "{:?}\t{:?}\tCount: {}",
            finding.severity, finding.kind, finding.count,
        )?;

        for example in &finding.examples {
            writeln!(output, "  {example:?}")?;
        }
    }

    writeln!(output, "Heuristic analysis only; not an antivirus scan.")?;

    Ok(EXIT_SUCCESS)
}

fn run_simulate(
    args: &[OsString],
    output: &mut impl Write,
    limits: ArchiveLimits,
) -> io::Result<u8> {
    require_count(args, 2, "Usage: archive simulate <archive> <destination>")?;

    let report = simulate_extraction(Path::new(&args[0]), Path::new(&args[1]), limits)?;

    writeln!(output, "Extraction simulation")?;
    writeln!(output, "Destination: {:?}", report.destination)?;

    writeln!(
        output,
        "Destination status: {:?}",
        report.destination_status
    )?;

    writeln!(output, "Files: {}", report.planned_files)?;

    writeln!(output, "Directories: {}", report.planned_directories)?;

    writeln!(output, "Required bytes: {}", report.space.required_bytes)?;

    writeln!(output, "Available bytes: {}", report.space.available_bytes)?;

    writeln!(output, "Reserved bytes: {}", report.space.reserved_bytes)?;

    writeln!(output, "Missing bytes: {}", report.space.missing_bytes())?;

    writeln!(output, "Integrity: {:?}", report.archive.integrity)?;

    writeln!(
        output,
        "Can attempt extraction: {}",
        report.can_attempt_extraction()
    )?;

    writeln!(output, "No files were created.")?;

    if report.can_attempt_extraction() {
        Ok(EXIT_SUCCESS)
    } else {
        Ok(EXIT_FAILURE)
    }
}

fn run_advise(args: &[OsString], output: &mut impl Write, limits: ArchiveLimits) -> io::Result<u8> {
    if args.len() < 2 {
        return Err(usage("Usage: archive advise <goal> <source>..."));
    }

    let goal = match args[0].to_str() {
        Some("compatibility") => CompressionGoal::Compatibility,
        Some("speed") => CompressionGoal::Speed,
        Some("smallest") => CompressionGoal::SmallestSize,
        Some("unix") => CompressionGoal::UnixCompatibility,

        _ => {
            return Err(usage("Unsupported compression goal"));
        }
    };

    let sources: Vec<PathBuf> = args[1..]
        .iter()
        .map(|arg| PathBuf::from(arg.as_os_str()))
        .collect();

    let advice = advise_compression(&sources, goal, limits)?;

    writeln!(output, "Compression advice")?;
    writeln!(output, "Format: {}", advice.format.extension())?;
    writeln!(output, "Compression: {:?}", advice.compression)?;
    writeln!(output, "Original bytes: {}", advice.original_bytes)?;

    writeln!(
        output,
        "Estimated payload bytes: {}",
        advice.estimated_payload_bytes
    )?;

    writeln!(
        output,
        "Estimated saved bytes: {}",
        advice.estimated_saved_bytes()
    )?;

    writeln!(output, "Sampled files: {}", advice.sampled_files)?;
    writeln!(output, "Sampled bytes: {}", advice.sampled_bytes)?;
    writeln!(output, "Represented bytes: {}", advice.represented_bytes)?;

    if let Some(percent) = advice.estimated_savings_percent() {
        writeln!(output, "Estimated savings: {percent:.2}%")?;
    }

    writeln!(
        output,
        "Expansion policy fallback: {}",
        advice.expansion_policy_fallback
    )?;

    writeln!(output, "Estimates exclude archive headers and metadata.")?;

    Ok(EXIT_SUCCESS)
}

pub(super) fn run(
    command: &str,
    args: &[OsString],
    output: &mut impl Write,
    limits: ArchiveLimits,
) -> io::Result<u8> {
    match command {
        "diff" => run_diff(args, output, limits, false),

        "deep-diff" => run_diff(args, output, limits, true),

        "manifest-create" => run_manifest_create(args, output, limits),

        "manifest-verify" => run_manifest_verify(args, output, limits),

        "xray" => run_xray(args, output, limits),

        "simulate" => run_simulate(args, output, limits),

        "advise" => run_advise(args, output, limits),

        _ => Err(usage("Unknown archive command")),
    }
}
