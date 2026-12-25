//! NTFS named stream parsing and bounded transfer, testable without Windows.
use crate::core::compare_merge::{CompareContext, CompareError, CompareResult};
use std::io::{Read, Write};

pub(super) fn parse(name: &str) -> CompareResult<Option<&str>> {
    if name == "::$DATA" {
        return Ok(None);
    }
    let label = name
        .strip_prefix(':')
        .and_then(|s| s.strip_suffix(":$DATA"))
        .ok_or(CompareError::InvalidInput("Unsupported stream type"))?;
    if label.is_empty()
        || label.ends_with(['.', ' '])
        || label.chars().any(|c| {
            c.is_control() || matches!(c, ':' | '/' | '\\' | '*' | '?' | '"' | '<' | '>' | '|')
        })
    {
        return Err(CompareError::InvalidInput("Ambiguous stream name"));
    }
    Ok(Some(label))
}

pub(super) fn transfer(
    input: &mut impl Read,
    output: &mut impl Write,
    length: u64,
    buffer: &mut [u8],
    ctx: &mut CompareContext,
) -> CompareResult<blake3::Hash> {
    if buffer.is_empty() {
        return Err(CompareError::InvalidInput("Empty stream buffer"));
    }
    ctx.require_read_budget(length)?;
    let mut hash = blake3::Hasher::new();
    let mut remaining = length;
    while remaining > 0 {
        ctx.check_cancelled()?;
        let limit = remaining.min(buffer.len() as u64) as usize;
        let n = input.read(&mut buffer[..limit])?;
        if n == 0 {
            return Err(CompareError::SnapshotChanged);
        }
        ctx.account_read(n as u64)?;
        output.write_all(&buffer[..n])?;
        hash.update(&buffer[..n]);
        remaining -= n as u64;
    }
    ctx.check_cancelled()?;
    Ok(hash.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::compare_merge::{CompareLimits, CompareOptions};
    use crate::core::storage::ScanCancellation;

    fn context() -> CompareContext {
        CompareContext::new(CompareOptions::default(), ScanCancellation::new())
    }

    #[test]
    fn distinguishes_default_and_named_data() {
        assert_eq!(parse("::$DATA").unwrap(), None);
        for name in ["Zone.Identifier", "özel akış", "a.b"] {
            assert_eq!(parse(&format!(":{name}:$DATA")).unwrap(), Some(name));
        }
    }

    #[test]
    fn rejects_aliases_and_non_data_streams() {
        for name in [
            ":x:$INDEX_ALLOCATION",
            ":a:b:$DATA",
            ":../x:$DATA",
            ":a\\x:$DATA",
            ":.:$DATA",
            ":a :$DATA",
            ":a\0:$DATA",
            "name",
        ] {
            assert!(parse(name).is_err(), "{name:?}");
        }
    }

    #[test]
    fn binary_data_is_counted_and_hashed() {
        let bytes = b"abc\0\xffxyz";
        let mut ctx = context();
        let mut output = Vec::new();
        let hash = transfer(
            &mut &bytes[..],
            &mut output,
            bytes.len() as u64,
            &mut [0; 3],
            &mut ctx,
        )
        .unwrap();
        assert_eq!(output.as_slice(), bytes);
        assert_eq!(hash, blake3::hash(bytes));
        assert_eq!(ctx.progress().bytes_read, bytes.len() as u64);
    }

    #[test]
    fn empty_stream_is_valid() {
        let hash = transfer(
            &mut std::io::empty(),
            &mut std::io::sink(),
            0,
            &mut [0; 1],
            &mut context(),
        )
        .unwrap();
        assert_eq!(hash, blake3::hash(b""));
    }

    #[test]
    fn truncated_input_fails() {
        let mut ctx = context();
        assert!(matches!(
            transfer(&mut &b"x"[..], &mut Vec::new(), 2, &mut [0; 8], &mut ctx),
            Err(CompareError::SnapshotChanged)
        ));
        assert_eq!(ctx.progress().bytes_read, 1);
    }

    #[test]
    fn budget_failure_precedes_write() {
        let options = CompareOptions {
            limits: CompareLimits::new(10, 10, 1).unwrap(),
            ..CompareOptions::default()
        };
        let mut ctx = CompareContext::new(options, ScanCancellation::new());
        let mut output = Vec::new();
        assert!(matches!(
            transfer(&mut &b"ab"[..], &mut output, 2, &mut [0; 1], &mut ctx),
            Err(CompareError::LimitExceeded(_))
        ));
        assert!(output.is_empty());
    }

    #[test]
    fn cancellation_precedes_write() {
        let cancel = ScanCancellation::new();
        cancel.cancel();
        let mut ctx = CompareContext::new(CompareOptions::default(), cancel);
        let mut output = Vec::new();
        assert!(matches!(
            transfer(&mut &b"ab"[..], &mut output, 2, &mut [0; 1], &mut ctx),
            Err(CompareError::Cancelled)
        ));
        assert!(output.is_empty());
    }
}
