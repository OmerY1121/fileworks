use super::*;

use std::io::{Cursor, Write};

use zip::ZipWriter;
use zip::write::SimpleFileOptions;

fn sample_zip() -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));

    writer
        .start_file(
            "document.txt",
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
        )
        .unwrap();

    writer.write_all(b"FileWorks").unwrap();

    writer.finish().unwrap().into_inner()
}

#[test]
fn accepts_normal_zip_metadata() {
    let mut reader = Cursor::new(sample_zip());

    preflight_zip(&mut reader, ArchiveLimits::default()).unwrap();

    assert_eq!(reader.position(), 0);
}

#[test]
fn accepts_empty_zip_metadata() {
    let writer = ZipWriter::new(Cursor::new(Vec::new()));

    let mut reader = writer.finish().unwrap();

    assert!(preflight_zip(&mut reader, ArchiveLimits::default(),).is_ok());
}

#[test]
fn rejects_excessive_metadata_size() {
    assert!(
        validate_directory(
            1,
            MAX_CENTRAL_BYTES + 1,
            0,
            MAX_CENTRAL_BYTES + 1,
            ArchiveLimits::default(),
        )
        .is_err()
    );
}

#[test]
fn rejects_excessive_metadata_entry_count() {
    assert!(
        validate_directory(100_001, 5_000_000, 0, 5_000_000, ArchiveLimits::default(),).is_err()
    );
}

#[test]
fn rejects_overflowing_directory_bounds() {
    assert!(validate_directory(1, 46, u64::MAX, 0, ArchiveLimits::default(),).is_err());
}

#[test]
fn rejects_forged_entry_count() {
    let mut bytes = sample_zip();

    let footer = bytes
        .windows(4)
        .rposition(|window| window == b"PK\x05\x06")
        .unwrap();

    bytes[footer + 8..footer + 12].fill(0);

    assert!(preflight_zip(&mut Cursor::new(bytes), ArchiveLimits::default(),).is_err());
}

#[test]
fn rejects_metadata_overrunning_directory() {
    let mut bytes = sample_zip();

    let header = bytes
        .windows(4)
        .position(|window| window == b"PK\x01\x02")
        .unwrap();

    bytes[header + 28..header + 30].copy_from_slice(&u16::MAX.to_le_bytes());

    assert!(preflight_zip(&mut Cursor::new(bytes), ArchiveLimits::default(),).is_err());
}

#[test]
fn accepts_standard_zip64_footer() {
    let mut bytes = vec![0_u8; 56];

    bytes[..4].copy_from_slice(b"PK\x06\x06");
    bytes[4..12].copy_from_slice(&44_u64.to_le_bytes());

    let mut locator = [0_u8; 20];

    locator[..4].copy_from_slice(b"PK\x06\x07");
    locator[16..20].copy_from_slice(&1_u32.to_le_bytes());

    bytes.extend_from_slice(&locator);

    let mut footer = [0_u8; 22];

    footer[..4].copy_from_slice(b"PK\x05\x06");
    footer[8..20].fill(0xff);

    bytes.extend_from_slice(&footer);

    assert!(preflight_zip(&mut Cursor::new(bytes), ArchiveLimits::default(),).is_ok());
}
