use super::*;

use crate::core::archive::{ArchiveFormat, ArchiveLimits};

use crate::core::archive::content::hash_archive;
use crate::core::archive::gzip_io::{create_gzip, extract_gzip};
use crate::core::archive::output::write_new_file;
use crate::core::archive::tar_extract::extract_tar;
use crate::core::archive::tar_io::create_tar;
use crate::core::archive::zip_extract::extract_zip;
use crate::core::archive::zip_io::{CompressionLevel, create_zip};

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Barrier;
use std::thread;

const PAYLOAD_BYTES: usize = 256 * 1024;
const CANCEL_AFTER: u64 = 32 * 1024;

const FORMATS: [ArchiveFormat; 4] = [
    ArchiveFormat::Zip,
    ArchiveFormat::Tar,
    ArchiveFormat::TarGz,
    ArchiveFormat::Gzip,
];

fn cancellation_control() -> OperationControl {
    let control = OperationControl::new(Some(PAYLOAD_BYTES as u64), Some(1));

    control
        .inner
        .cancel_at_bytes
        .store(CANCEL_AFTER, Ordering::Release);

    control
}

fn fixture(format: ArchiveFormat) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("source.bin");

    let archive = fixture
        .path()
        .join(format!("source.bin.{}", format.extension()));

    fs::write(&source, vec![0x5a; PAYLOAD_BYTES]).unwrap();

    (fixture, source, archive)
}

fn create(source: &Path, archive: &Path, format: ArchiveFormat) -> io::Result<()> {
    let limits = ArchiveLimits::default();
    let level = CompressionLevel::Store;

    match format {
        ArchiveFormat::Zip => {
            create_zip(&[source.to_path_buf()], archive, level, limits).map(|_| ())
        }

        ArchiveFormat::Tar | ArchiveFormat::TarGz => {
            create_tar(&[source.to_path_buf()], archive, format, level, limits).map(|_| ())
        }

        ArchiveFormat::Gzip => create_gzip(source, archive, level, limits).map(|_| ()),
    }
}

fn extract(archive: &Path, destination: &Path, format: ArchiveFormat) -> io::Result<()> {
    let limits = ArchiveLimits::default();

    match format {
        ArchiveFormat::Zip => extract_zip(archive, destination, limits).map(|_| ()),

        ArchiveFormat::Tar | ArchiveFormat::TarGz => {
            extract_tar(archive, destination, format, limits).map(|_| ())
        }

        ArchiveFormat::Gzip => extract_gzip(archive, destination, limits).map(|_| ()),
    }
}

fn assert_cancelled(control: &OperationControl, error: &io::Error) {
    assert!(
        is_cancelled_error(error),
        "Unexpected operation error: {error:?}"
    );

    let snapshot = control.snapshot();

    assert_eq!(snapshot.status, OperationStatus::Cancelled);

    assert!(snapshot.cancellation_requested);
    assert!(snapshot.processed_bytes >= CANCEL_AFTER);

    assert!(snapshot.processed_bytes < PAYLOAD_BYTES as u64);
}

#[test]
fn cancels_archive_creation_and_cleans_partial_output() {
    for format in FORMATS {
        let (fixture, source, archive) = fixture(format);

        let original = fs::read(&source).unwrap();

        let control = cancellation_control();

        let result = control.run(|| create(&source, &archive, format));

        assert_cancelled(&control, &result.unwrap_err());

        assert!(
            !archive.exists(),
            "Cancelled archive was published: {format:?}"
        );

        assert_eq!(fs::read(&source).unwrap(), original);

        assert_eq!(
            fs::read_dir(fixture.path()).unwrap().count(),
            1,
            "Temporary archive was not cleaned: {format:?}"
        );
    }
}

#[test]
fn cancels_archive_extraction_and_cleans_staging_area() {
    for format in FORMATS {
        let (fixture, source, archive) = fixture(format);

        create(&source, &archive, format).unwrap();

        let original = fs::read(&archive).unwrap();

        let destination = fixture.path().join("output");

        let control = cancellation_control();

        let result = control.run(|| extract(&archive, &destination, format));

        assert_cancelled(&control, &result.unwrap_err());

        assert!(!destination.exists());

        assert_eq!(fs::read(&archive).unwrap(), original);

        assert_eq!(
            fs::read_dir(fixture.path()).unwrap().count(),
            2,
            "Extraction staging area was not cleaned: {format:?}"
        );
    }
}

#[test]
fn cancels_content_hashing_without_modifying_archive() {
    for format in FORMATS {
        let (fixture, source, archive) = fixture(format);

        create(&source, &archive, format).unwrap();

        let original = fs::read(&archive).unwrap();

        let control = cancellation_control();

        let result = control.run(|| hash_archive(&archive, ArchiveLimits::default()));

        assert_cancelled(&control, &result.unwrap_err());

        assert_eq!(fs::read(&archive).unwrap(), original);

        assert_eq!(fs::read_dir(fixture.path()).unwrap().count(), 2);
    }
}

#[test]
fn cancellation_is_isolated_between_concurrent_archives() {
    let (_first_fixture, first_source, first_archive) = fixture(ArchiveFormat::Zip);

    let (_second_fixture, second_source, second_archive) = fixture(ArchiveFormat::Zip);

    let first_control = cancellation_control();

    let second_control = OperationControl::new(Some(PAYLOAD_BYTES as u64), Some(1));

    let barrier = Arc::new(Barrier::new(2));

    let worker_control = first_control.clone();
    let worker_barrier = Arc::clone(&barrier);
    let worker_archive = first_archive.clone();

    let worker = thread::spawn(move || {
        worker_barrier.wait();

        worker_control.run(|| create(&first_source, &worker_archive, ArchiveFormat::Zip))
    });

    barrier.wait();

    let second_result =
        second_control.run(|| create(&second_source, &second_archive, ArchiveFormat::Zip));

    let first_result = worker.join().unwrap();

    assert_cancelled(&first_control, &first_result.unwrap_err());

    second_result.unwrap();

    assert!(!first_archive.exists());
    assert!(second_archive.exists());

    let snapshot = second_control.snapshot();

    assert_eq!(snapshot.status, OperationStatus::Completed);

    assert_eq!(snapshot.processed_bytes, PAYLOAD_BYTES as u64);

    assert_eq!(snapshot.percentage, Some(100.0));
    assert!(!snapshot.cancellation_requested);

    let report = hash_archive(&second_archive, ArchiveLimits::default()).unwrap();

    assert_eq!(report.hashes.len(), 1);
}

#[test]
fn preserves_output_when_cancellation_arrives_after_publication() {
    let fixture = tempfile::tempdir().unwrap();

    let destination = fixture.path().join("finished.bin");

    let control = OperationControl::new(None, None);

    control
        .run(|| {
            write_new_file(&destination, |output| {
                output.write_all(b"Completed output")?;

                Ok(())
            })?;

            // The output has already been published.
            control.cancel();

            Ok(())
        })
        .unwrap();

    assert_eq!(control.snapshot().status, OperationStatus::Completed);

    assert_eq!(fs::read(destination).unwrap(), b"Completed output");

    assert_eq!(fs::read_dir(fixture.path()).unwrap().count(), 1);
}

#[test]
fn failed_output_is_cleaned_without_reporting_cancellation() {
    let fixture = tempfile::tempdir().unwrap();

    let destination = fixture.path().join("failed.bin");

    let control = OperationControl::new(None, None);

    let result = control.run(|| {
        write_new_file(&destination, |output| {
            output.write_all(b"Partial data")?;

            Err::<(), _>(io::Error::other("Injected write failure"))
        })
    });

    let error = result.unwrap_err();

    assert!(!is_cancelled_error(&error));

    assert_eq!(control.snapshot().status, OperationStatus::Failed);

    assert!(!destination.exists());

    assert_eq!(fs::read_dir(fixture.path()).unwrap().count(), 0);
}

#[test]
fn discovers_creation_totals_for_all_archive_formats() {
    for format in FORMATS {
        let (_fixture, source, archive) = fixture(format);

        let control = OperationControl::new(None, None);

        control.run(|| create(&source, &archive, format)).unwrap();

        let snapshot = control.snapshot();

        assert_eq!(snapshot.status, OperationStatus::Completed);

        assert_eq!(
            snapshot.total_bytes,
            Some(PAYLOAD_BYTES as u64),
            "Missing creation byte total: {format:?}"
        );

        assert_eq!(snapshot.total_entries, Some(1));

        assert_eq!(snapshot.processed_bytes, PAYLOAD_BYTES as u64);

        assert_eq!(snapshot.percentage, Some(100.0));
    }
}

#[test]
fn discovers_zip_extraction_totals_without_double_counting() {
    let (fixture, source, archive) = fixture(ArchiveFormat::Zip);

    create(&source, &archive, ArchiveFormat::Zip).unwrap();

    let output = fixture.path().join("output");

    let control = OperationControl::new(None, None);

    control
        .run(|| extract(&archive, &output, ArchiveFormat::Zip))
        .unwrap();

    let snapshot = control.snapshot();

    assert_eq!(snapshot.status, OperationStatus::Completed);

    assert_eq!(snapshot.total_bytes, Some(PAYLOAD_BYTES as u64));

    assert_eq!(snapshot.processed_bytes, PAYLOAD_BYTES as u64);

    assert_eq!(snapshot.total_entries, Some(1));
    assert_eq!(snapshot.processed_entries, 1);
    assert_eq!(snapshot.percentage, Some(100.0));

    assert_eq!(
        fs::read(output.join("source.bin")).unwrap(),
        fs::read(source).unwrap()
    );
}
