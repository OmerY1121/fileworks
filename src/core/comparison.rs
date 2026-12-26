use super::hashing::{BUFFER_SIZE, open_checked, verify_checked};
use std::io::{self, Read};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComparisonResult {
    Identical,
    Different,
}

pub fn compare_files(
    first: impl AsRef<Path>,
    second: impl AsRef<Path>,
) -> io::Result<ComparisonResult> {
    let first = first.as_ref();
    let second = second.as_ref();

    let (mut left, left_metadata) = open_checked(first)?;

    let (mut right, right_metadata) = open_checked(second)?;

    let result = if left_metadata.len() != right_metadata.len() {
        ComparisonResult::Different
    } else {
        compare_readers(&mut left, &mut right, left_metadata.len())?
    };

    verify_checked(first, &left, &left_metadata)?;
    verify_checked(second, &right, &right_metadata)?;

    Ok(result)
}

pub(super) fn compare_readers(
    mut left: impl Read,
    mut right: impl Read,
    mut remaining: u64,
) -> io::Result<ComparisonResult> {
    let capacity = remaining.min(BUFFER_SIZE as u64) as usize;
    let mut left_buffer = vec![0u8; capacity];
    let mut right_buffer = vec![0u8; capacity];

    while remaining > 0 {
        let count = remaining.min(BUFFER_SIZE as u64) as usize;

        left.read_exact(&mut left_buffer[..count])?;
        right.read_exact(&mut right_buffer[..count])?;

        if left_buffer[..count] != right_buffer[..count] {
            return Ok(ComparisonResult::Different);
        }

        remaining -= count as u64;
    }

    Ok(ComparisonResult::Identical)
}
