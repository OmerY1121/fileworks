use fileworks::core::compare_merge::{CompareRequest, TextDetail, TextWhitespace, run_comparison};
use fileworks::core::storage::ScanCancellation;
use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

const HELP: &str = "Usage: fileworks compare-studio <file|binary|folder|rename|text|json|csv|image> <LEFT> <RIGHT>\n       fileworks compare-studio inspect-volumes <CENTRAL_CHECKPOINT>\n       fileworks compare-studio sync-volumes <SOURCE> <DESTINATION> <CENTRAL_BACKUP_FOLDER> <ADDITIONAL_BACKUP_FOLDER>...\n       fileworks compare-studio <retain-output|restore-volume-original> <CENTRAL_CHECKPOINT> <RETENTION_CHECKPOINT> <INDEX> <DESTINATION>\nMulti-volume sync requires review and explicit confirmation. Comparison and inspection are read-only; outputs JSON. Exit 0: completed, 1: processing error, 2: invalid usage. Differences are not errors.\n";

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
    if kind == "inspect-volumes" {
        use fileworks::core::compare_merge::{CompareContext, CompareOptions, MergeCheckpoint};
        if args.next().is_some() {
            return Err(HELP.into());
        }
        let mut ctx = CompareContext::new(CompareOptions::default(), ScanCancellation::new());
        return match MergeCheckpoint::inspect_multi_volume(&left, &mut ctx) {
            Ok(report) => {
                let mut stdout = std::io::stdout().lock();
                serde_json::to_writer(&mut stdout, &report).map_err(|error| error.to_string())?;
                writeln!(stdout).map_err(|error| error.to_string())?;
                Ok(ExitCode::SUCCESS)
            }
            Err(error) => {
                eprintln!(
                    "Checkpoint inspection failed: {}",
                    error.to_string().escape_debug()
                );
                Ok(ExitCode::FAILURE)
            }
        };
    }
    let right = absolute(args.next())?;
    if kind == "retain-output" || kind == "restore-volume-original" {
        use fileworks::core::compare_merge::{CompareContext, CompareOptions, MergeCheckpoint};
        let index = args
            .next()
            .and_then(|value| value.into_string().ok())
            .and_then(|value| value.parse::<usize>().ok())
            .ok_or(HELP)?;
        let destination = absolute(args.next())?;
        if args.next().is_some() {
            return Err(HELP.into());
        }
        let mut ctx = CompareContext::new(CompareOptions::default(), ScanCancellation::new());
        println!(
            "Action {kind:?}, operation {index}, destination {destination:?}, central {left:?}, retention {right:?}. Stop other writers and type RECOVER to proceed."
        );
        let mut answer = String::new();
        std::io::stdin()
            .read_line(&mut answer)
            .map_err(|e| e.to_string())?;
        if answer.trim() != "RECOVER" {
            println!("Cancelled.");
            return Ok(ExitCode::SUCCESS);
        }
        let result = if kind == "retain-output" {
            MergeCheckpoint::retain_interrupted_output(&left, &right, index, &destination, &mut ctx)
                .map(|saved| format!("Retained at {saved:?}"))
        } else {
            MergeCheckpoint::restore_multi_volume_preserving_replacement(
                &left,
                &right,
                index,
                &destination,
                &mut ctx,
            )
            .map(|outcome| format!("{outcome:?}"))
        };
        return match result {
            Ok(message) => {
                println!("{message}");
                Ok(ExitCode::SUCCESS)
            }
            Err(error) => {
                eprintln!("Recovery error: {}", error.to_string().escape_debug());
                Ok(ExitCode::FAILURE)
            }
        };
    }
    if kind == "sync-volumes" {
        let central = absolute(args.next())?;
        let volumes = args
            .map(|path| absolute(Some(path)))
            .collect::<Result<Vec<_>, _>>()?;
        if volumes.is_empty() || volumes.len() > 31 {
            return Err(HELP.into());
        }
        if let Err(error) = fileworks::license::Feature::Studio.require() {
            eprintln!("{error}");
            return Ok(ExitCode::FAILURE);
        }
        if let Err(error) = sync_volumes(left, right, central, volumes) {
            eprintln!("Multi-volume sync: {}", error.escape_debug());
            return Ok(ExitCode::FAILURE);
        }
        return Ok(ExitCode::SUCCESS);
    }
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
    if !matches!(request, CompareRequest::File { .. })
        && let Err(error) = fileworks::license::Feature::Studio.require()
    {
        eprintln!("{error}");
        return Ok(ExitCode::FAILURE);
    }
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

fn sync_volumes(
    source: PathBuf,
    destination: PathBuf,
    central: PathBuf,
    volumes: Vec<PathBuf>,
) -> Result<(), String> {
    use fileworks::core::compare_merge::*;
    let mut ctx = CompareContext::new(CompareOptions::default(), ScanCancellation::new());
    let preview = preview_folder_sync(
        &source,
        &destination,
        None,
        SyncOptions::default(),
        &mut ctx,
    )
    .map_err(|e| e.to_string())?;
    let plan = prepare_sync_plan(&preview, None, &mut ctx).map_err(|e| e.to_string())?;
    println!(
        "{}",
        serde_json::to_string_pretty(plan.operations()).map_err(|e| e.to_string())?
    );
    if plan.operations().is_empty() {
        return Ok(());
    }
    println!(
        "Checkpoints: {central:?}, {volumes:?}. Stop other writers. Type APPLY to execute these operations."
    );
    let mut answer = String::new();
    std::io::stdin()
        .read_line(&mut answer)
        .map_err(|e| e.to_string())?;
    if answer.trim() != "APPLY" {
        println!("Cancelled.");
        return Ok(());
    }
    let checkpoint = prepare_multi_volume_checkpoint(plan.approve(), &central, &volumes, &mut ctx)
        .map_err(|e| e.to_string())?;
    let directory = checkpoint.directory().to_owned();
    println!("Checkpoint: {directory:?}");
    let mut receipt = checkpoint
        .execute_multi_volume_preserving_originals(&mut ctx)
        .map_err(|e| e.to_string())?;
    if let Some(failure) = receipt.failure() {
        eprintln!("Execution incomplete: {failure}");
    }
    println!("Type ROLLBACK to undo this session or press Enter to retain the current result.");
    answer.clear();
    std::io::stdin()
        .read_line(&mut answer)
        .map_err(|e| e.to_string())?;
    if answer.trim() == "ROLLBACK" {
        receipt.rollback(&mut ctx).map_err(|e| e.to_string())?;
        println!("Rollback complete.");
    }
    if let Some(error) = receipt.failure() {
        return Err(error.to_string());
    }
    Ok(())
}
