use super::*;
use std::fs;

fn run(args: &[&str]) -> io::Result<(u8, String)> {
    let args: Vec<OsString> = args.iter().map(OsString::from).collect();

    let mut output = Vec::new();

    let code = run_archive_cli(&args, &mut output)?;

    let output = String::from_utf8(output).map_err(io::Error::other)?;

    Ok((code, output))
}

#[test]
fn prints_archive_help() {
    for args in [&[][..], &["help"][..], &["--help"][..], &["-h"][..]] {
        let (code, output) = run(args).unwrap();

        assert_eq!(code, EXIT_SUCCESS);
        assert!(output.contains("archive create"));
        assert!(output.contains("archive extract"));
        assert!(output.contains("archive inspect"));
        assert!(output.contains("archive verify"));
        assert!(output.contains("archive hash"));
    }
}

#[test]
fn rejects_unknown_commands() {
    let error = run(&["unknown"]).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn rejects_missing_and_extra_arguments() {
    for args in [
        &["create"][..],
        &["extract", "archive.zip"][..],
        &["inspect"][..],
        &["verify", "a.zip", "b.zip"][..],
        &["hash"][..],
        &["help", "unexpected"][..],
    ] {
        assert_eq!(run(args).unwrap_err().kind(), io::ErrorKind::InvalidInput);
    }
}

#[test]
fn rejects_invalid_formats_and_compression_levels() {
    for args in [
        ["create", "unknown", "store", "out", "file"],
        ["create", "zip", "unknown", "out", "file"],
        ["create", "tar", "maximum", "out", "file"],
    ] {
        assert_eq!(run(&args).unwrap_err().kind(), io::ErrorKind::InvalidInput);
    }
}

#[test]
fn rejects_multiple_gzip_sources() {
    let result = run(&["create", "gz", "balanced", "archive.gz", "a.txt", "b.txt"]);

    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn supports_real_archive_cli_roundtrips() {
    for (format, level) in [
        ("zip", "balanced"),
        ("tar", "store"),
        ("tar.gz", "balanced"),
        ("gz", "balanced"),
    ] {
        let fixture = tempfile::tempdir().unwrap();

        let source = fixture.path().join("source.txt");

        let archive = fixture.path().join(format!("source.txt.{format}"));

        let destination = fixture.path().join("output");

        fs::write(&source, b"abc").unwrap();

        let source_arg = source.to_str().unwrap();
        let archive_arg = archive.to_str().unwrap();
        let destination_arg = destination.to_str().unwrap();

        let (code, output) = run(&["create", format, level, archive_arg, source_arg]).unwrap();

        assert_eq!(code, EXIT_SUCCESS);
        assert!(output.contains("Archive created"));
        assert!(archive.exists());

        let original_archive = fs::read(&archive).unwrap();

        let (code, output) = run(&["inspect", archive_arg]).unwrap();

        assert_eq!(code, EXIT_SUCCESS);
        assert!(output.contains("Files: 1"));
        assert!(output.contains("Original bytes: 3"));
        assert!(output.contains("source.txt"));

        let (code, output) = run(&["verify", archive_arg]).unwrap();

        assert_eq!(code, EXIT_SUCCESS);
        assert!(output.contains("Integrity:"));

        let (code, output) = run(&["hash", archive_arg]).unwrap();

        assert_eq!(code, EXIT_SUCCESS);

        assert!(output.contains(
            "ba7816bf8f01cfea414140de5dae2223\
             b00361a396177a9cb410ff61f20015ad"
        ));

        let (code, output) = run(&["extract", archive_arg, destination_arg]).unwrap();

        assert_eq!(code, EXIT_SUCCESS);
        assert!(output.contains("Extraction completed"));

        let extracted = if format == "gz" {
            destination
        } else {
            destination.join("source.txt")
        };

        assert_eq!(fs::read(extracted).unwrap(), b"abc");

        assert_eq!(fs::read(source).unwrap(), b"abc");

        assert_eq!(fs::read(archive).unwrap(), original_archive);
    }
}

#[test]
fn preserves_existing_output_files() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("source.txt");
    let archive = fixture.path().join("archive.zip");

    fs::write(&source, b"Fileonaut").unwrap();
    fs::write(&archive, b"ORIGINAL").unwrap();

    let result = run(&[
        "create",
        "zip",
        "balanced",
        archive.to_str().unwrap(),
        source.to_str().unwrap(),
    ]);

    assert!(result.is_err());

    assert_eq!(fs::read(archive).unwrap(), b"ORIGINAL");
}

#[test]
fn rejects_invalid_archive_content() {
    let fixture = tempfile::tempdir().unwrap();

    let archive = fixture.path().join("invalid.zip");

    fs::write(&archive, b"Not an archive").unwrap();

    for command in ["inspect", "verify", "hash"] {
        assert!(run(&[command, archive.to_str().unwrap(),]).is_err());
    }
}

fn make_advanced_archive(root: &Path, name: &str, format: &str, payload: &[u8]) -> PathBuf {
    let directory = root.join(name);

    fs::create_dir(&directory).unwrap();

    let source = directory.join("data.txt");
    let archive = directory.join(format!("archive.{format}"));

    fs::write(&source, payload).unwrap();

    let (code, _) = run(&[
        "create",
        format,
        "store",
        archive.to_str().unwrap(),
        source.to_str().unwrap(),
    ])
    .unwrap();

    assert_eq!(code, EXIT_SUCCESS);

    archive
}

#[test]
fn advanced_commands_appear_in_help() {
    let (_, output) = run(&["help"]).unwrap();

    for command in [
        "diff",
        "deep-diff",
        "manifest-create",
        "manifest-verify",
        "xray",
        "simulate",
        "advise",
    ] {
        assert!(output.contains(&format!("archive {command}")));
    }

    assert!(output.contains("Compression goals:"));
}

#[test]
fn diff_commands_return_difference_exit_code() {
    let fixture = tempfile::tempdir().unwrap();

    let left = make_advanced_archive(fixture.path(), "left", "zip", b"abc");

    let right = make_advanced_archive(fixture.path(), "right", "zip", b"xyz");

    for command in ["diff", "deep-diff"] {
        let (code, output) =
            run(&[command, left.to_str().unwrap(), right.to_str().unwrap()]).unwrap();

        assert_eq!(code, EXIT_DIFFERENCES);
        assert!(output.contains("Changed: 1"));
    }
}

#[test]
fn deep_diff_matches_identical_content_across_formats() {
    let fixture = tempfile::tempdir().unwrap();

    let left = make_advanced_archive(fixture.path(), "left", "zip", b"Fileonaut");

    let right = make_advanced_archive(fixture.path(), "right", "tar", b"Fileonaut");

    let (code, output) =
        run(&["deep-diff", left.to_str().unwrap(), right.to_str().unwrap()]).unwrap();

    assert_eq!(code, EXIT_SUCCESS);
    assert!(output.contains("Content matches: 1"));
    assert!(output.contains("Changed: 0"));
}

#[test]
fn quick_diff_reports_unverified_equal_size_files() {
    let fixture = tempfile::tempdir().unwrap();

    let left = make_advanced_archive(fixture.path(), "left", "tar", b"abc");

    let right = make_advanced_archive(fixture.path(), "right", "tar", b"xyz");

    let (code, output) = run(&["diff", left.to_str().unwrap(), right.to_str().unwrap()]).unwrap();

    assert_eq!(code, EXIT_SUCCESS);

    assert!(output.contains("Same size, unverified: 1"));

    assert!(output.contains("does not prove content equality"));
}

#[test]
fn supports_manifest_creation_and_verification() {
    let fixture = tempfile::tempdir().unwrap();

    let archive = make_advanced_archive(fixture.path(), "original", "zip", b"abc");

    let modified = make_advanced_archive(fixture.path(), "modified", "zip", b"xyz");

    let manifest = archive.with_file_name("archive.zip.fwmanifest.json");

    let (code, output) = run(&["manifest-create", archive.to_str().unwrap()]).unwrap();

    assert_eq!(code, EXIT_SUCCESS);
    assert!(output.contains("Manifest created"));
    assert!(manifest.exists());

    let (code, output) = run(&[
        "manifest-verify",
        archive.to_str().unwrap(),
        manifest.to_str().unwrap(),
    ])
    .unwrap();

    assert_eq!(code, EXIT_SUCCESS);
    assert!(output.contains("Integrity: VERIFIED"));

    let (code, output) = run(&[
        "manifest-verify",
        modified.to_str().unwrap(),
        manifest.to_str().unwrap(),
    ])
    .unwrap();

    assert_eq!(code, EXIT_DIFFERENCES);
    assert!(output.contains("Modified: 1"));

    assert!(output.contains("Integrity: DIFFERENCES DETECTED"));
}

#[test]
fn supports_custom_manifest_destination_without_overwrite() {
    let fixture = tempfile::tempdir().unwrap();

    let archive = make_advanced_archive(fixture.path(), "original", "zip", b"abc");

    let manifest = fixture.path().join("custom.json");

    let args = [
        "manifest-create",
        archive.to_str().unwrap(),
        manifest.to_str().unwrap(),
    ];

    let (code, _) = run(&args).unwrap();

    assert_eq!(code, EXIT_SUCCESS);

    let original = fs::read(&manifest).unwrap();

    assert!(run(&args).is_err());
    assert_eq!(fs::read(manifest).unwrap(), original);
}

#[test]
fn supports_xray_with_optional_checksum_verification() {
    let fixture = tempfile::tempdir().unwrap();

    let archive = make_advanced_archive(fixture.path(), "original", "zip", b"abc");

    let path = archive.to_str().unwrap();

    let (code, output) = run(&["xray", path]).unwrap();

    assert_eq!(code, EXIT_SUCCESS);
    assert!(output.contains("Archive risks"));
    assert!(output.contains("NotChecked"));

    let (code, output) = run(&["xray", path, "--verify"]).unwrap();

    assert_eq!(code, EXIT_SUCCESS);
    assert!(output.contains("ChecksumVerified"));
    assert!(output.contains("not an antivirus scan"));
}

#[test]
fn supports_extraction_simulation_without_writing() {
    let fixture = tempfile::tempdir().unwrap();

    let archive = make_advanced_archive(fixture.path(), "original", "zip", b"abc");

    let destination = fixture.path().join("output");

    let args = [
        "simulate",
        archive.to_str().unwrap(),
        destination.to_str().unwrap(),
    ];

    let (_, output) = run(&args).unwrap();

    assert!(output.contains("Required bytes: 3"));
    assert!(output.contains("Destination status: Available"));
    assert!(!destination.exists());

    fs::write(&destination, b"ORIGINAL").unwrap();

    let (code, output) = run(&args).unwrap();

    assert_eq!(code, EXIT_FAILURE);
    assert!(output.contains("ExistingFile"));

    assert!(output.contains("Can attempt extraction: false"));

    assert_eq!(fs::read(destination).unwrap(), b"ORIGINAL");
}

#[test]
fn supports_all_compression_advisor_goals() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("source.txt");

    let original = vec![0_u8; 4096];

    fs::write(&source, &original).unwrap();

    for (goal, format) in [
        ("compatibility", "zip"),
        ("speed", "zip"),
        ("smallest", "gz"),
        ("unix", "tar.gz"),
    ] {
        let (code, output) = run(&["advise", goal, source.to_str().unwrap()]).unwrap();

        assert_eq!(code, EXIT_SUCCESS);

        assert!(output.contains(&format!("Format: {format}")));

        assert!(output.contains("Original bytes: 4096"));
        assert!(output.contains("Sampled files: 1"));
    }

    assert_eq!(fs::read(source).unwrap(), original);

    assert_eq!(fs::read_dir(fixture.path()).unwrap().count(), 1);
}

#[test]
fn rejects_invalid_advanced_command_arguments() {
    for args in [
        &["diff", "one.zip"][..],
        &["deep-diff"][..],
        &["manifest-create"][..],
        &["manifest-create", "a", "b", "c"][..],
        &["manifest-verify", "a.zip"][..],
        &["xray"][..],
        &["xray", "a.zip", "--unknown"][..],
        &["simulate", "a.zip"][..],
        &["advise", "compatibility"][..],
        &["advise", "unknown", "file.txt"][..],
    ] {
        assert_eq!(run(args).unwrap_err().kind(), io::ErrorKind::InvalidInput);
    }
}
