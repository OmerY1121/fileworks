use super::*;

use std::fs;
use std::path::Path;

fn advise(source: &Path, goal: CompressionGoal) -> CompressionAdvice {
    advise_compression(&[source.to_path_buf()], goal, ArchiveLimits::default()).unwrap()
}

#[test]
fn recommends_zip_for_compatibility() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("document.txt");

    fs::write(&source, b"Fileonaut\n".repeat(4096)).unwrap();

    let result = advise(&source, CompressionGoal::Compatibility);

    assert_eq!(result.format, ArchiveFormat::Zip);

    assert_eq!(result.compression, CompressionLevel::Balanced);

    assert!(result.estimated_savings_percent().unwrap() > 80.0);
}

#[test]
fn recommends_fast_compression_for_speed() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("data.txt");

    fs::write(&source, vec![0_u8; 4096]).unwrap();

    let result = advise(&source, CompressionGoal::Speed);

    assert_eq!(result.format, ArchiveFormat::Zip);
    assert_eq!(result.compression, CompressionLevel::Fast);
}

#[test]
fn recommends_gzip_for_single_compressible_file() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("data.txt");

    fs::write(&source, vec![0_u8; 4096]).unwrap();

    let result = advise(&source, CompressionGoal::SmallestSize);

    assert_eq!(result.format, ArchiveFormat::Gzip);

    assert_eq!(result.compression, CompressionLevel::Maximum);
}

#[test]
fn recommends_tar_gz_for_unix_compression() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("documents");

    fs::create_dir(&source).unwrap();

    fs::write(source.join("data.txt"), vec![0_u8; 4096]).unwrap();

    let result = advise(&source, CompressionGoal::UnixCompatibility);

    assert_eq!(result.format, ArchiveFormat::TarGz);
    assert_eq!(result.files, 1);
    assert_eq!(result.directories, 1);
}

#[test]
fn recommends_store_for_incompressible_data() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("random.bin");

    let mut state = 123_456_789_u32;

    let data: Vec<u8> = (0..SAMPLE_BYTES)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;

            state as u8
        })
        .collect();

    fs::write(&source, &data).unwrap();

    let result = advise(&source, CompressionGoal::Compatibility);

    assert_eq!(result.compression, CompressionLevel::Store);

    assert_eq!(result.estimated_saved_bytes(), 0);
    assert_eq!(fs::read(source).unwrap(), data);
}

#[test]
fn handles_empty_files() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("empty.txt");

    fs::write(&source, b"").unwrap();

    let result = advise(&source, CompressionGoal::Compatibility);

    assert_eq!(result.original_bytes, 0);
    assert_eq!(result.files, 1);
    assert_eq!(result.sampled_files, 0);
    assert_eq!(result.estimated_savings_percent(), None);

    assert_eq!(result.compression, CompressionLevel::Store);
}

#[test]
fn limits_sample_size_per_file() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("large.txt");

    fs::write(&source, vec![0_u8; SAMPLE_BYTES * 4]).unwrap();

    let result = advise(&source, CompressionGoal::Compatibility);

    assert_eq!(result.sampled_bytes, SAMPLE_BYTES as u64);
    assert_eq!(result.sample_coverage_percent(), Some(25.0));

    assert_eq!(result.represented_bytes, result.original_bytes);
}

#[test]
fn limits_number_of_sampled_files() {
    let fixture = tempfile::tempdir().unwrap();

    for index in 0..MAX_SAMPLE_FILES + 1 {
        fs::write(fixture.path().join(format!("{index}.txt")), b"data").unwrap();
    }

    let result = advise(fixture.path(), CompressionGoal::Compatibility);

    assert_eq!(result.files, MAX_SAMPLE_FILES + 1);
    assert_eq!(result.sampled_files, MAX_SAMPLE_FILES);

    assert!(result.sampled_bytes <= (MAX_SAMPLE_FILES * SAMPLE_BYTES) as u64);
}

#[test]
fn does_not_create_or_modify_files() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("data.txt");
    let original = b"Fileonaut".repeat(1024);

    fs::write(&source, &original).unwrap();

    let _result = advise(&source, CompressionGoal::Compatibility);

    assert_eq!(fs::read(source).unwrap(), original);

    assert_eq!(fs::read_dir(fixture.path()).unwrap().count(), 1);
}

#[test]
fn enforces_minimum_savings_threshold() {
    assert!(!worthwhile(100, 96));
    assert!(worthwhile(100, 95));
    assert!(worthwhile(100, 50));
    assert!(!worthwhile(100, 101));
    assert!(!worthwhile(0, 0));
}

#[test]
fn rejects_empty_source_selection() {
    assert!(
        advise_compression(
            &[],
            CompressionGoal::Compatibility,
            ArchiveLimits::default(),
        )
        .is_err()
    );
}

#[test]
fn preserves_source_size_limits() {
    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("data.txt");

    fs::write(&source, b"Fileonaut").unwrap();

    let limits = ArchiveLimits {
        max_file_bytes: 5,
        ..ArchiveLimits::default()
    };

    assert!(advise_compression(&[source], CompressionGoal::Compatibility, limits,).is_err());
}
