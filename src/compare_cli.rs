use fileworks::core::compare_merge::{CompareRequest, TextDetail, TextWhitespace, run_comparison};
use fileworks::core::storage::ScanCancellation;
use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

const HELP: &str = "Usage: fileworks compare-studio <file|binary|folder|rename|text|json|csv|image> <LEFT> <RIGHT>\nRead-only comparison; outputs JSON. Exit 0: completed, 1: processing error, 2: invalid usage. Differences are not errors.\n";

pub fn run(args: impl Iterator<Item = OsString>) -> Result<ExitCode, String> {
    let mut args = args;
    let kind = args.next().ok_or(HELP)?;
    if kind == "--help" || kind == "-h" {
        if args.next().is_some() {
            return Err(HELP.into());
        }
        print!("{HELP}");
        return Ok(ExitCode::SUCCESS);
    }
    let absolute = |arg: Option<OsString>| -> Result<PathBuf, String> {
        let path = PathBuf::from(arg.ok_or(HELP)?);
        if path.as_os_str().is_empty() {
            return Err(HELP.into());
        }
        std::path::absolute(path).map_err(|e| e.to_string())
    };
    let left = absolute(args.next())?;
    let right = absolute(args.next())?;
    if args.next().is_some() {
        return Err(HELP.into());
    }
    let request = match kind.to_str() {
        Some("file") => CompareRequest::File {
            left,
            right,
            metadata: false,
        },
        Some("binary") => CompareRequest::Binary { left, right },
        Some("folder") => CompareRequest::Folder {
            left,
            right,
            metadata: false,
        },
        Some("rename") => CompareRequest::Rename { left, right },
        Some("text") => CompareRequest::Text {
            left,
            right,
            whitespace: TextWhitespace::Exact,
            ignore_line_endings: false,
            detail: TextDetail::None,
        },
        Some("json") => CompareRequest::Json { left, right },
        Some("csv") => CompareRequest::Csv {
            left,
            right,
            key_columns: Vec::new(),
        },
        Some("image") => CompareRequest::Image {
            left,
            right,
            difference_map: false,
        },
        _ => return Err(HELP.into()),
    };
    request.validate()?;
    match run_comparison(request, ScanCancellation::new()) {
        Ok(output) => {
            let mut stdout = std::io::stdout().lock();
            if writeln!(stdout, "{output}")
                .and_then(|()| stdout.flush())
                .is_err()
            {
                return Ok(ExitCode::FAILURE);
            }
            Ok(ExitCode::SUCCESS)
        }
        Err(error) => {
            eprintln!("Comparison error: {}", error.escape_debug());
            Ok(ExitCode::FAILURE)
        }
    }
}
