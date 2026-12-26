use sha2::{Digest, Sha256};
use std::io::{self, Read};

pub const BUFFER_SIZE: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HashAlgorithm {
    Sha256,
    #[default]
    Blake3,
}

impl HashAlgorithm {
    pub fn name(self) -> &'static str {
        match self {
            Self::Sha256 => "sha256",
            Self::Blake3 => "blake3",
        }
    }
}

fn read_chunks(
    mut reader: impl Read,
    buffer: &mut [u8],
    mut update: impl FnMut(&[u8]),
) -> io::Result<()> {
    debug_assert!(!buffer.is_empty());

    loop {
        match reader.read(buffer) {
            Ok(0) => return Ok(()),
            Ok(count) => update(&buffer[..count]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                continue;
            }
            Err(error) => return Err(error),
        }
    }
}

pub fn hash_reader(reader: impl Read, algorithm: HashAlgorithm) -> io::Result<String> {
    hash_buffered(reader, algorithm, &mut vec![0; BUFFER_SIZE])
}

fn hash_buffered(
    reader: impl Read,
    algorithm: HashAlgorithm,
    buffer: &mut [u8],
) -> io::Result<String> {
    match algorithm {
        HashAlgorithm::Sha256 => {
            let mut hasher = Sha256::new();

            read_chunks(reader, buffer, |chunk| {
                hasher.update(chunk);
            })?;

            Ok(format!("{:x}", hasher.finalize()))
        }

        HashAlgorithm::Blake3 => {
            let mut hasher = blake3::Hasher::new();

            read_chunks(reader, buffer, |chunk| {
                hasher.update(chunk);
            })?;

            Ok(hasher.finalize().to_hex().to_string())
        }
    }
}

fn ensure_regular_file(metadata: &std::fs::Metadata) -> io::Result<()> {
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Expected a regular file",
        ));
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        const REPARSE_POINT: u32 = 0x400;

        if metadata.file_attributes() & REPARSE_POINT != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Reparse points are not supported",
            ));
        }
    }

    Ok(())
}

fn ensure_unchanged(before: &std::fs::Metadata, after: &std::fs::Metadata) -> io::Result<()> {
    ensure_regular_file(after)?;

    if before.len() != after.len() || before.modified()? != after.modified()? {
        return Err(io::Error::other("File changed during hashing"));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;

        if before.dev() != after.dev() || before.ino() != after.ino() {
            return Err(io::Error::other("File identity changed"));
        }
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        if before.creation_time() != after.creation_time() {
            return Err(io::Error::other("File creation time changed"));
        }
    }

    Ok(())
}

pub(crate) fn open_checked(
    path: &std::path::Path,
) -> io::Result<(std::fs::File, std::fs::Metadata)> {
    use std::fs;

    let before = fs::symlink_metadata(path)?;
    ensure_regular_file(&before)?;

    let mut options = fs::OpenOptions::new();
    options.read(true);

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;

        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;

        const OPEN_REPARSE_POINT: u32 = 0x0020_0000;

        options.custom_flags(OPEN_REPARSE_POINT);
    }

    let file = options.open(path)?;
    let opened = file.metadata()?;

    ensure_unchanged(&before, &opened)?;

    Ok((file, opened))
}

pub(crate) fn verify_checked(
    path: &std::path::Path,
    file: &std::fs::File,
    before: &std::fs::Metadata,
) -> io::Result<()> {
    let after = file.metadata()?;
    ensure_unchanged(before, &after)?;

    let current = std::fs::symlink_metadata(path)?;
    ensure_unchanged(before, &current)?;

    Ok(())
}

/// Read at most one byte beyond the observed length, even if the file grows.
pub(crate) fn hash_snapshot(
    reader: impl Read,
    expected: u64,
    algorithm: HashAlgorithm,
) -> io::Result<String> {
    let length = expected.saturating_add(1).min(BUFFER_SIZE as u64) as usize;
    hash_snapshot_buffered(reader, expected, algorithm, &mut vec![0; length])
}

pub(super) fn hash_snapshot_buffered(
    reader: impl Read,
    expected: u64,
    algorithm: HashAlgorithm,
    buffer: &mut [u8],
) -> io::Result<String> {
    let limit = expected.checked_add(1).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "File length exceeds hash limit",
        )
    })?;
    let mut bounded = reader.take(limit);
    let hash = hash_buffered(&mut bounded, algorithm, buffer)?;
    if limit - bounded.limit() != expected {
        return Err(io::Error::other("Unexpected number of bytes read"));
    }
    Ok(hash)
}

pub fn hash_file(
    path: impl AsRef<std::path::Path>,
    algorithm: HashAlgorithm,
) -> io::Result<String> {
    let path = path.as_ref();
    let (mut file, metadata) = open_checked(path)?;

    let hash = hash_snapshot(&mut file, metadata.len(), algorithm)?;

    verify_checked(path, &file, &metadata)?;

    Ok(hash)
}

#[cfg(test)]
mod file_tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            loop {
                let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);

                let path = std::env::temp_dir()
                    .join(format!("fileworks-hash-{}-{id}", std::process::id()));

                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                        continue;
                    }
                    Err(error) => panic!("{error}"),
                }
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn snapshot_hash_rejects_unbounded_growth() {
        assert!(hash_snapshot(io::repeat(42), 16, HashAlgorithm::Blake3).is_err());
    }

    #[test]
    fn snapshot_hash_rejects_truncated_input() {
        assert!(hash_snapshot(&b"abc"[..], 4, HashAlgorithm::Sha256).is_err());
    }

    #[test]
    fn snapshot_hash_accepts_exact_and_empty_input() {
        for bytes in [&b"abc"[..], &b""[..]] {
            for algorithm in [HashAlgorithm::Blake3, HashAlgorithm::Sha256] {
                assert_eq!(
                    hash_snapshot(bytes, bytes.len() as u64, algorithm).unwrap(),
                    hash_reader(bytes, algorithm).unwrap(),
                );
            }
        }
    }

    #[test]
    fn hashes_real_file() {
        let fixture = Fixture::new();
        let path = fixture.0.join("sample.txt");

        fs::write(&path, b"abc").unwrap();

        for algorithm in [HashAlgorithm::Sha256, HashAlgorithm::Blake3] {
            assert_eq!(
                hash_file(&path, algorithm).unwrap(),
                hash_reader(&b"abc"[..], algorithm).unwrap()
            );
        }

        assert_eq!(fs::read(&path).unwrap(), b"abc");
    }

    #[test]
    fn hashes_empty_file() {
        let fixture = Fixture::new();
        let path = fixture.0.join("empty.txt");

        fs::write(&path, b"").unwrap();

        assert_eq!(
            hash_file(&path, HashAlgorithm::Sha256).unwrap(),
            hash_reader(&b""[..], HashAlgorithm::Sha256).unwrap()
        );
    }

    #[test]
    fn hashes_multi_chunk_file() {
        let fixture = Fixture::new();
        let path = fixture.0.join("large.bin");

        let data = vec![42u8; BUFFER_SIZE * 16 + 7];

        fs::write(&path, &data).unwrap();

        assert_eq!(
            hash_file(&path, HashAlgorithm::Blake3).unwrap(),
            blake3::hash(&data).to_hex().to_string()
        );
    }

    #[test]
    fn rejects_missing_file() {
        let fixture = Fixture::new();

        let error = hash_file(fixture.0.join("missing.txt"), HashAlgorithm::Blake3).unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn rejects_directory() {
        let fixture = Fixture::new();

        let error = hash_file(&fixture.0, HashAlgorithm::Blake3).unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn detects_changed_file_size() {
        let fixture = Fixture::new();
        let path = fixture.0.join("changing.txt");

        fs::write(&path, b"abc").unwrap();

        let before = fs::metadata(&path).unwrap();

        fs::write(&path, b"modified content").unwrap();

        let after = fs::metadata(&path).unwrap();

        assert!(ensure_unchanged(&before, &after).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symbolic_links() {
        use std::os::unix::fs::symlink;

        let fixture = Fixture::new();
        let path = fixture.0.join("original.txt");
        let link = fixture.0.join("link.txt");

        fs::write(&path, b"abc").unwrap();
        symlink(&path, &link).unwrap();

        assert!(hash_file(&link, HashAlgorithm::Blake3).is_err());
    }
}
