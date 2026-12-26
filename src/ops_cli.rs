use fileworks::core::journal::Journal;
use fileworks::core::operations::ConflictPolicy;
use fileworks::core::tracked::{TrackedOperation, tracked_move};
use fileworks::core::{
    batch, conflicts, directory_move, move_finalize, moving, overwrite_undo, recovery, undo,
};
use std::ffi::OsString;
use std::fmt::Debug;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

const HELP: &str = "\
FileWorks operations

Usage:
  fileworks ops [--dry-run] COMMAND JOURNAL ARGUMENTS

Commands:
  copy JOURNAL SOURCE DEST [reject|skip|rename]
  copy JOURNAL SOURCE DEST overwrite BACKUP
  move JOURNAL SOURCE DEST
  copy-dir JOURNAL SOURCE DEST
  move-dir JOURNAL SOURCE DEST
  copy-batch JOURNAL DEST SOURCE...
  move-batch JOURNAL DEST SOURCE...
  history JOURNAL
  recover JOURNAL ID
  inspect-overwrite JOURNAL ID
  undo-copy JOURNAL ID RECOVERY
  undo-move JOURNAL ID
  undo-overwrite JOURNAL ID RECOVERY
  finalize-move JOURNAL ID RECOVERY

Dry run prints the operation plan without executing it.
";

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn paths<const N: usize>(args: &[OsString]) -> io::Result<[&Path; N]> {
    if args.len() != N {
        return Err(invalid("Incorrect argument count"));
    }

    Ok(std::array::from_fn(|i| Path::new(&args[i])))
}

fn operation_id(value: &Path) -> io::Result<&str> {
    value
        .to_str()
        .ok_or_else(|| invalid("Invalid operation identifier"))
}

fn preview<T: Debug>(plan: &T, dry: bool) -> bool {
    if dry {
        println!("{plan:#?}");
    }

    dry
}

fn ensure(success: bool) -> io::Result<()> {
    if success {
        Ok(())
    } else {
        Err(io::Error::other("Operation incomplete; inspect the report"))
    }
}

fn tracked<T: Debug>(operation: TrackedOperation<T>) -> io::Result<T> {
    println!("Operation: {}", operation.operation_id);
    println!("{:#?}", operation.result);

    if let Some(error) = operation.journal_error {
        return Err(io::Error::other(format!(
            "Journal result could not be saved: {error}"
        )));
    }

    operation.result
}

fn validate_directory_move_journal(root: &Path, source: &Path) -> io::Result<()> {
    let root = std::path::absolute(root)?;
    let source = std::fs::canonicalize(source)?;

    for ancestor in root.ancestors() {
        match std::fs::canonicalize(ancestor) {
            Ok(resolved) => {
                let suffix = root.strip_prefix(ancestor).map_err(io::Error::other)?;

                if suffix
                    .components()
                    .any(|part| !matches!(part, std::path::Component::Normal(_)))
                {
                    return Err(invalid("Invalid journal path"));
                }

                if resolved.join(suffix).starts_with(&source) {
                    return Err(invalid("Journal must be outside the moved directory"));
                }

                return Ok(());
            }

            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                match std::fs::symlink_metadata(ancestor) {
                    Ok(_) => return Err(error),
                    Err(missing) if missing.kind() == io::ErrorKind::NotFound => {}
                    Err(other) => return Err(other),
                }
            }

            Err(error) => return Err(error),
        }
    }

    Err(invalid("Could not resolve journal path"))
}

fn run(args: &[OsString]) -> io::Result<()> {
    if args.is_empty() || args == [OsString::from("--help")] {
        println!("{HELP}");
        return Ok(());
    }

    let dry = args.first().is_some_and(|arg| arg == "--dry-run");

    let args = if dry { &args[1..] } else { args };

    let [command, root, rest @ ..] = args else {
        return Err(invalid("Missing command or journal path"));
    };

    let root = Path::new(root);

    let journal = || Journal::open(root);

    let existing = || {
        if !root.is_dir() {
            return Err(invalid("Journal directory not found"));
        }

        Journal::open(root)
    };

    match command.to_str() {
        Some("copy") => {
            use conflicts::CopyConflictPolicy as Policy;

            let [source, destination, options @ ..] = rest else {
                return Err(invalid("Missing copy paths"));
            };

            let policy = match options {
                [] => Policy::Reject,

                [value] => match value.to_str() {
                    Some("reject") => Policy::Reject,
                    Some("skip") => Policy::Skip,
                    Some("rename") => Policy::Rename,
                    _ => return Err(invalid("Unknown policy")),
                },

                [value, backup] if value == "overwrite" => Policy::Overwrite {
                    backup: PathBuf::from(backup),
                },

                _ => return Err(invalid("Invalid copy policy")),
            };

            let plan = conflicts::plan_copy_operation(source, destination, &policy)?;

            if !preview(&plan, dry) {
                match conflicts::execute_copy_operation(&journal()?, &plan)? {
                    conflicts::CopyOperationOutcome::Copied(op) => {
                        tracked(op)?;
                    }

                    conflicts::CopyOperationOutcome::Overwritten(report) => {
                        println!("{report:#?}");
                        ensure(report.succeeded() && report.recorded())?;
                    }

                    conflicts::CopyOperationOutcome::Skipped { .. } => {
                        println!("Skipped");
                    }
                }
            }
        }

        Some("move") => {
            let [source, destination] = paths(rest)?;

            let decision = moving::plan_move(source, destination, ConflictPolicy::Reject)?;

            let moving::MoveDecision::Planned(plan) = decision else {
                return Err(invalid("Move was skipped"));
            };

            if !preview(&plan, dry) {
                let outcome = tracked(tracked_move(&journal()?, &plan)?)?;

                ensure(matches!(outcome, moving::MoveOutcome::Moved(_)))?;
            }
        }

        Some("copy-dir") => {
            let [source, destination] = paths(rest)?;

            let plan = batch::plan_directory_copy(source, destination)?;

            if !preview(&plan, dry) {
                let report = batch::execute_tracked_batch_copy(
                    &journal()?,
                    &plan,
                    &AtomicBool::new(false),
                    |_, _| {},
                );

                println!("{report:#?}");
                ensure(report.completed())?;
            }
        }

        Some("move-dir") => {
            let [source, destination] = paths(rest)?;

            let plan = directory_move::plan_directory_move(source, destination)?;

            if !preview(&plan, dry) {
                validate_directory_move_journal(root, source)?;
                let history = journal()?;

                tracked(directory_move::execute_directory_move(&history, &plan)?)?;
            }
        }

        Some("copy-batch" | "move-batch") => {
            fileworks::license::Feature::Batch
                .require()
                .map_err(|msg| io::Error::new(io::ErrorKind::PermissionDenied, msg))?;
            let [destination, sources @ ..] = rest else {
                return Err(invalid("Missing batch paths"));
            };

            let sources: Vec<PathBuf> = sources.iter().map(PathBuf::from).collect();

            let destination = Path::new(destination);
            let cancel = AtomicBool::new(false);

            if command == "copy-batch" {
                let plan = batch::plan_batch_copy(&sources, destination)?;

                if !preview(&plan, dry) {
                    let report =
                        batch::execute_tracked_batch_copy(&journal()?, &plan, &cancel, |_, _| {});

                    println!("{report:#?}");
                    ensure(report.completed())?;
                }
            } else {
                let plan = batch::plan_batch_move(&sources, destination)?;

                if !preview(&plan, dry) {
                    let report = batch::execute_tracked_batch_move(&journal()?, &plan, &cancel);

                    println!("{report:#?}");
                    ensure(report.completed())?;
                }
            }
        }

        Some("history") => {
            paths::<0>(rest)?;

            for entry in existing()?.entries()? {
                println!("{entry:#?}");
            }
        }

        Some("recover") => {
            let [id] = paths(rest)?;

            let report = recovery::inspect_unresolved(&existing()?, operation_id(id)?)?;

            println!("{report:#?}");
        }

        Some("inspect-overwrite") => {
            let [id] = paths(rest)?;

            let report = overwrite_undo::inspect_overwrite(&existing()?, operation_id(id)?)?;

            println!("{report:#?}");
        }

        Some("undo-copy") => {
            let [id, target] = paths(rest)?;
            let history = existing()?;

            let plan = undo::plan_undo_copy(&history, operation_id(id)?, target)?;

            if !preview(&plan, dry) {
                tracked(undo::execute_undo_copy(&history, &plan)?)?;
            }
        }

        Some("undo-move") => {
            let [id] = paths(rest)?;
            let history = existing()?;

            let plan = undo::plan_undo_move(&history, operation_id(id)?)?;

            if !preview(&plan, dry) {
                tracked(undo::execute_undo_move(&history, &plan)?)?;
            }
        }

        Some("undo-overwrite") => {
            let [id, target] = paths(rest)?;
            let history = existing()?;

            let plan = overwrite_undo::plan_undo_overwrite(&history, operation_id(id)?, target)?;

            if !preview(&plan, dry) {
                let report = overwrite_undo::execute_undo_overwrite(&history, &plan)?;

                println!("{report:#?}");
                ensure(report.succeeded() && report.recorded())?;
            }
        }

        Some("finalize-move") => {
            let [id, target] = paths(rest)?;
            let history = existing()?;

            let plan = move_finalize::plan_move_finalization(&history, operation_id(id)?, target)?;

            if !preview(&plan, dry) {
                tracked(move_finalize::execute_move_finalization(&history, &plan)?)?;
            }
        }

        _ => return Err(invalid("Unknown operation command")),
    }

    Ok(())
}

pub fn dispatch() -> Option<i32> {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();

    if args.first().and_then(|arg| arg.to_str()) != Some("ops") {
        return None;
    }

    Some(match run(&args[1..]) {
        Ok(()) => 0,

        Err(error) => {
            eprintln!("FileWorks: {error}");
            1
        }
    })
}
