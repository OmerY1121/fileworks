use fileworks::VERSION;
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
    fileworks scan <PATH> [OPTIONS]

SCAN OPTIONS:
    --max-depth <N>     Maximum directory depth
    --ext <EXT>         Filter by extension (repeatable)
    --min-size <BYTES>  Minimum file size
    --max-size <BYTES>  Maximum file size
    --exclude-hidden    Exclude hidden files and folders
    --list              List matching files

EXAMPLES:
    fileworks scan .
    fileworks scan . --max-depth 2
    fileworks scan . --ext pdf --ext txt
    fileworks scan . --min-size 1024 --list
";

fn parse_number<T: FromStr>(value: Option<OsString>, flag: &str) -> Result<T, String> {
    value
        .and_then(|value| value.to_str()?.parse::<T>().ok())
        .ok_or_else(|| format!("{flag} requires a valid number"))
}

fn run_scan(mut args: impl Iterator<Item = OsString>) -> Result<ExitCode, String> {
    let root = args.next().ok_or("Missing directory path")?;

    if root == "--help" || root == "-h" {
        print!("{HELP}");
        return Ok(ExitCode::SUCCESS);
    }

    let root = PathBuf::from(root);
    let mut options = ScanOptions::default();
    let mut list = false;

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
            Some("--list") => {
                list = true;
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

    let result = match scan_with_options(&root, &options) {
        Ok(result) => result,
        Err(error) => {
            eprintln!("Scan failed: {error}");
            return Ok(ExitCode::FAILURE);
        }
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

fn run() -> Result<ExitCode, String> {
    let mut args = std::env::args_os().skip(1);

    match args.next().as_deref().and_then(|v| v.to_str()) {
        None | Some("--help") | Some("-h") => {
            print!("{HELP}");
            Ok(ExitCode::SUCCESS)
        }
        Some("--version") | Some("-V") => {
            println!("FileWorks {VERSION}");
            Ok(ExitCode::SUCCESS)
        }
        Some("scan") => run_scan(args),
        Some(command) => Err(format!("Unknown command: {command}")),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("Error: {error}");
            eprintln!("Use --help for usage information.");
            ExitCode::from(2)
        }
    }
}
