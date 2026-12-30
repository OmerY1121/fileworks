use std::fs;
use std::process::Command;

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_fileworks"))
}

#[test]
fn operations_help_is_available() {
    let output = cli().args(["ops", "--help"]).output().unwrap();

    assert!(output.status.success());

    let text = String::from_utf8_lossy(&output.stdout);

    assert!(text.contains("copy-dir"));
    assert!(text.contains("undo-move"));
    assert!(text.contains("--dry-run"));
}

#[test]
fn dry_run_does_not_create_files_or_journal() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("source.txt");
    let target = fixture.path().join("target.txt");
    let history = fixture.path().join("history");

    fs::write(&source, b"abc").unwrap();

    let output = cli()
        .args(["ops", "--dry-run", "copy"])
        .arg(&history)
        .arg(&source)
        .arg(&target)
        .output()
        .unwrap();

    assert!(output.status.success());
    assert!(source.exists());
    assert!(!target.exists());
    assert!(!history.exists());
}

#[test]
fn cli_copies_and_records_history() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("source.txt");
    let target = fixture.path().join("target.txt");
    let history = fixture.path().join("history");

    fs::write(&source, b"abc").unwrap();

    let output = cli()
        .args(["ops", "copy"])
        .arg(&history)
        .arg(&source)
        .arg(&target)
        .output()
        .unwrap();

    assert!(output.status.success());
    assert_eq!(fs::read(target).unwrap(), b"abc");

    let output = cli()
        .args(["ops", "history"])
        .arg(&history)
        .output()
        .unwrap();

    assert!(output.status.success());

    assert!(String::from_utf8_lossy(&output.stdout).contains("Completed"));
}

#[test]
fn cli_rejects_existing_destination() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("source.txt");
    let target = fixture.path().join("target.txt");
    let history = fixture.path().join("history");

    fs::write(&source, b"new").unwrap();
    fs::write(&target, b"old").unwrap();

    let output = cli()
        .args(["ops", "copy"])
        .arg(&history)
        .arg(&source)
        .arg(&target)
        .output()
        .unwrap();

    assert!(!output.status.success());
    assert_eq!(fs::read(target).unwrap(), b"old");
}

#[test]
fn cli_rejects_unknown_operation() {
    let fixture = tempfile::tempdir().unwrap();
    let history = fixture.path().join("history");

    let output = cli()
        .args(["ops", "invalid-command"])
        .arg(&history)
        .output()
        .unwrap();

    assert!(!output.status.success());
    assert!(!history.exists());
}

#[test]
fn cli_move_and_undo_roundtrip() {
    use fileworks::core::journal::Journal;

    let fixture = tempfile::tempdir().unwrap();
    let history = fixture.path().join("history");
    let source = fixture.path().join("source.txt");
    let target = fixture.path().join("target.txt");

    fs::write(&source, b"abc").unwrap();

    let output = cli()
        .args(["ops", "move"])
        .arg(&history)
        .arg(&source)
        .arg(&target)
        .output()
        .unwrap();

    assert!(output.status.success(), "{output:?}");
    assert!(!source.exists());

    let entries = Journal::open(&history).unwrap().entries().unwrap();

    assert_eq!(entries.len(), 1);

    let output = cli()
        .args(["ops", "undo-move"])
        .arg(&history)
        .arg(&entries[0].start.id)
        .output()
        .unwrap();

    assert!(output.status.success(), "{output:?}");
    assert_eq!(fs::read(source).unwrap(), b"abc");
    assert!(!target.exists());
}

#[test]
fn cli_overwrite_and_undo_roundtrip() {
    use fileworks::core::journal::Journal;

    let fixture = tempfile::tempdir().unwrap();
    let history = fixture.path().join("history");
    let source = fixture.path().join("source.txt");
    let target = fixture.path().join("target.txt");
    let backup = fixture.path().join("backup.txt");
    let retained = fixture.path().join("retained.txt");

    fs::write(&source, b"new").unwrap();
    fs::write(&target, b"old").unwrap();

    let output = cli()
        .args(["ops", "copy"])
        .arg(&history)
        .arg(&source)
        .arg(&target)
        .arg("overwrite")
        .arg(&backup)
        .output()
        .unwrap();

    assert!(output.status.success(), "{output:?}");
    assert_eq!(fs::read(&target).unwrap(), b"new");
    assert_eq!(fs::read(&backup).unwrap(), b"old");

    let entries = Journal::open(&history).unwrap().entries().unwrap();

    assert_eq!(entries.len(), 1);

    let output = cli()
        .args(["ops", "undo-overwrite"])
        .arg(&history)
        .arg(&entries[0].start.id)
        .arg(&retained)
        .output()
        .unwrap();

    assert!(output.status.success(), "{output:?}");
    assert_eq!(fs::read(target).unwrap(), b"old");
    assert_eq!(fs::read(retained).unwrap(), b"new");
    assert_eq!(fs::read(source).unwrap(), b"new");
}

#[test]
fn cli_copies_and_moves_directory_tree() {
    let fixture = tempfile::tempdir().unwrap();
    let history = fixture.path().join("history");
    let source = fixture.path().join("source");
    let copied = fixture.path().join("copied");
    let moved = fixture.path().join("moved");

    fs::create_dir_all(source.join("nested")).unwrap();
    fs::write(source.join("nested/a.txt"), b"abc").unwrap();

    let output = cli()
        .args(["ops", "copy-dir"])
        .arg(&history)
        .arg(&source)
        .arg(&copied)
        .output()
        .unwrap();

    assert!(output.status.success(), "{output:?}");

    let output = cli()
        .args(["ops", "move-dir"])
        .arg(&history)
        .arg(&copied)
        .arg(&moved)
        .output()
        .unwrap();

    assert!(output.status.success(), "{output:?}");

    assert!(!copied.exists());
    assert!(source.exists());

    assert_eq!(fs::read(moved.join("nested/a.txt")).unwrap(), b"abc");
}

#[test]
fn cli_does_not_create_journal_inside_moved_directory() {
    let fixture = tempfile::tempdir().unwrap();
    let source = fixture.path().join("source");
    let target = fixture.path().join("target");
    let history = source.join("history/nested");

    fs::create_dir(&source).unwrap();

    let output = cli()
        .args(["ops", "move-dir"])
        .arg(&history)
        .arg(&source)
        .arg(&target)
        .output()
        .unwrap();

    assert!(!output.status.success());
    assert!(source.exists());
    assert!(!target.exists());
    assert!(!source.join("history").exists());
}

#[test]
fn cli_overwrite_dry_run_preserves_both_files() {
    let fixture = tempfile::tempdir().unwrap();
    let history = fixture.path().join("history");
    let source = fixture.path().join("source.txt");
    let target = fixture.path().join("target.txt");
    let backup = fixture.path().join("backup.txt");

    fs::write(&source, b"new").unwrap();
    fs::write(&target, b"old").unwrap();

    let output = cli()
        .args(["ops", "--dry-run", "copy"])
        .arg(&history)
        .arg(&source)
        .arg(&target)
        .arg("overwrite")
        .arg(&backup)
        .output()
        .unwrap();

    assert!(output.status.success(), "{output:?}");
    assert_eq!(fs::read(source).unwrap(), b"new");
    assert_eq!(fs::read(target).unwrap(), b"old");
    assert!(!backup.exists());
    assert!(!history.exists());
}

#[test]
fn batch_preview_and_comparison_work_without_a_profile() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let a = root.join("first.txt");
    let b = root.join("second.txt");
    let destination = root.join("destination");
    let journal = root.join("history");
    fs::create_dir(&destination).unwrap();
    fs::write(&a, b"one").unwrap();
    fs::write(&b, b"two").unwrap();

    for arguments in [
        vec!["compare-studio", "text"],
        vec!["ops", "--dry-run", "copy-batch"],
        vec!["ops", "--dry-run", "move-batch"],
    ] {
        let mut command = cli();
        command.args(&arguments);
        for key in ["APPDATA", "LOCALAPPDATA", "HOME", "XDG_CONFIG_HOME"] {
            command.env(key, root.join("absent-profile"));
        }
        if arguments[0] == "ops" {
            command.arg(&journal).arg(&destination);
        }
        let out = command.arg(&a).arg(&b).output().unwrap();
        assert!(out.status.success(), "{:?}", out);
        assert!(!out.stdout.is_empty());
    }
    assert!(!journal.exists());
    assert!(!root.join("absent-profile").exists());
    assert!(a.exists() && b.exists());
    assert_eq!(fs::read_dir(destination).unwrap().count(), 0);
}
