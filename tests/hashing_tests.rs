use fileworks::core::hashing::{BUFFER_SIZE, HashAlgorithm, hash_reader};
use sha2::{Digest, Sha256};
use std::io::{self, Read};

#[test]
fn sha256_known_vector() {
    let hash = hash_reader(&b"abc"[..], HashAlgorithm::Sha256).unwrap();

    assert_eq!(
        hash,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn blake3_known_vector() {
    let hash = hash_reader(&b"abc"[..], HashAlgorithm::Blake3).unwrap();

    assert_eq!(
        hash,
        "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"
    );
}

#[test]
fn hashes_empty_input() {
    let sha256 = hash_reader(&b""[..], HashAlgorithm::Sha256).unwrap();

    let blake3 = hash_reader(&b""[..], HashAlgorithm::Blake3).unwrap();

    assert_eq!(
        sha256,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );

    assert_eq!(
        blake3,
        "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"
    );
}

#[test]
fn hashes_multiple_chunks_correctly() {
    let data = vec![42u8; BUFFER_SIZE * 3 + 17];

    let sha256 = hash_reader(data.as_slice(), HashAlgorithm::Sha256).unwrap();

    let blake3 = hash_reader(data.as_slice(), HashAlgorithm::Blake3).unwrap();

    assert_eq!(sha256, format!("{:x}", Sha256::digest(&data)));

    assert_eq!(blake3, blake3::hash(&data).to_hex().to_string());
}

#[test]
fn propagates_read_errors() {
    struct FailingReader;

    impl Read for FailingReader {
        fn read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("Simulated read failure"))
        }
    }

    for algorithm in [HashAlgorithm::Sha256, HashAlgorithm::Blake3] {
        let result = hash_reader(FailingReader, algorithm);

        assert!(result.is_err());
    }
}
