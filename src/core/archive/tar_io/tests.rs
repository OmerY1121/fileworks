use super::*;

use flate2::read::MultiGzDecoder;
use tar::Archive;

fn create(
    sources: &[PathBuf],
    destination: &Path,
    format: ArchiveFormat,
) -> io::Result<ArchiveResult> {
    create_tar(
        sources,
        destination,
        format,
        CompressionLevel::Balanced,
        ArchiveLimits::default(),
    )
}

#[test]
fn creates_regular_tar() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("document.txt");
    let output = fixture.path().join("document.tar");

    fs::write(&source, b"Fileonaut").unwrap();

    let result = create(std::slice::from_ref(&source), &output, ArchiveFormat::Tar).unwrap();

    assert_eq!(result.entries, 1);
    assert_eq!(result.original_bytes, 9);

    let mut archive = Archive::new(fs::File::open(output).unwrap());

    let mut entries = archive.entries().unwrap();
    let mut entry = entries.next().unwrap().unwrap();

    assert_eq!(entry.path().unwrap().as_ref(), Path::new("document.txt"));

    let mut data = String::new();

    entry.read_to_string(&mut data).unwrap();

    assert_eq!(data, "Fileonaut");

    drop(entry);

    assert!(entries.next().is_none());
    assert!(source.exists());
}

#[test]
fn creates_compressed_tar() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("data.txt");
    let output = fixture.path().join("data.tar.gz");

    fs::write(&source, vec![0_u8; 8192]).unwrap();

    let result = create(&[source], &output, ArchiveFormat::TarGz).unwrap();

    assert_eq!(result.original_bytes, 8192);
    assert!(result.archive_bytes < 8192);

    let decoder = MultiGzDecoder::new(fs::File::open(output).unwrap());

    let mut archive = Archive::new(decoder);
    let mut entries = archive.entries().unwrap();
    let mut entry = entries.next().unwrap().unwrap();

    let mut data = Vec::new();

    entry.read_to_end(&mut data).unwrap();

    assert_eq!(data, vec![0_u8; 8192]);
}

#[test]
fn preserves_empty_and_nested_directories() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("documents");
    let output = fixture.path().join("documents.tar");

    fs::create_dir_all(source.join("empty")).unwrap();
    fs::create_dir_all(source.join("nested")).unwrap();

    fs::write(source.join("nested/report.txt"), b"report").unwrap();

    let result = create(&[source], &output, ArchiveFormat::Tar).unwrap();

    assert_eq!(result.entries, 4);

    let mut archive = Archive::new(fs::File::open(output).unwrap());

    let paths: Vec<PathBuf> = archive
        .entries()
        .unwrap()
        .map(|entry| entry.unwrap().path().unwrap().into_owned())
        .collect();

    assert!(paths.contains(&PathBuf::from("documents").join("empty")));

    assert!(paths.contains(&PathBuf::from("documents").join("nested").join("report.txt")));
}

#[test]
fn preserves_unicode_names() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("Türkçe.txt");
    let output = fixture.path().join("unicode.tar");

    fs::write(&source, b"test").unwrap();

    create(&[source], &output, ArchiveFormat::Tar).unwrap();

    let mut archive = Archive::new(fs::File::open(output).unwrap());

    let mut entries = archive.entries().unwrap();
    let entry = entries.next().unwrap().unwrap();

    assert_eq!(entry.path().unwrap().as_ref(), Path::new("Türkçe.txt"));
}

#[test]
fn refuses_existing_destination() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("source.txt");
    let output = fixture.path().join("existing.tar");

    fs::write(&source, b"source").unwrap();
    fs::write(&output, b"original").unwrap();

    assert!(create(&[source], &output, ArchiveFormat::Tar,).is_err());

    assert_eq!(fs::read(output).unwrap(), b"original");
}

#[test]
fn refuses_archive_inside_source() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("folder");

    fs::create_dir(&source).unwrap();

    let output = source.join("output.tar");

    assert!(create(&[source], &output, ArchiveFormat::Tar,).is_err());

    assert!(!output.exists());
}

#[test]
fn rejects_invalid_output_format() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("source.txt");
    let output = fixture.path().join("output.zip");

    fs::write(&source, b"test").unwrap();

    assert!(create(&[source], &output, ArchiveFormat::Zip,).is_err());

    assert!(!output.exists());
}

#[test]
fn enforces_archive_size_limits() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("source.txt");
    let output = fixture.path().join("output.tar");

    fs::write(&source, b"123456789").unwrap();

    let limits = ArchiveLimits {
        max_entries: 1,
        max_file_bytes: 5,
        max_total_bytes: 5,
    };

    assert!(
        create_tar(
            &[source],
            &output,
            ArchiveFormat::Tar,
            CompressionLevel::Store,
            limits,
        )
        .is_err()
    );

    assert!(!output.exists());
}

#[test]
fn rejects_empty_source_list() {
    let fixture = tempfile::tempdir().unwrap();
    let output = fixture.path().join("output.tar");

    assert!(create(&[], &output, ArchiveFormat::Tar,).is_err());

    assert!(!output.exists());
}

#[test]
fn buffered_tar_preserves_data_across_boundaries() {
    use crate::core::archive::tar_extract::extract_tar;

    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("source.bin");
    let archive = fixture.path().join("archive.tar");
    let destination = fixture.path().join("output");

    let data: Vec<u8> = (0..196_731).map(|index| (index % 251) as u8).collect();

    fs::write(&source, &data).unwrap();

    create_tar(
        std::slice::from_ref(&source),
        &archive,
        ArchiveFormat::Tar,
        CompressionLevel::Store,
        ArchiveLimits::default(),
    )
    .unwrap();

    extract_tar(
        &archive,
        &destination,
        ArchiveFormat::Tar,
        ArchiveLimits::default(),
    )
    .unwrap();

    assert_eq!(fs::read(destination.join("source.bin")).unwrap(), data);

    assert_eq!(fs::read(source).unwrap(), data);
}
