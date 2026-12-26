use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Cooperative cancellation shared by a scan and its caller.
#[derive(Debug, Clone, Default)]
pub struct ScanCancellation {
    requested: Arc<AtomicBool>,
}

impl ScanCancellation {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.requested.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.requested.load(Ordering::Acquire)
    }

    pub(crate) fn flag(&self) -> &AtomicBool {
        &self.requested
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_without_cancellation() {
        assert!(!ScanCancellation::new().is_cancelled());
    }

    #[test]
    fn cancellation_is_shared_between_clones() {
        let control = ScanCancellation::new();
        let worker = control.clone();

        control.cancel();

        assert!(worker.is_cancelled());
    }

    #[test]
    fn cancellation_is_idempotent() {
        let control = ScanCancellation::new();

        control.cancel();
        control.cancel();

        assert!(control.is_cancelled());
    }

    #[test]
    fn independent_scans_do_not_share_cancellation() {
        let first = ScanCancellation::new();
        let second = ScanCancellation::new();

        first.cancel();

        assert!(first.is_cancelled());
        assert!(!second.is_cancelled());
    }

    #[test]
    fn cancellation_works_across_threads() {
        let control = ScanCancellation::new();
        let worker = control.clone();

        std::thread::spawn(move || worker.cancel()).join().unwrap();

        assert!(control.is_cancelled());
    }
}
