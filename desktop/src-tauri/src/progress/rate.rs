//! Only coalesce intermediate display updates. Cancellation runs for every chunk.
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

#[derive(Default)]
pub(super) struct Rate(AtomicU64);

impl Rate {
    pub(super) fn show(&self, elapsed: Duration, intermediate: bool) -> bool {
        let millis = elapsed.as_millis().min(u128::from(u64::MAX)) as u64;
        if intermediate && millis.saturating_sub(self.0.load(Ordering::Relaxed)) < 100 {
            return false;
        }
        self.0.store(millis, Ordering::Relaxed);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coalesces_chunks_but_keeps_boundaries_and_next_file() {
        let rate = Rate::default();
        assert!(rate.show(Duration::ZERO, false));
        let updates = (1..=1000)
            .filter(|ms| rate.show(Duration::from_millis(*ms), true))
            .count();
        assert_eq!(updates, 10);
        assert!(rate.show(Duration::from_secs(1), false));
        assert!(rate.show(Duration::ZERO, false));
        assert!(rate.show(Duration::from_millis(100), true));
    }
}
