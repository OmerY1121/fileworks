use super::{ArchiveLimits, invalid};
use std::io;

const MAX_EXPANSION_RATIO: u64 = 500;
const EXPANSION_GRACE_BYTES: u64 = 64 * 1024 * 1024;

fn expansion_limit(compressed: u64) -> u64 {
    compressed
        .saturating_mul(MAX_EXPANSION_RATIO)
        .max(EXPANSION_GRACE_BYTES)
}

pub(super) fn check_expansion(compressed: u64, expanded: u64) -> io::Result<()> {
    if compressed == 0 && expanded != 0 {
        return Err(invalid("Invalid compressed size"));
    }

    if expanded > expansion_limit(compressed) {
        return Err(invalid("Archive expansion ratio limit exceeded"));
    }

    Ok(())
}

pub(super) fn bounded_output_limit(limits: ArchiveLimits, compressed: u64) -> u64 {
    limits
        .max_file_bytes
        .min(limits.max_total_bytes)
        .min(expansion_limit(compressed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_small_highly_compressed_files() {
        assert!(check_expansion(1024, 1024 * 1024).is_ok());
    }

    #[test]
    fn enforces_expansion_grace_boundary() {
        assert!(check_expansion(1, EXPANSION_GRACE_BYTES).is_ok());

        assert!(check_expansion(1, EXPANSION_GRACE_BYTES + 1).is_err());
    }

    #[test]
    fn enforces_expansion_ratio_boundary() {
        let compressed = 1024 * 1024;
        let maximum = compressed * MAX_EXPANSION_RATIO;

        assert!(check_expansion(compressed, maximum).is_ok());

        assert!(check_expansion(compressed, maximum + 1).is_err());
    }

    #[test]
    fn handles_zero_compressed_size() {
        assert!(check_expansion(0, 0).is_ok());
        assert!(check_expansion(0, 1).is_err());
    }

    #[test]
    fn prevents_expansion_limit_overflow() {
        assert_eq!(expansion_limit(u64::MAX), u64::MAX);

        assert!(check_expansion(u64::MAX, u64::MAX).is_ok());
    }

    #[test]
    fn preserves_stricter_absolute_limits() {
        let limits = ArchiveLimits {
            max_entries: 10,
            max_file_bytes: 4096,
            max_total_bytes: 2048,
        };

        assert_eq!(bounded_output_limit(limits, 1024), 2048);
    }
}

const MAX_SOURCE_PATH_BYTES: usize = 32 * 1024 * 1024;

#[derive(Default)]
pub(super) struct SourceMemoryBudget {
    used: usize,
}

impl SourceMemoryBudget {
    pub(super) fn reserve(&mut self, bytes: usize) -> io::Result<()> {
        let total = self
            .used
            .checked_add(bytes)
            .ok_or_else(|| invalid("Source metadata overflow"))?;

        if total > MAX_SOURCE_PATH_BYTES {
            return Err(invalid("Source metadata limit exceeded"));
        }

        self.used = total;

        Ok(())
    }
}

#[cfg(test)]
mod memory_tests {
    use super::*;

    #[test]
    fn accepts_exact_source_memory_boundary() {
        let mut budget = SourceMemoryBudget::default();

        budget.reserve(MAX_SOURCE_PATH_BYTES).unwrap();

        assert!(budget.reserve(1).is_err());
    }

    #[test]
    fn rejected_reservation_preserves_budget() {
        let mut budget = SourceMemoryBudget::default();

        budget.reserve(1024).unwrap();

        assert!(budget.reserve(usize::MAX).is_err());
        assert_eq!(budget.used, 1024);

        budget.reserve(2048).unwrap();

        assert_eq!(budget.used, 3072);
    }
}
