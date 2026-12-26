use ed25519_dalek::{Signature, VerifyingKey};
use std::io;

pub(crate) fn decode_hex<const N: usize>(raw: &str) -> io::Result<[u8; N]> {
    let mut result = [0; N];
    if raw.len() != N * 2 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid hexadecimal length",
        ));
    }
    fn digit(value: u8) -> io::Result<u8> {
        match value {
            b'0'..=b'9' => Ok(value - b'0'),
            b'a'..=b'f' => Ok(value - b'a' + 10),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Expected lowercase hexadecimal",
            )),
        }
    }
    let (pairs, _) = raw.as_bytes().as_chunks::<2>();
    for (byte, pair) in result.iter_mut().zip(pairs) {
        *byte = digit(pair[0])? << 4 | digit(pair[1])?;
    }
    Ok(result)
}

pub(crate) fn verify(
    domain: &[u8],
    document: &[u8],
    signature: &str,
    trusted_key: &str,
) -> io::Result<()> {
    let key = VerifyingKey::from_bytes(&decode_hex(trusted_key)?).map_err(io::Error::other)?;
    let signature = Signature::from_bytes(&decode_hex(signature)?);
    let mut message = Vec::with_capacity(domain.len() + document.len());
    message.extend_from_slice(domain);
    message.extend_from_slice(document);
    key.verify_strict(&message, &signature)
        .map_err(io::Error::other)
}
