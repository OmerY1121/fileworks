use super::*;

#[test]
fn accepts_sufficient_space() {
    assert!(verify_space(RESERVED_BYTES + 4096, 2048,).is_ok());
}

#[test]
fn accepts_exact_space_boundary() {
    assert!(verify_space(RESERVED_BYTES + 4096, 4096,).is_ok());

    assert!(verify_space(RESERVED_BYTES + 4096, 4097,).is_err());
}

#[test]
fn preserves_reserved_disk_space() {
    assert!(verify_space(RESERVED_BYTES - 1, 0,).is_err());

    assert!(verify_space(RESERVED_BYTES, 0,).is_ok());

    assert!(verify_space(RESERVED_BYTES, 1,).is_err());
}

#[test]
fn handles_extreme_size_without_overflow() {
    assert!(verify_space(u64::MAX, u64::MAX,).is_err());

    assert!(verify_space(u64::MAX, u64::MAX - RESERVED_BYTES,).is_ok());
}

#[test]
fn stops_writing_when_disk_space_runs_out() {
    let mut checks = 0;
    let mut output = Vec::new();

    {
        let mut writer = SpaceWriter::new(&mut output, || {
            checks += 1;

            Ok(if checks == 1 {
                RESERVED_BYTES + 3
            } else {
                RESERVED_BYTES
            })
        });

        let error = writer.write_all(b"abcdef").unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::StorageFull);
    }

    assert_eq!(output, b"abc");
    assert_eq!(checks, 2);
}

#[test]
fn propagates_disk_query_errors() {
    let mut writer = SpaceWriter::new(Vec::new(), || {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Disk query failed",
        ))
    });

    let error = writer.write_all(b"FileWorks").unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);

    assert!(writer.inner.is_empty());
}

#[test]
fn rechecks_space_after_write_interval() {
    let mut checks = 0;
    let mut writer = SpaceWriter::new(io::sink(), || {
        checks += 1;
        Ok(RESERVED_BYTES + WRITE_INTERVAL)
    });

    let buffer = vec![0_u8; WRITE_INTERVAL as usize];

    writer.write_all(&buffer).unwrap();
    writer.write_all(b"extra").unwrap();

    assert_eq!(checks, 2);
}

#[test]
fn seekable_writer_preserves_written_data() {
    use std::io::Cursor;

    let mut writer = SpaceWriter::new(Cursor::new(Vec::new()), || {
        Ok(RESERVED_BYTES + WRITE_INTERVAL)
    });

    writer.write_all(b"abcdef").unwrap();

    writer.seek(SeekFrom::Start(2)).unwrap();
    writer.write_all(b"XY").unwrap();

    writer.seek(SeekFrom::End(0)).unwrap();
    writer.write_all(b"gh").unwrap();

    assert_eq!(writer.inner.into_inner(), b"abXYefgh");
}

#[test]
fn seeking_does_not_reset_disk_space_budget() {
    use std::io::Cursor;

    let mut checks = 0;

    let mut writer = SpaceWriter::new(Cursor::new(Vec::new()), || {
        checks += 1;

        Ok(if checks == 1 {
            RESERVED_BYTES + 4
        } else {
            RESERVED_BYTES
        })
    });

    writer.write_all(b"abcd").unwrap();
    writer.seek(SeekFrom::Start(0)).unwrap();

    let error = writer.write_all(b"X").unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::StorageFull);

    assert_eq!(writer.inner.into_inner(), b"abcd");
}

#[test]
fn empty_write_does_not_query_disk_space() {
    let mut writer = SpaceWriter::new(Vec::new(), || panic!("Unexpected disk query"));

    assert_eq!(writer.write(b"").unwrap(), 0);
    assert!(writer.inner.is_empty());
}

#[test]
fn storage_failure_removes_temporary_output() {
    use crate::core::archive::output::write_new_file;
    use std::fs;

    let fixture = tempfile::tempdir().unwrap();

    let source = fixture.path().join("source.txt");
    let destination = fixture.path().join("archive.zip");

    fs::write(&source, b"original data").unwrap();

    let mut checks = 0;

    let result = write_new_file(&destination, |output| {
        let mut writer = SpaceWriter::new(output, || {
            checks += 1;

            Ok(if checks == 1 {
                RESERVED_BYTES + 3
            } else {
                RESERVED_BYTES
            })
        });

        writer.write_all(b"incomplete archive")?;

        Ok(())
    });

    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::StorageFull);

    assert!(!destination.exists());

    assert_eq!(fs::read(&source).unwrap(), b"original data");

    assert_eq!(fs::read_dir(fixture.path()).unwrap().count(), 1);
}
