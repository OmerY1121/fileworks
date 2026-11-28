use std::cell::RefCell;
use std::fmt;
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const COPY_BUFFER_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationStatus {
    Pending,
    Running,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProgressSnapshot {
    pub status: OperationStatus,
    pub processed_bytes: u64,
    pub total_bytes: Option<u64>,
    pub processed_entries: u64,
    pub total_entries: Option<u64>,
    pub elapsed: Duration,
    pub bytes_per_second: Option<f64>,
    pub remaining_seconds: Option<f64>,
    pub percentage: Option<f64>,
    pub cancellation_requested: bool,
}

struct ProgressState {
    status: OperationStatus,
    processed_bytes: u64,
    total_bytes: Option<u64>,
    processed_entries: u64,
    total_entries: Option<u64>,
    started: Option<Instant>,
    finished: Option<Instant>,
}

struct ControlInner {
    state: Mutex<ProgressState>,
    cancelled: AtomicBool,

    #[cfg(test)]
    cancel_at_bytes: std::sync::atomic::AtomicU64,
}

#[derive(Clone)]
pub struct OperationControl {
    inner: Arc<ControlInner>,
}

thread_local! {
    static ACTIVE: RefCell<Option<OperationControl>> =
        const { RefCell::new(None) };
}

#[derive(Debug)]
struct Cancelled;

impl fmt::Display for Cancelled {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Archive operation cancelled")
    }
}

impl std::error::Error for Cancelled {}

pub fn is_cancelled_error(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|cause| cause.is::<Cancelled>())
}

impl OperationControl {
    pub fn new(total_bytes: Option<u64>, total_entries: Option<u64>) -> Self {
        Self {
            inner: Arc::new(ControlInner {
                cancelled: AtomicBool::new(false),

                #[cfg(test)]
                cancel_at_bytes: std::sync::atomic::AtomicU64::new(u64::MAX),
                state: Mutex::new(ProgressState {
                    status: OperationStatus::Pending,
                    processed_bytes: 0,
                    total_bytes,
                    processed_entries: 0,
                    total_entries,
                    started: None,
                    finished: None,
                }),
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, ProgressState> {
        self.inner
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    pub fn cancel(&self) {
        let state = self.state();

        if matches!(
            state.status,
            OperationStatus::Pending | OperationStatus::Running
        ) {
            self.inner.cancelled.store(true, Ordering::Release);
        }
    }

    pub fn snapshot(&self) -> ProgressSnapshot {
        let state = self.state();

        let elapsed = state
            .started
            .map(|started| {
                state
                    .finished
                    .unwrap_or_else(Instant::now)
                    .saturating_duration_since(started)
            })
            .unwrap_or_default();

        let seconds = elapsed.as_secs_f64();

        let speed = if seconds > 0.0 && state.processed_bytes > 0 {
            Some(state.processed_bytes as f64 / seconds)
        } else {
            None
        };

        let remaining = match (state.total_bytes, speed) {
            (Some(total), Some(speed)) => {
                Some(total.saturating_sub(state.processed_bytes) as f64 / speed)
            }
            _ => None,
        };

        let percentage = state.total_bytes.map(|total| {
            if state.status == OperationStatus::Completed {
                100.0
            } else if total == 0 {
                0.0
            } else {
                (state.processed_bytes as f64 / total as f64 * 100.0).min(99.9)
            }
        });

        ProgressSnapshot {
            status: state.status,
            processed_bytes: state.processed_bytes,
            total_bytes: state.total_bytes,
            processed_entries: state.processed_entries,
            total_entries: state.total_entries,
            elapsed,
            bytes_per_second: speed,
            remaining_seconds: remaining,
            percentage,
            cancellation_requested: self.inner.cancelled.load(Ordering::Acquire),
        }
    }

    pub fn run<T>(&self, operation: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        if ACTIVE.with(|active| active.borrow().is_some()) {
            return Err(io::Error::other(
                "Nested archive operations are unsupported",
            ));
        }

        {
            let mut state = self.state();

            if state.status != OperationStatus::Pending {
                return Err(io::Error::other("Operation control has already been used"));
            }

            state.status = OperationStatus::Running;
            state.started = Some(Instant::now());
        }

        ACTIVE.with(|active| {
            *active.borrow_mut() = Some(self.clone());
        });

        let _guard = OperationGuard(self);

        let result = checkpoint().and_then(|()| operation());

        {
            let mut state = self.state();

            state.status = match &result {
                Ok(_) => OperationStatus::Completed,

                Err(error) if is_cancelled_error(error) => OperationStatus::Cancelled,

                Err(_) => OperationStatus::Failed,
            };

            state.finished = Some(Instant::now());
        }

        result
    }
}

struct OperationGuard<'a>(&'a OperationControl);

impl Drop for OperationGuard<'_> {
    fn drop(&mut self) {
        ACTIVE.with(|active| {
            *active.borrow_mut() = None;
        });

        let mut state = self.0.state();

        if state.status == OperationStatus::Running {
            state.status = OperationStatus::Failed;
            state.finished = Some(Instant::now());
        }
    }
}

pub fn checkpoint() -> io::Result<()> {
    ACTIVE.with(|active| {
        if let Some(control) = active.borrow().as_ref()
            && control.inner.cancelled.load(Ordering::Acquire)
        {
            return Err(io::Error::other(Cancelled));
        }

        Ok(())
    })
}

fn record_bytes(bytes: u64) {
    ACTIVE.with(|active| {
        if let Some(control) = active.borrow().as_ref() {
            let mut state = control.state();

            state.processed_bytes = state.processed_bytes.saturating_add(bytes);

            #[cfg(test)]
            if state.processed_bytes >= control.inner.cancel_at_bytes.load(Ordering::Acquire) {
                control.inner.cancelled.store(true, Ordering::Release);
            }
        }
    });
}

pub(super) fn set_totals(total_bytes: u64, total_entries: u64) {
    ACTIVE.with(|active| {
        if let Some(control) = active.borrow().as_ref() {
            let mut state = control.state();

            if state.processed_bytes == 0 && state.processed_entries == 0 {
                if state.total_bytes.is_none() {
                    state.total_bytes = Some(total_bytes);
                }

                if state.total_entries.is_none() {
                    state.total_entries = Some(total_entries);
                }
            }
        }
    });
}

pub fn record_entry() {
    ACTIVE.with(|active| {
        if let Some(control) = active.borrow().as_ref() {
            let mut state = control.state();

            state.processed_entries = state.processed_entries.saturating_add(1);
        }
    });
}

pub fn copy_stream(reader: &mut impl Read, writer: &mut impl Write) -> io::Result<u64> {
    let mut buffer = [0_u8; COPY_BUFFER_BYTES];
    let mut total = 0_u64;

    loop {
        checkpoint()?;

        let count = match reader.read(&mut buffer) {
            Ok(count) => count,

            Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                continue;
            }

            Err(error) => return Err(error),
        };

        if count == 0 {
            break;
        }

        checkpoint()?;

        writer.write_all(&buffer[..count])?;

        total = total
            .checked_add(count as u64)
            .ok_or_else(|| io::Error::other("Operation byte count overflow"))?;

        record_bytes(count as u64);
    }

    Ok(total)
}

pub(super) struct ProgressReader<R> {
    inner: R,
}

impl<R> ProgressReader<R> {
    pub(super) fn new(inner: R) -> Self {
        Self { inner }
    }
}

impl<R: Read> Read for ProgressReader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        checkpoint()?;

        let count = self.inner.read(buffer)?;

        record_bytes(count as u64);

        Ok(count)
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod regression;
