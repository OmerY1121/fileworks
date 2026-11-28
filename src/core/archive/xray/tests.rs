use super::*;
use crate::core::archive::inspection::ArchiveEntryInfo;

use std::fs;
use std::io::Write;

fn entry(name: &str) -> ArchiveEntryInfo {
    ArchiveEntryInfo {
        name: name.to_owned(),
        directory: false,
        original_bytes: 100,
        compressed_bytes: Some(50),
        crc32: None,
    }
}

fn report(entries: Vec<ArchiveEntryInfo>) -> XRayReport {
    analyze_report(
        FormatDetection {
            extension: Some(ArchiveFormat::Zip),
            content: Some(ArchiveFormat::Zip),
        },
        ArchiveReport {
            format: ArchiveFormat::Zip,
            archive_bytes: 100,
            total_bytes: entries.iter().map(|entry| entry.original_bytes).sum(),
            entries,
            integrity: IntegrityStatus::ChecksumVerified,
        },
    )
}

fn finding(report: &XRayReport, kind: FindingKind) -> Option<&XRayFinding> {
    report.findings.iter().find(|finding| finding.kind == kind)
}

#[test]
fn ordinary_documents_have_no_findings() {
    let report = report(vec![
        entry("documents/report.pdf"),
        entry("data.xlsx"),
        entry("photo.png"),
    ]);

    assert!(report.findings.is_empty());
    assert_eq!(report.warning_count(), 0);
}

#[test]
fn detects_executable_extensions_case_insensitively() {
    let report = report(vec![
        entry("Setup.EXE"),
        entry("library.dll"),
        entry("installer.msi"),
    ]);

    let result = finding(&report, FindingKind::ExecutableFile).unwrap();

    assert_eq!(result.count, 3);
    assert_eq!(result.severity, FindingSeverity::Warning);
}

#[test]
fn detects_script_and_shortcut_extensions() {
    let report = report(vec![
        entry("setup.ps1"),
        entry("run.bat"),
        entry("shortcut.lnk"),
    ]);

    assert_eq!(finding(&report, FindingKind::ScriptFile).unwrap().count, 3);
}

#[test]
fn detects_disguised_double_extensions() {
    let report = report(vec![
        entry("invoice.pdf.exe"),
        entry("photo.JPG.cmd"),
        entry("report.final.pdf"),
    ]);

    assert_eq!(
        finding(&report, FindingKind::DoubleExtension)
            .unwrap()
            .count,
        2
    );
}

#[test]
fn detects_nested_archives() {
    let report = report(vec![
        entry("backup.zip"),
        entry("documents.tar.gz"),
        entry("old-files.7z"),
    ]);

    assert_eq!(
        finding(&report, FindingKind::NestedArchive).unwrap().count,
        3
    );
}

#[test]
fn detects_hidden_path_components() {
    let report = report(vec![
        entry(".config/settings.json"),
        entry("folder/.env"),
        entry("folder/normal.txt"),
    ]);

    assert_eq!(finding(&report, FindingKind::HiddenPath).unwrap().count, 2);
}

#[test]
fn does_not_treat_directory_as_executable() {
    let directory = ArchiveEntryInfo {
        directory: true,
        original_bytes: 0,
        ..entry("setup.exe/")
    };

    let report = report(vec![directory]);

    assert!(finding(&report, FindingKind::ExecutableFile).is_none());
}

#[test]
fn detects_high_compression_ratio() {
    let compressed = ArchiveEntryInfo {
        original_bytes: 10 * 1024 * 1024,
        compressed_bytes: Some(1024),
        ..entry("data.bin")
    };

    let report = report(vec![compressed]);

    assert!(finding(&report, FindingKind::HighCompressionRatio,).is_some());
}

#[test]
fn bounds_examples_but_preserves_total_count() {
    let entries = (0..20)
        .map(|index| entry(&format!("file-{index}.exe")))
        .collect();

    let report = report(entries);

    let result = finding(&report, FindingKind::ExecutableFile).unwrap();

    assert_eq!(result.count, 20);
    assert_eq!(result.examples.len(), MAX_EXAMPLES);
}

#[test]
fn reports_unchecked_and_structure_only_integrity() {
    for (status, expected) in [
        (
            IntegrityStatus::NotChecked,
            FindingKind::IntegrityNotChecked,
        ),
        (
            IntegrityStatus::StructureOnly,
            FindingKind::StructureOnlyIntegrity,
        ),
    ] {
        let baseline = report(Vec::new());

        let result = analyze_report(
            baseline.detection,
            ArchiveReport {
                integrity: status,
                ..baseline.archive
            },
        );

        assert!(finding(&result, expected).is_some());
    }
}

#[test]
fn analyzes_real_zip_and_reports_format_mismatch() {
    let fixture = tempfile::tempdir().unwrap();
    let source = fixture.path().join("documents.tar");

    let mut writer = zip::ZipWriter::new(fs::File::create(&source).unwrap());

    writer
        .start_file(
            "invoice.pdf.exe",
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored),
        )
        .unwrap();

    writer.write_all(b"harmless test data").unwrap();
    writer.finish().unwrap();

    let original = fs::read(&source).unwrap();

    let result = analyze_archive(&source, ArchiveLimits::default(), true).unwrap();

    assert!(finding(&result, FindingKind::FormatMismatch).is_some());

    assert!(finding(&result, FindingKind::DoubleExtension).is_some());

    assert_eq!(result.archive.integrity, IntegrityStatus::ChecksumVerified);

    assert_eq!(fs::read(&source).unwrap(), original);

    assert_eq!(fs::read_dir(fixture.path()).unwrap().count(), 1);
}

#[test]
fn rejects_unrecognized_archive_content() {
    let fixture = tempfile::tempdir().unwrap();
    let source = fixture.path().join("fake.zip");

    fs::write(&source, b"Not an archive").unwrap();

    assert!(analyze_archive(&source, ArchiveLimits::default(), false,).is_err());
}
