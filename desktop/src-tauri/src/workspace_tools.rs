use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

static LIMIT: AtomicU32 = AtomicU32::new(0);

#[tauri::command]
pub fn fw_copy_limit(mbps: u32) -> Result<(), String> {
    if mbps > 10_000 {
        return Err("Invalid transfer rate".into());
    }
    LIMIT.store(mbps, Ordering::Relaxed);
    Ok(())
}

pub struct Pace {
    last: u128,
    at: Instant,
    pub written: u128,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            last: 0,
            written: 0,
            at: Instant::now(),
        }
    }
}

impl Pace {
    pub fn resume_at(&mut self, n: u128) {
        self.last = n;
        self.at = Instant::now();
    }

    pub fn account(&mut self, position: u128, cancel: &AtomicBool) {
        self.account_with_limit(position, cancel, &LIMIT)
    }

    fn account_with_limit(&mut self, position: u128, cancel: &AtomicBool, limit_mbps: &AtomicU32) {
        let delta = position.saturating_sub(self.last);
        if delta == 0 {
            return;
        }
        loop {
            let limit = limit_mbps.load(Ordering::Relaxed);
            if limit == 0 || cancel.load(Ordering::Relaxed) {
                break;
            }
            let target = Duration::from_secs_f64(delta as f64 / (limit as f64 * 1_000_000.0));
            let remaining = target.saturating_sub(self.at.elapsed());
            if remaining.is_zero() {
                break;
            }
            std::thread::sleep(remaining.min(Duration::from_millis(40)));
        }
        self.written += delta;
        self.resume_at(position);
    }
}

type Sample = (String, f64, f64);
static LATEST: std::sync::Mutex<Option<Sample>> = std::sync::Mutex::new(None);

pub fn remember(id: &str, bytes: u128, seconds: f64) {
    if let Ok(mut slot) = LATEST.lock() {
        *slot = Some((id.to_owned(), bytes as f64, seconds));
    }
}

#[tauri::command]
pub fn fw_last_copy(id: String) -> Option<(f64, f64)> {
    let slot = LATEST.lock().ok()?;
    let (last, bytes, seconds) = slot.as_ref()?;
    (*last == id && *bytes > 0.0 && *seconds > 0.0).then_some((*bytes, *seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resumed_prefix_and_repeated_progress_are_not_counted() {
        let mut pace = Pace::default();
        let cancel = AtomicBool::new(false);
        let prefix = 7_000_000_000u128;
        pace.resume_at(prefix);
        pace.account(prefix, &cancel);
        pace.account(prefix + 128, &cancel);
        pace.account(prefix + 128, &cancel);
        pace.account(prefix + 256, &cancel);
        assert_eq!(pace.written, 256);
    }

    #[test]
    fn limit_delays_a_chunk_and_can_be_disabled() {
        let mut pace = Pace::default();
        let cancel = AtomicBool::new(false);
        let limit = AtomicU32::new(1);
        let start = Instant::now();
        pace.resume_at(0);
        pace.account_with_limit(50_000, &cancel, &limit);
        assert!(start.elapsed() >= Duration::from_millis(50));
        limit.store(0, Ordering::Relaxed);
        pace.account_with_limit(50_001, &cancel, &limit);
        assert_eq!(pace.written, 50_001);
    }

    #[test]
    fn invalid_limit_is_rejected() {
        assert!(fw_copy_limit(10_001).is_err());
    }
}
