//! Read-only storage commands; never grant cleanup authority.
use fileonaut::core::hashing::HashAlgorithm;
use fileonaut::core::scanner::ScanOptions;
use fileonaut::core::storage::*;
use serde_json::{Value, json};
use std::ffi::OsString;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const MAX_ENTRIES: usize = 100_000;
const HELP: &str = "\
Fileonaut Storage Studio (read-only JSON reports)

USAGE:
    fileonaut storage volumes
    fileonaut storage capacity <VOLUME_ROOT>
    fileonaut storage analyze <PATH> [--max-entries N]
    fileonaut storage treemap <PATH> [--max-entries N]
    fileonaut storage duplicates <PATH> [--max-entries N]
    fileonaut storage photos <PATH> [--max-entries N]
    fileonaut storage health <PATH> [--max-entries N]

--max-entries: 1 to 100000 (default 100000).
Treemap: at most 64 tiles. Duplicate/photo commands report counts and logical sizes.
Health evaluates duplicate inventory; capacity evaluates a listed volume separately.
Paths in JSON are display strings, not lossless file references.
No files are moved or deleted. Reports are point-in-time and advisory.
Exit codes: 0 complete, 1 processing error or incomplete/unavailable report, 2 usage error.
";

fn scan_limits(args: &mut impl Iterator<Item = OsString>) -> Result<ScanLimits, String> {
    let mut limits = ScanLimits {
        max_visited_entries: NonZeroUsize::new(MAX_ENTRIES).unwrap(),
        ..ScanLimits::default()
    };
    if let Some(flag) = args.next() {
        if flag != "--max-entries" {
            return Err("Expected --max-entries".into());
        }
        limits.max_visited_entries = args
            .next()
            .and_then(|value| value.to_str()?.parse::<NonZeroUsize>().ok())
            .filter(|value| value.get() <= MAX_ENTRIES)
            .ok_or("--max-entries must be between 1 and 100000")?;
    }
    if args.next().is_some() {
        return Err("Unexpected storage arguments".into());
    }
    Ok(limits)
}

fn duplicate_report(root: &Path, limits: ScanLimits) -> std::io::Result<AdvancedDuplicateReport> {
    find_advanced_duplicates(
        &[root.to_path_buf()],
        &ScanOptions::default(),
        limits,
        HashAlgorithm::Blake3,
        &ScanCancellation::new(),
    )
}

fn advice_json(advice: &StorageAdvice) -> std::io::Result<Value> {
    let report = advice.export_json().map_err(std::io::Error::other)?;
    serde_json::from_str(&report).map_err(std::io::Error::other)
}

fn safe_scan_root(root: &Path) -> std::io::Result<PathBuf> {
    let absolute = std::path::absolute(root)?;
    for ancestor in absolute.ancestors().filter(|path| path.has_root()) {
        let metadata = std::fs::symlink_metadata(ancestor)?;
        #[cfg(windows)]
        let unsafe_attributes = {
            use std::os::windows::fs::MetadataExt;
            metadata.file_attributes() & (0x400 | 0x1000 | 0x40000 | 0x400000) != 0
        };
        #[cfg(not(windows))]
        let unsafe_attributes = false;
        if !metadata.is_dir() || metadata.file_type().is_symlink() || unsafe_attributes {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Unsafe storage directory or ancestor",
            ));
        }
    }
    // Duplicate reports canonicalize roots; use the same representation for health.
    std::fs::canonicalize(absolute)
}

fn scan(command: &str, root: &Path, limits: ScanLimits) -> std::io::Result<(Value, bool)> {
    let canonical = safe_scan_root(root)?;
    let root = canonical.as_path();
    let cancellation = ScanCancellation::new();
    match command {
        "analyze" | "treemap" | "health" => {
            let report = analyze_directory(root, limits, &cancellation)?;
            if command == "health" {
                let duplicates = duplicate_report(root, limits)?;
                let advice = build_storage_advice(
                    Err(AssessmentUnavailable::NotRequested),
                    assess_duplicate_health(&report, &duplicates),
                );
                return Ok((advice_json(&advice)?, advice.duplicates.is_ok()));
            }
            if command == "treemap" {
                let map = build_treemap(&report, &report.root, 64)?;
                let tiles: Vec<_> = map.tiles.iter().map(|tile| json!({
                    "path_display": tile.item.path.as_ref().map(|path| path.to_string_lossy()),
                    "kind": format!("{:?}", tile.item.kind),
                    "logical_bytes": tile.item.logical_bytes.to_string(),
                    "entry_count": tile.item.entry_count,
                    "rect": [tile.rect.x, tile.rect.y, tile.rect.width, tile.rect.height]
                })).collect();
                return Ok((
                    json!({"complete": map.complete, "logical_bytes": map.logical_bytes.to_string(),
                    "total_entries": map.total_entries, "grouped_entries": map.grouped_entries,
                    "zero_size_entries": map.zero_size_entries, "tiles": tiles}),
                    map.complete,
                ));
            }
            let categories: Vec<_> = report
                .categories
                .iter()
                .map(|item| {
                    json!({
                        "category": format!("{:?}", item.category), "file_count": item.file_count,
                        "logical_bytes": item.logical_bytes.to_string()
                    })
                })
                .collect();
            Ok((
                json!({"root_display": report.root.to_string_lossy(), "complete": report.complete,
                "completion": format!("{:?}", report.completion),
                "logical_bytes": report.progress.logical_bytes.to_string(),
                "file_count": report.files.len(), "directory_count": report.directories.len(),
                "empty_directory_count": report.empty_directories.len(), "errors": report.progress.errors,
                "skipped_entries": report.progress.skipped_entries, "categories": categories}),
                report.complete,
            ))
        }
        "duplicates" => {
            let report = duplicate_report(root, limits)?;
            Ok((
                json!({"complete": report.complete, "completion": format!("{:?}", report.completion),
                "algorithm": "blake3", "groups": report.groups.len(), "scanned_files": report.scanned_files,
                "independent_copies": report.groups.iter().map(|group| group.copies.len()).sum::<usize>(),
                "redundant_logical_bytes": report.redundant_logical_bytes().to_string(),
                "scan_errors": report.scan_errors, "skipped_entries": report.skipped_entries,
                "cleanup_authorization": false, "guaranteed_physical_savings": false}),
                report.complete,
            ))
        }
        "photos" => {
            let report =
                find_similar_photos(root, limits, PhotoSearchLimits::default(), &cancellation)?;
            let complete = report.is_complete();
            Ok((
                json!({"complete": complete, "scan_completion": format!("{:?}", report.scan_completion),
                "search_stop": format!("{:?}", report.search_stop), "photos": report.photos.len(),
                "matches": report.matches.len(), "decode_errors": report.decode_errors,
                "photo_limit_reached": report.photo_limit_reached, "cleanup_authorization": false}),
                complete,
            ))
        }
        _ => unreachable!("validated storage command"),
    }
}

fn volume_report(root: Option<&Path>) -> std::io::Result<(Value, bool)> {
    let volumes = list_volumes()?;
    if let Some(root) = root {
        let mut matching = volumes
            .iter()
            .filter(|volume| volume.root.as_path() == root);
        let volume = matching.next().ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "Volume root not listed; run storage volumes first",
            )
        })?;
        if matching.next().is_some() {
            return Err(std::io::Error::other("Ambiguous volume root"));
        }
        let info = probe_volume(volume)?;
        let advice = build_storage_advice(
            assess_capacity_health(&info.space),
            Err(AssessmentUnavailable::NotRequested),
        );
        return Ok((advice_json(&advice)?, advice.capacity.is_ok()));
    }
    let rows: Vec<_> = volumes.iter().map(|volume| json!({
        "root_display": volume.root.to_string_lossy(), "kind": format!("{:?}", volume.kind),
        "filesystem": volume.filesystem, "mount_id": volume.mount_id.map(|id| id.to_string()),
        "probe_supported": !matches!(volume.kind, VolumeKind::Network | VolumeKind::Optical)
    })).collect();
    Ok((json!({"volumes": rows}), true))
}

pub fn run(mut args: impl Iterator<Item = OsString>) -> Result<ExitCode, String> {
    let Some(command) = args.next() else {
        print!("{HELP}");
        return Ok(ExitCode::SUCCESS);
    };
    let command = command.to_str().ok_or("Invalid storage command")?;
    if matches!(command, "help" | "--help" | "-h") {
        if args.next().is_some() {
            return Err("Unexpected help arguments".into());
        }
        print!("{HELP}");
        return Ok(ExitCode::SUCCESS);
    }
    let result = if command == "volumes" {
        if args.next().is_some() {
            return Err("Unexpected volumes arguments".into());
        }
        volume_report(None)
    } else if matches!(
        command,
        "capacity" | "analyze" | "treemap" | "duplicates" | "photos" | "health"
    ) {
        let path = args.next().ok_or("Missing storage path")?;
        let path = if path == "--" {
            args.next().ok_or("Missing storage path")?
        } else {
            if path.to_str().is_some_and(|value| value.starts_with('-')) {
                return Err(
                    "Missing storage path; use -- before a path beginning with a dash".into(),
                );
            }
            path
        };
        let root = PathBuf::from(path);
        if root.as_os_str().is_empty() {
            return Err("Empty storage path".into());
        }
        if command == "capacity" {
            if args.next().is_some() {
                return Err("Unexpected capacity arguments".into());
            }
            volume_report(Some(&root))
        } else {
            let limits = scan_limits(&mut args)?;
            scan(command, &root, limits)
        }
    } else {
        return Err("Unknown storage command; use storage --help".into());
    };
    match result {
        Ok((value, complete)) => {
            println!("{value}");
            Ok(if complete {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
        Err(error) => {
            eprintln!(
                "Storage operation failed: {}",
                error.to_string().escape_debug()
            );
            Ok(ExitCode::FAILURE)
        }
    }
}
