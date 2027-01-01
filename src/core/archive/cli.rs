mod advanced;

use super::content::hash_archive;
use super::detection::detect_archive;
use super::gzip_io::{create_gzip, extract_gzip, inspect_gzip, verify_gzip};
use super::inspection::ArchiveReport;
use super::manifest::encode_hash;
use super::tar_extract::{extract_tar, inspect_tar, verify_tar};
use super::tar_io::create_tar;
use super::zip_extract::{extract_zip, inspect_zip, verify_zip};
use super::zip_io::{CompressionLevel, create_zip};
use super::{ArchiveFormat, ArchiveLimits};

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub const EXIT_SUCCESS: u8 = 0;
pub const EXIT_FAILURE: u8 = 1;
pub const EXIT_USAGE: u8 = 2;
pub const EXIT_DIFFERENCES: u8 = 3;

pub const HELP: &str = "\
Fileonaut Archive

Usage:
  fileonaut archive create <format> <level> <output> <source>...
  fileonaut archive extract <archive> <destination>
  fileonaut archive inspect <archive>
  fileonaut archive verify <archive>
  fileonaut archive hash <archive>
  fileonaut archive diff <left> <right>
  fileonaut archive deep-diff <left> <right>
  fileonaut archive manifest-create <archive> [output]
  fileonaut archive manifest-verify <archive> <manifest>
  fileonaut archive xray <archive> [--verify]
  fileonaut archive simulate <archive> <destination>
  fileonaut archive advise <goal> <source>...
  fileonaut archive help

Formats:
  zip, tar, tar.gz, gz

Compression levels:
  store, fast, balanced, maximum

Compression goals:
  compatibility, speed, smallest, unix

Exit codes:
  0  Successful operation
  1  Operation failed
  2  Invalid arguments
  3  Differences detected
";

#[derive(Debug)]
struct UsageError(String);

impl std::fmt::Display for UsageError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for UsageError {}

fn usage(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, UsageError(message.to_owned()))
}

pub fn is_usage_error(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(|cause| cause.is::<UsageError>())
}

fn parse_format(value: &str) -> io::Result<ArchiveFormat> {
    match value {
        "zip" => Ok(ArchiveFormat::Zip),
        "tar" => Ok(ArchiveFormat::Tar),
        "tar.gz" | "tgz" => Ok(ArchiveFormat::TarGz),
        "gz" | "gzip" => Ok(ArchiveFormat::Gzip),
        _ => Err(usage("Unsupported archive format")),
    }
}

fn parse_level(value: &str) -> io::Result<CompressionLevel> {
    match value {
        "store" => Ok(CompressionLevel::Store),
        "fast" => Ok(CompressionLevel::Fast),
        "balanced" => Ok(CompressionLevel::Balanced),
        "maximum" => Ok(CompressionLevel::Maximum),
        _ => Err(usage("Unsupported compression level")),
    }
}

fn require_count(args: &[OsString], expected: usize, message: &str) -> io::Result<()> {
    if args.len() != expected {
        return Err(usage(message));
    }

    Ok(())
}

fn detect_format(source: &Path) -> io::Result<ArchiveFormat> {
    detect_archive(source)?
        .content
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Unrecognized archive format"))
}

fn read_report(source: &Path, verify: bool, limits: ArchiveLimits) -> io::Result<ArchiveReport> {
    match (detect_format(source)?, verify) {
        (ArchiveFormat::Zip, false) => inspect_zip(source, limits),
        (ArchiveFormat::Zip, true) => verify_zip(source, limits),
        (format @ (ArchiveFormat::Tar | ArchiveFormat::TarGz), false) => {
            inspect_tar(source, format, limits)
        }
        (format @ (ArchiveFormat::Tar | ArchiveFormat::TarGz), true) => {
            verify_tar(source, format, limits)
        }
        (ArchiveFormat::Gzip, false) => inspect_gzip(source, limits),
        (ArchiveFormat::Gzip, true) => verify_gzip(source, limits),
    }
}

fn print_report(
    report: &ArchiveReport,
    output: &mut impl Write,
    list_entries: bool,
) -> io::Result<()> {
    writeln!(output, "Format: {}", report.format.extension())?;
    writeln!(output, "Archive bytes: {}", report.archive_bytes)?;
    writeln!(output, "Original bytes: {}", report.total_bytes)?;
    writeln!(output, "Files: {}", report.file_count())?;
    writeln!(output, "Directories: {}", report.directory_count())?;
    writeln!(output, "Integrity: {:?}", report.integrity)?;

    if list_entries {
        for entry in &report.entries {
            writeln!(
                output,
                "{}\t{}\t{:?}",
                if entry.directory { "DIR" } else { "FILE" },
                entry.original_bytes,
                entry.name,
            )?;
        }
    }

    Ok(())
}

fn run_create(args: &[OsString], output: &mut impl Write, limits: ArchiveLimits) -> io::Result<()> {
    if args.len() < 4 {
        return Err(usage(
            "Usage: archive create <format> <level> <output> <source>...",
        ));
    }

    let format = parse_format(
        args[0]
            .to_str()
            .ok_or_else(|| usage("Invalid format argument"))?,
    )?;

    let level = parse_level(
        args[1]
            .to_str()
            .ok_or_else(|| usage("Invalid compression level"))?,
    )?;

    let destination = Path::new(&args[2]);

    let sources: Vec<PathBuf> = args[3..]
        .iter()
        .map(|arg| PathBuf::from(arg.as_os_str()))
        .collect();

    if format == ArchiveFormat::Gzip && sources.len() != 1 {
        return Err(usage("GZIP requires exactly one source file"));
    }

    if format == ArchiveFormat::Tar && level != CompressionLevel::Store {
        return Err(usage("Uncompressed TAR requires the store level"));
    }

    let result = match format {
        ArchiveFormat::Zip => create_zip(&sources, destination, level, limits)?,
        ArchiveFormat::Tar | ArchiveFormat::TarGz => {
            create_tar(&sources, destination, format, level, limits)?
        }
        ArchiveFormat::Gzip => create_gzip(&sources[0], destination, level, limits)?,
    };

    writeln!(output, "Archive created")?;
    writeln!(output, "Destination: {:?}", result.destination)?;
    writeln!(output, "Entries: {}", result.entries)?;
    writeln!(output, "Original bytes: {}", result.original_bytes)?;
    writeln!(output, "Archive bytes: {}", result.archive_bytes)?;

    Ok(())
}

fn run_extract(
    args: &[OsString],
    output: &mut impl Write,
    limits: ArchiveLimits,
) -> io::Result<()> {
    require_count(args, 2, "Usage: archive extract <archive> <destination>")?;

    let source = Path::new(&args[0]);
    let destination = Path::new(&args[1]);

    match detect_format(source)? {
        ArchiveFormat::Zip => {
            extract_zip(source, destination, limits)?;
        }

        format @ (ArchiveFormat::Tar | ArchiveFormat::TarGz) => {
            extract_tar(source, destination, format, limits)?;
        }

        ArchiveFormat::Gzip => {
            extract_gzip(source, destination, limits)?;
        }
    }

    writeln!(output, "Extraction completed")?;
    writeln!(output, "Destination: {destination:?}")?;

    Ok(())
}

pub fn run_archive_cli(args: &[OsString], output: &mut impl Write) -> io::Result<u8> {
    let Some((command, args)) = args.split_first() else {
        write!(output, "{HELP}")?;
        return Ok(EXIT_SUCCESS);
    };

    let command = command
        .to_str()
        .ok_or_else(|| usage("Invalid archive command"))?;

    let limits = ArchiveLimits::default();

    match command {
        "help" | "--help" | "-h" => {
            require_count(args, 0, "Usage: archive help")?;
            write!(output, "{HELP}")?;
        }

        "create" => {
            run_create(args, output, limits)?;
        }

        "extract" => {
            run_extract(args, output, limits)?;
        }

        "inspect" | "verify" => {
            require_count(args, 1, "Expected exactly one archive path")?;

            let report = read_report(Path::new(&args[0]), command == "verify", limits)?;

            print_report(&report, output, command == "inspect")?;
        }

        "hash" => {
            require_count(args, 1, "Usage: archive hash <archive>")?;

            let report = hash_archive(Path::new(&args[0]), limits)?;

            for (name, hash) in &report.hashes {
                writeln!(output, "{}  {:?}", encode_hash(hash), name,)?;
            }
        }

        _ => {
            return advanced::run(command, args, output, limits);
        }
    }

    Ok(EXIT_SUCCESS)
}

#[cfg(test)]
mod tests;
