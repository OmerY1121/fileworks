//! Scoped, non-waiting session leases. Never hold the state mutex during I/O.
use std::collections::HashSet;
use std::sync::Mutex;

const MAX_JOB_IDS: usize = 16_384;

#[derive(Default)]
pub(super) struct UsedIds(HashSet<String>);

impl UsedIds {
    pub(super) fn reserve(&mut self, id: &str) -> Result<(), String> {
        if self.0.contains(id) {
            return Err("Storage job ID already used".into());
        }
        if self.0.len() >= MAX_JOB_IDS {
            return Err("Storage job limit reached; restart FileWorks".into());
        }
        self.0.insert(id.to_owned());
        Ok(())
    }
}

#[derive(Default)]
struct State {
    readers: usize,
    writer: bool,
}

struct Gate(Mutex<State>);

impl Gate {
    const fn new() -> Self {
        Self(Mutex::new(State {
            readers: 0,
            writer: false,
        }))
    }

    fn enter(&self, exclusive: bool) -> Result<Lease<'_>, String> {
        let mut state = self
            .0
            .lock()
            .map_err(|_| "Storage coordination unavailable")?;
        if state.writer || (exclusive && state.readers != 0) {
            return Err("Conflicting storage operation is active".into());
        }
        if exclusive {
            state.writer = true;
        } else {
            state.readers = state
                .readers
                .checked_add(1)
                .ok_or("Storage reader limit reached")?;
        }
        Ok(Lease {
            gate: self,
            exclusive,
        })
    }
}

pub(super) struct Lease<'a> {
    gate: &'a Gate,
    exclusive: bool,
}

impl Drop for Lease<'_> {
    fn drop(&mut self) {
        let Ok(mut state) = self.gate.0.lock() else {
            return;
        };
        if self.exclusive {
            state.writer = false;
        } else {
            state.readers -= 1;
        }
    }
}

static DIRECTORY: Gate = Gate::new();
static DUPLICATES: Gate = Gate::new();
static PHOTOS: Gate = Gate::new();

pub(super) fn directory(exclusive: bool) -> Result<Lease<'static>, String> {
    DIRECTORY.enter(exclusive)
}

pub(super) fn duplicates(exclusive: bool) -> Result<(Lease<'static>, Lease<'static>), String> {
    Ok((directory(false)?, DUPLICATES.enter(exclusive)?))
}

pub(super) fn photos(exclusive: bool) -> Result<(Lease<'static>, Lease<'static>), String> {
    Ok((directory(false)?, PHOTOS.enter(exclusive)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_readers_block_writer_until_all_release() {
        let gate = Gate::new();
        let first = gate.enter(false).unwrap();
        let second = gate.enter(false).unwrap();
        assert!(gate.enter(true).is_err());
        drop(first);
        assert!(gate.enter(true).is_err());
        drop(second);
        assert!(gate.enter(true).is_ok());
    }

    #[test]
    fn writer_excludes_readers_and_other_writers() {
        let gate = Gate::new();
        let writer = gate.enter(true).unwrap();
        assert!(gate.enter(false).is_err());
        assert!(gate.enter(true).is_err());
        drop(writer);
        assert!(gate.enter(false).is_ok());
    }

    #[test]
    fn leases_can_move_to_workers_and_release_on_exit() {
        let gate = Gate::new();
        let lease = gate.enter(true).unwrap();
        std::thread::scope(|scope| {
            scope.spawn(move || drop(lease)).join().unwrap();
        });
        assert!(gate.enter(true).is_ok());
    }

    #[test]
    fn independent_child_gates_allow_parallel_scans() {
        let directory = Gate::new();
        let duplicate = Gate::new();
        let photo = Gate::new();
        let _first = (
            directory.enter(false).unwrap(),
            duplicate.enter(true).unwrap(),
        );
        let _second = (directory.enter(false).unwrap(), photo.enter(true).unwrap());
        assert!(directory.enter(true).is_err());
        assert!(duplicate.enter(false).is_err());
        assert!(photo.enter(false).is_err());
    }

    #[test]
    fn failed_child_acquisition_releases_parent_lease() {
        let directory = Gate::new();
        let child = Gate::new();
        let _writer = child.enter(true).unwrap();
        let acquire =
            || -> Result<_, String> { Ok((directory.enter(false)?, child.enter(false)?)) };
        assert!(acquire().is_err());
        assert!(directory.enter(true).is_ok());
    }

    #[test]
    fn used_identifiers_are_bounded_without_recycling() {
        let mut ids = UsedIds::default();
        for index in 0..MAX_JOB_IDS {
            ids.reserve(&format!("job-{index}")).unwrap();
        }
        assert!(ids.reserve("new-id").is_err());
        assert!(ids.reserve("job-0").is_err());
        assert_eq!(ids.0.len(), MAX_JOB_IDS);
    }
}
