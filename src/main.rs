use fileworks::VERSION;
use fileworks::core::comparison::{ComparisonResult, compare_files};
use fileworks::core::duplicates::find_duplicates;
use fileworks::core::hashing::{HashAlgorithm, hash_file};
use fileworks::core::scanner::{ScanOptions, scan_with_options};
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;
use std::str::FromStr;

const HELP: &str = "\
FileWorks - Local file management and automation

USAGE:
    fileworks --help
    fileworks --version
    fileworks license <status|device|install>  (install reads a signed response from stdin)
    fileworks scan <PATH> [OPTIONS]
    fileworks hash <FILE> [--algorithm blake3|sha256]
    fileworks compare <FILE1> <FILE2>
    fileworks compare-studio --help
    fileworks duplicates <PATH>
    fileworks storage --help
    fileworks archive help [OPTIONS]
    fileworks delivery-view <ZIP> [RECEIPT_ID]

SCAN AND DUPLICATE OPTIONS:
    --max-depth <N>     Maximum directory depth
    --ext <EXT>         Filter by extension (repeatable)
    --min-size <BYTES>  Minimum file size
    --max-size <BYTES>  Maximum file size
    --exclude-hidden    Exclude hidden files and folders

SCAN ONLY:
    --list              List matching files

HASH AND DUPLICATE OPTIONS:
    --algorithm <NAME>  blake3 (default) or sha256

EXAMPLES:
    fileworks scan . --ext pdf --list
    fileworks hash document.pdf --algorithm sha256
    fileworks compare first.zip second.zip
    fileworks duplicates . --min-size 1024

EXIT CODES:
    0  Completed successfully
    1  Filesystem or processing error
    2  Invalid command or arguments
";

fn parse_number<T: FromStr>(value: Option<OsString>, flag: &str) -> Result<T, String> {
    value
        .and_then(|value| value.to_str()?.parse::<T>().ok())
        .ok_or_else(|| format!("{flag} requires a valid number"))
}

fn parse_algorithm(value: Option<OsString>) -> Result<HashAlgorithm, String> {
    match value.as_deref().and_then(|v| v.to_str()) {
        Some("blake3") => Ok(HashAlgorithm::Blake3),
        Some("sha256") => Ok(HashAlgorithm::Sha256),
        _ => Err("Expected algorithm blake3 or sha256".into()),
    }
}

fn parse_scan_options(
    mut args: impl Iterator<Item = OsString>,
    duplicates: bool,
) -> Result<(ScanOptions, bool, HashAlgorithm), String> {
    let mut options = ScanOptions::default();
    let mut list = false;
    let mut algorithm = HashAlgorithm::default();

    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--max-depth") => {
                options.max_depth = Some(parse_number(args.next(), "--max-depth")?);
            }
            Some("--min-size") => {
                options.min_size = Some(parse_number(args.next(), "--min-size")?);
            }
            Some("--max-size") => {
                options.max_size = Some(parse_number(args.next(), "--max-size")?);
            }
            Some("--ext") => {
                let value = args.next().ok_or("--ext requires an extension")?;

                let extension = value
                    .to_str()
                    .ok_or("Invalid extension")?
                    .trim_start_matches('.');

                if extension.is_empty()
                    || extension.starts_with('-')
                    || extension.contains('/')
                    || extension.contains('\\')
                {
                    return Err("Invalid extension".into());
                }

                options.extensions.push(extension.into());
            }
            Some("--exclude-hidden") => {
                options.include_hidden = false;
            }
            Some("--list") if !duplicates => {
                list = true;
            }
            Some("--algorithm") if duplicates => {
                algorithm = parse_algorithm(args.next())?;
            }
            _ => {
                return Err(format!("Unknown option: {}", flag.to_string_lossy()));
            }
        }
    }

    if options
        .min_size
        .zip(options.max_size)
        .is_some_and(|(min, max)| min > max)
    {
        return Err("Minimum size exceeds maximum size".into());
    }

    Ok((options, list, algorithm))
}

fn processing_error(error: std::io::Error) -> ExitCode {
    eprintln!("Operation failed: {error}");
    ExitCode::FAILURE
}

fn run_scan(mut args: impl Iterator<Item = OsString>) -> Result<ExitCode, String> {
    let root = args.next().ok_or("Missing directory path")?;

    if root == "--help" || root == "-h" {
        print!("{HELP}");
        return Ok(ExitCode::SUCCESS);
    }

    let root = PathBuf::from(root);
    let (options, list, _) = parse_scan_options(args, false)?;

    let result = match scan_with_options(&root, &options) {
        Ok(result) => result,
        Err(error) => return Ok(processing_error(error)),
    };

    println!("FileWorks {VERSION}");
    println!("Directory: {:?}", root);
    println!("Files: {}", result.file_count());
    println!("Directories: {}", result.directory_count);
    println!("Total size: {} bytes", result.total_size);
    println!("Filtered: {}", result.filtered_entries);
    println!("Skipped: {}", result.skipped_entries.len());
    println!("Errors: {}", result.errors.len());

    if list {
        println!("\nMatching files:");

        for file in &result.files {
            println!("{}\t{:?}", file.size, file.path);
        }
    }

    for error in &result.errors {
        eprintln!("{:?}: {}", error.path, error.message);
    }

    if result.errors.is_empty() {
        Ok(ExitCode::SUCCESS)
    } else {
        eprintln!("Scan completed with errors.");
        Ok(ExitCode::FAILURE)
    }
}

fn run_hash(mut args: impl Iterator<Item = OsString>) -> Result<ExitCode, String> {
    let path = args.next().ok_or("Missing file path")?;

    if path == "--help" || path == "-h" {
        print!("{HELP}");
        return Ok(ExitCode::SUCCESS);
    }

    let path = PathBuf::from(path);
    let mut algorithm = HashAlgorithm::default();

    if let Some(flag) = args.next() {
        if flag != "--algorithm" {
            return Err("Unknown hash option".into());
        }

        algorithm = parse_algorithm(args.next())?;
    }

    if args.next().is_some() {
        return Err("Unexpected hash arguments".into());
    }

    match hash_file(&path, algorithm) {
        Ok(hash) => {
            println!("Algorithm: {}", algorithm.name());
            println!("Hash: {hash}");
            println!("File: {:?}", path);
            Ok(ExitCode::SUCCESS)
        }
        Err(error) => Ok(processing_error(error)),
    }
}

fn run_compare(mut args: impl Iterator<Item = OsString>) -> Result<ExitCode, String> {
    let first = args.next().ok_or("Missing first file")?;

    if first == "--help" || first == "-h" {
        print!("{HELP}");
        return Ok(ExitCode::SUCCESS);
    }

    let second = args.next().ok_or("Missing second file")?;

    if args.next().is_some() {
        return Err("Unexpected comparison arguments".into());
    }

    let first = PathBuf::from(first);
    let second = PathBuf::from(second);

    match compare_files(&first, &second) {
        Ok(result) => {
            println!("First file: {:?}", first);
            println!("Second file: {:?}", second);

            match result {
                ComparisonResult::Identical => {
                    println!("Result: Identical");
                }
                ComparisonResult::Different => {
                    println!("Result: Different");
                }
            }

            Ok(ExitCode::SUCCESS)
        }
        Err(error) => Ok(processing_error(error)),
    }
}

fn run_duplicates(mut args: impl Iterator<Item = OsString>) -> Result<ExitCode, String> {
    let root = args.next().ok_or("Missing directory path")?;

    if root == "--help" || root == "-h" {
        print!("{HELP}");
        return Ok(ExitCode::SUCCESS);
    }

    let root = PathBuf::from(root);
    let (options, _, algorithm) = parse_scan_options(args, true)?;

    let report = match find_duplicates(&root, &options, algorithm) {
        Ok(report) => report,
        Err(error) => return Ok(processing_error(error)),
    };

    println!("FileWorks {VERSION}");
    println!("Directory: {:?}", root);
    println!("Algorithm: {}", algorithm.name());
    println!("Scanned files: {}", report.scanned_files);
    println!("Candidate files: {}", report.candidate_files);
    println!("Hashed files: {}", report.hashed_files);
    println!("Duplicate groups: {}", report.groups.len());
    println!("Redundant paths: {}", report.redundant_files());
    println!(
        "Redundant logical size: {} bytes",
        report.logical_redundant_bytes()
    );
    println!("Filtered: {}", report.filtered_entries);
    println!("Skipped: {}", report.skipped_entries);
    println!("Errors: {}", report.errors.len());

    for (index, group) in report.groups.iter().enumerate() {
        println!("\nGroup {}:", index + 1);
        println!("Size: {} bytes", group.size);
        println!("Hash: {}", group.hash);

        for path in &group.paths {
            println!("  {:?}", path);
        }
    }

    for error in &report.errors {
        eprintln!("{:?}: {}", error.path, error.message);
    }

    println!("\nNo files were modified or deleted.");

    if report.errors.is_empty() {
        Ok(ExitCode::SUCCESS)
    } else {
        eprintln!("Duplicate search completed with errors.");
        Ok(ExitCode::FAILURE)
    }
}

fn run() -> Result<ExitCode, String> {
    let mut args = std::env::args_os().skip(1);

    let Some(command) = args.next() else {
        print!("{HELP}");
        return Ok(ExitCode::SUCCESS);
    };

    match command.to_str() {
        Some("--help") | Some("-h") => {
            print!("{HELP}");
            Ok(ExitCode::SUCCESS)
        }
        Some("--version") | Some("-V") => {
            println!("FileWorks {VERSION}");
            Ok(ExitCode::SUCCESS)
        }
        Some("license") => {
            use fileworks::license;
            use std::io::Read;
            let action = args.next();
            if args.next().is_some() {
                return Err("Unexpected license argument".into());
            }
            match action.as_deref().and_then(|s| s.to_str()) {
                Some("status") => println!("{}", license::status()),
                Some("device") => println!("{}", license::device()?),
                Some("install") => {
                    let mut input = String::new();
                    std::io::stdin()
                        .take(515)
                        .read_to_string(&mut input)
                        .map_err(|_| "Invalid license input")?;
                    if input.len() > 514 {
                        return Err("Oversized license input".into());
                    }
                    println!("{:?}", license::install(input.trim())?);
                }
                _ => return Err("Expected license status, device or install".into()),
            }
            Ok(ExitCode::SUCCESS)
        }
        Some("scan") => run_scan(args),
        Some("hash") => run_hash(args),
        Some("compare") => run_compare(args),
        Some("duplicates") => run_duplicates(args),
        Some("compare-studio") => compare_cli::run(args),
        Some("storage") => storage_cli::run(args),
        Some("delivery-view") => run_delivery_view(args),
        _ => Err(format!("Unknown command: {}", command.to_string_lossy())),
    }
}

fn run_delivery_view(mut args: impl Iterator<Item = OsString>) -> Result<ExitCode, String> {
    use fileworks::modules::delivery_guard::verify_delivery;
    use std::sync::atomic::AtomicBool;

    let path = args.next().ok_or("Expected a delivery ZIP path")?;
    let id = args
        .next()
        .map(|value| value.into_string().map_err(|_| "Invalid receipt ID"))
        .transpose()?;
    if args.next().is_some() {
        return Err("Usage: fileworks delivery-view <ZIP> [RECEIPT_ID]".into());
    }
    match verify_delivery(&PathBuf::from(path), id.as_deref(), &AtomicBool::new(false)) {
        Ok(view) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&view).map_err(|err| err.to_string())?
            );
            Ok(if view.verified() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
        Err(err) => {
            eprintln!(
                "Delivery verification failed: {}",
                err.to_string().escape_debug()
            );
            Ok(ExitCode::FAILURE)
        }
    }
}

fn archive_exit_code() -> Option<std::process::ExitCode> {
    use fileworks::core::archive::cli::{
        EXIT_FAILURE, EXIT_USAGE, is_usage_error, run_archive_cli,
    };

    use std::ffi::OsStr;
    use std::io::Write;

    let mut args = std::env::args_os().skip(1);

    if args.next().as_deref() != Some(OsStr::new("archive")) {
        return None;
    }

    let args: Vec<_> = args.collect();

    let stdout = std::io::stdout();
    let mut output = stdout.lock();

    let result = run_archive_cli(&args, &mut output).and_then(|code| {
        output.flush()?;
        Ok(code)
    });

    drop(output);

    let code = match result {
        Ok(code) => code,

        Err(error) => {
            eprintln!("Archive error: {}", error.to_string().escape_debug());

            if is_usage_error(&error) {
                EXIT_USAGE
            } else {
                EXIT_FAILURE
            }
        }
    };

    Some(std::process::ExitCode::from(code))
}

fn main() -> ExitCode {
    if fileworks::license::integrity::check().is_err() {
        eprintln!("FileWorks integrity check failed. Reinstall from a verified release.");
        return ExitCode::FAILURE;
    }
    if matches!(
        std::env::args_os()
            .nth(1)
            .as_deref()
            .and_then(|v| v.to_str()),
        Some("compare-studio" | "ops" | "license")
    ) {
        let _ = fileworks::license::online::refresh(false);
    }
    if let Some(code) = archive_exit_code() {
        return code;
    }

    if let Some(code) = ops_cli::dispatch() {
        std::process::exit(code);
    }

    match run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("Error: {error}");
            eprintln!("Use --help for usage information.");
            ExitCode::from(2)
        }
    }
}

mod ops_cli;

mod compare_cli;
mod storage_cli;
