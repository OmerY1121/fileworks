use super::*;

use std::sync::mpsc;
use std::thread;

#[test]
fn starts_in_pending_state() {
    let control = OperationControl::new(Some(100), Some(2));

    let snapshot = control.snapshot();

    assert_eq!(snapshot.status, OperationStatus::Pending);

    assert_eq!(snapshot.processed_bytes, 0);
    assert_eq!(snapshot.processed_entries, 0);
    assert_eq!(snapshot.percentage, Some(0.0));
    assert!(!snapshot.cancellation_requested);
}

#[test]
fn tracks_bytes_entries_and_percentage() {
    let control = OperationControl::new(Some(100), Some(2));

    let mut output = Vec::new();

    control
        .run(|| {
            copy_stream(&mut &b"a".repeat(40)[..], &mut output)?;

            record_entry();

            let snapshot = control.snapshot();

            assert_eq!(snapshot.status, OperationStatus::Running);

            assert_eq!(snapshot.processed_bytes, 40);
            assert_eq!(snapshot.processed_entries, 1);
            assert_eq!(snapshot.percentage, Some(40.0));

            copy_stream(&mut &b"b".repeat(60)[..], &mut output)?;

            record_entry();

            Ok(())
        })
        .unwrap();

    let snapshot = control.snapshot();

    assert_eq!(snapshot.status, OperationStatus::Completed);

    assert_eq!(snapshot.processed_bytes, 100);
    assert_eq!(snapshot.processed_entries, 2);
    assert_eq!(snapshot.percentage, Some(100.0));
    assert_eq!(output.len(), 100);
}

#[test]
fn supports_unknown_operation_size() {
    let control = OperationControl::new(None, None);

    control
        .run(|| {
            copy_stream(&mut &b"FileWorks"[..], &mut io::sink())?;

            record_entry();

            Ok(())
        })
        .unwrap();

    let snapshot = control.snapshot();

    assert_eq!(snapshot.processed_bytes, 9);
    assert_eq!(snapshot.processed_entries, 1);
    assert_eq!(snapshot.percentage, None);
    assert_eq!(snapshot.remaining_seconds, None);
}

#[test]
fn supports_empty_operations() {
    let control = OperationControl::new(Some(0), Some(0));

    control.run(|| Ok(())).unwrap();

    let snapshot = control.snapshot();

    assert_eq!(snapshot.status, OperationStatus::Completed);

    assert_eq!(snapshot.percentage, Some(100.0));
    assert_eq!(snapshot.processed_bytes, 0);
}

#[test]
fn cancels_before_operation_starts() {
    let control = OperationControl::new(Some(100), None);

    control.cancel();

    let result: io::Result<()> = control.run(|| {
        panic!("Cancelled operation must not execute");
    });

    let error = result.unwrap_err();

    assert!(is_cancelled_error(&error));

    assert_eq!(control.snapshot().status, OperationStatus::Cancelled);

    assert_eq!(control.snapshot().processed_bytes, 0);
}

#[test]
fn supports_cancellation_from_another_thread() {
    let control = OperationControl::new(Some(200), Some(2));

    let worker_control = control.clone();

    let (ready_tx, ready_rx) = mpsc::channel();
    let (resume_tx, resume_rx) = mpsc::channel();

    let worker = thread::spawn(move || {
        worker_control.run(|| {
            copy_stream(&mut &b"a".repeat(100)[..], &mut io::sink())?;

            record_entry();

            ready_tx.send(()).unwrap();
            resume_rx.recv().unwrap();

            copy_stream(&mut &b"b".repeat(100)[..], &mut io::sink())?;

            record_entry();

            Ok(())
        })
    });

    ready_rx.recv().unwrap();

    let snapshot = control.snapshot();

    assert_eq!(snapshot.processed_bytes, 100);
    assert_eq!(snapshot.processed_entries, 1);

    control.cancel();

    resume_tx.send(()).unwrap();

    let error = worker.join().unwrap().unwrap_err();

    assert!(is_cancelled_error(&error));

    let snapshot = control.snapshot();

    assert_eq!(snapshot.status, OperationStatus::Cancelled);

    assert_eq!(snapshot.processed_bytes, 100);
    assert_eq!(snapshot.percentage, Some(50.0));
}

#[test]
fn distinguishes_failure_from_cancellation() {
    let control = OperationControl::new(None, None);

    let result: io::Result<()> = control.run(|| Err(io::Error::other("Test operation failure")));

    let error = result.unwrap_err();

    assert!(!is_cancelled_error(&error));

    assert_eq!(control.snapshot().status, OperationStatus::Failed);
}

#[test]
fn prevents_reusing_completed_operation_control() {
    let control = OperationControl::new(None, None);

    control.run(|| Ok(())).unwrap();

    assert!(control.run(|| Ok(())).is_err());

    assert_eq!(control.snapshot().status, OperationStatus::Completed);
}

#[test]
fn prevents_nested_operation_contexts() {
    let outer = OperationControl::new(None, None);
    let inner = OperationControl::new(None, None);

    outer
        .run(|| {
            assert!(inner.run(|| Ok(())).is_err());

            assert_eq!(inner.snapshot().status, OperationStatus::Pending);

            Ok(())
        })
        .unwrap();

    inner.run(|| Ok(())).unwrap();

    assert_eq!(inner.snapshot().status, OperationStatus::Completed);
}

#[test]
fn cancellation_does_not_change_completed_result() {
    let control = OperationControl::new(None, None);

    control.run(|| Ok(())).unwrap();

    control.cancel();

    let snapshot = control.snapshot();

    assert_eq!(snapshot.status, OperationStatus::Completed);

    assert!(!snapshot.cancellation_requested);
}

#[test]
fn streaming_copy_works_without_operation_context() {
    let mut output = Vec::new();

    let copied = copy_stream(&mut &b"FileWorks"[..], &mut output).unwrap();

    assert_eq!(copied, 9);
    assert_eq!(output, b"FileWorks");
}

#[test]
fn tracks_real_archive_operations_across_formats() {
    use crate::core::archive::content::hash_archive;
    use crate::core::archive::gzip_io::{create_gzip, extract_gzip};
    use crate::core::archive::tar_extract::extract_tar;
    use crate::core::archive::tar_io::create_tar;
    use crate::core::archive::zip_extract::extract_zip;
    use crate::core::archive::zip_io::{CompressionLevel, create_zip};
    use crate::core::archive::{ArchiveFormat, ArchiveLimits};

    use std::fs;

    for format in [
        ArchiveFormat::Zip,
        ArchiveFormat::Tar,
        ArchiveFormat::TarGz,
        ArchiveFormat::Gzip,
    ] {
        let fixture = tempfile::tempdir().unwrap();

        let source = fixture.path().join("source.txt");
        let archive = fixture
            .path()
            .join(format!("source.txt.{}", format.extension()));
        let output = fixture.path().join("output");

        fs::write(&source, b"FileWorks").unwrap();

        let limits = ArchiveLimits::default();
        let level = CompressionLevel::Balanced;

        let create_control = OperationControl::new(Some(9), Some(1));

        create_control
            .run(|| match format {
                ArchiveFormat::Zip => {
                    create_zip(std::slice::from_ref(&source), &archive, level, limits)
                }
                ArchiveFormat::Tar | ArchiveFormat::TarGz => create_tar(
                    std::slice::from_ref(&source),
                    &archive,
                    format,
                    level,
                    limits,
                ),
                ArchiveFormat::Gzip => create_gzip(&source, &archive, level, limits),
            })
            .unwrap();

        let snapshot = create_control.snapshot();

        assert_eq!(snapshot.status, OperationStatus::Completed);
        assert_eq!(snapshot.processed_bytes, 9);
        assert_eq!(snapshot.processed_entries, 1);
        assert_eq!(snapshot.percentage, Some(100.0));

        let extract_control = OperationControl::new(Some(9), Some(1));

        extract_control
            .run(|| match format {
                ArchiveFormat::Zip => extract_zip(&archive, &output, limits),
                ArchiveFormat::Tar | ArchiveFormat::TarGz => {
                    extract_tar(&archive, &output, format, limits)
                }
                ArchiveFormat::Gzip => extract_gzip(&archive, &output, limits),
            })
            .unwrap();

        let snapshot = extract_control.snapshot();

        assert_eq!(snapshot.status, OperationStatus::Completed);
        assert_eq!(snapshot.processed_bytes, 9);
        assert_eq!(snapshot.processed_entries, 1);

        let hash_control = OperationControl::new(Some(9), Some(1));

        let report = hash_control.run(|| hash_archive(&archive, limits)).unwrap();

        assert_eq!(report.hashes.len(), 1);

        let snapshot = hash_control.snapshot();

        assert_eq!(snapshot.status, OperationStatus::Completed);
        assert_eq!(snapshot.processed_bytes, 9);
        assert_eq!(snapshot.processed_entries, 1);

        let extracted = if format == ArchiveFormat::Gzip {
            output
        } else {
            output.join("source.txt")
        };

        assert_eq!(fs::read(extracted).unwrap(), b"FileWorks");

        assert_eq!(fs::read(source).unwrap(), b"FileWorks");
    }
}

#[test]
fn cancellation_before_publication_removes_temporary_file() {
    use crate::core::archive::output::write_new_file;
    use std::fs;

    let fixture = tempfile::tempdir().unwrap();
    let destination = fixture.path().join("output.bin");

    let control = OperationControl::new(None, None);

    let result = control.run(|| {
        write_new_file(&destination, |output| {
            output.write_all(b"Partial output")?;

            control.cancel();

            Ok(())
        })
    });

    assert!(is_cancelled_error(&result.unwrap_err()));

    assert_eq!(control.snapshot().status, OperationStatus::Cancelled);

    assert!(!destination.exists());

    assert_eq!(fs::read_dir(fixture.path()).unwrap().count(), 0);
}

#[test]
fn running_operation_never_reports_full_completion() {
    let control = OperationControl::new(Some(4), Some(1));

    control
        .run(|| {
            copy_stream(&mut &b"data"[..], &mut io::sink())?;

            record_entry();

            assert_eq!(control.snapshot().percentage, Some(99.9));

            assert_eq!(control.snapshot().status, OperationStatus::Running);

            Ok(())
        })
        .unwrap();

    assert_eq!(control.snapshot().percentage, Some(100.0));
}

#[test]
fn failed_finalization_does_not_report_completion() {
    let control = OperationControl::new(Some(4), Some(1));

    let result: io::Result<()> = control.run(|| {
        copy_stream(&mut &b"data"[..], &mut io::sink())?;

        Err(io::Error::other("Finalization failed"))
    });

    assert!(result.is_err());

    assert_eq!(control.snapshot().status, OperationStatus::Failed);

    assert_eq!(control.snapshot().percentage, Some(99.9));
}

#[test]
fn cancelled_finalization_does_not_report_completion() {
    let control = OperationControl::new(Some(4), Some(1));

    let result = control.run(|| {
        copy_stream(&mut &b"data"[..], &mut io::sink())?;

        control.cancel();
        checkpoint()
    });

    assert!(result.is_err());

    assert_eq!(control.snapshot().status, OperationStatus::Cancelled);

    assert_eq!(control.snapshot().percentage, Some(99.9));
}
