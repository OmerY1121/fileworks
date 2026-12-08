//! Non-waiting admission for expensive blocking IPC work.
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) struct Slot(AtomicBool);

impl Slot {
    pub(super) const fn new() -> Self {
        Self(AtomicBool::new(false))
    }

    pub(super) fn enter(&self) -> Result<Permit<'_>, String> {
        self.0
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map_err(|_| "Storage operation already in progress".to_owned())?;
        Ok(Permit { slot: self })
    }
}

pub(super) struct Permit<'a> {
    slot: &'a Slot,
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        self.slot.0.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_worker_reserves_slot_before_start() {
        let slot = Slot::new();
        let permit = slot.enter().unwrap();
        assert!(slot.enter().is_err());
        drop(permit);
        assert!(slot.enter().is_ok());
    }

    #[test]
    fn permit_can_move_to_worker_and_releases_on_exit() {
        let slot = Slot::new();
        let permit = slot.enter().unwrap();
        std::thread::scope(|scope| {
            scope.spawn(move || drop(permit)).join().unwrap();
        });
        assert!(slot.enter().is_ok());
    }

    #[test]
    fn independent_slots_do_not_block_each_other() {
        let first = Slot::new();
        let second = Slot::new();
        let _a = first.enter().unwrap();
        let _b = second.enter().unwrap();
        assert!(first.enter().is_err());
        assert!(second.enter().is_err());
    }
}
