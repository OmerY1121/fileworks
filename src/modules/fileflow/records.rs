//! Explicit action recording and local, write-once workflow storage.
use super::{
    Action, FORMAT_VERSION, MAX_ACTIONS, Trigger, Workflow, WorkflowError, inputs::check_directory,
};
use crate::core::{
    directory_move::directory_identity,
    hashing::{open_checked, verify_checked},
};
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
};

/// The host records explicit actions it has observed. Recording and editing
/// only build a manual workflow; replay goes through ordinary preview and review.
#[derive(Debug)]
pub struct Recorder {
    workflow: Workflow,
}

impl Recorder {
    pub fn new(name: String) -> Self {
        Self {
            workflow: Workflow {
                name,
                trigger: Trigger::Manual {},
                conditions: vec![],
                actions: vec![],
            },
        }
    }

    pub fn record(&mut self, action: Action) -> Result<(), WorkflowError> {
        self.workflow.actions.push(action);
        if let Err(error) = self.workflow.validate() {
            self.workflow.actions.pop();
            return Err(error);
        }
        Ok(())
    }

    pub fn replace(&mut self, index: usize, action: Action) -> Result<(), WorkflowError> {
        let slot = self
            .workflow
            .actions
            .get_mut(index)
            .ok_or(WorkflowError::Invalid("Unknown recorded action"))?;
        let previous = std::mem::replace(slot, action);
        if let Err(error) = self.workflow.validate() {
            self.workflow.actions[index] = previous;
            return Err(error);
        }
        Ok(())
    }

    pub fn remove(&mut self, index: usize) -> Result<Action, WorkflowError> {
        if index >= self.workflow.actions.len() {
            return Err(WorkflowError::Invalid("Unknown recorded action"));
        }
        Ok(self.workflow.actions.remove(index))
    }

    pub fn finish(self) -> Result<Workflow, WorkflowError> {
        self.workflow.validate()?;
        Ok(self.workflow)
    }
}

#[derive(Debug, Clone, Copy)]
pub enum DefinitionKind {
    Workflow,
    Template,
}

impl DefinitionKind {
    fn prefix(self) -> &'static str {
        match self {
            Self::Workflow => "workflow",
            Self::Template => "template",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryOutcome {
    Previewed,
    Approved,
    Rejected,
    Completed,
    Interrupted,
}

/// History contains counts and status. It carries no paths or file contents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryEntry {
    pub unix_seconds: u64,
    pub actions: usize,
    pub outcome: HistoryOutcome,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HistoryDocument {
    version: u32,
    entry: HistoryEntry,
}

#[derive(Debug)]
pub struct LocalStore {
    root: PathBuf,
    identity: crate::core::identity::FileIdentity,
}

impl LocalStore {
    pub fn create(root: &Path) -> Result<Self, WorkflowError> {
        if !root.is_absolute()
            || root
                .components()
                .any(|part| part == std::path::Component::ParentDir)
        {
            return Err(WorkflowError::Invalid("Invalid workflow storage root"));
        }
        for ancestor in root.ancestors() {
            match std::fs::symlink_metadata(ancestor) {
                Ok(_) => {
                    check_directory(ancestor)?;
                    break;
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(WorkflowError::Io(error)),
            }
        }
        std::fs::create_dir_all(root).map_err(WorkflowError::Io)?;
        Self::open(root)
    }

    /// Open a directory selected by the trusted host for private local storage.
    pub fn open(root: &Path) -> Result<Self, WorkflowError> {
        check_directory(root)?;
        Ok(Self {
            root: root.into(),
            identity: directory_identity(root).map_err(WorkflowError::Io)?,
        })
    }

    pub fn save(
        &self,
        kind: DefinitionKind,
        id: &str,
        workflow: &Workflow,
    ) -> Result<(), WorkflowError> {
        self.write(kind.prefix(), id, &workflow.to_json()?)
    }

    pub fn load(&self, kind: DefinitionKind, id: &str) -> Result<Workflow, WorkflowError> {
        self.read(kind.prefix(), id, |file| Workflow::from_json(file))
    }

    pub fn save_history(&self, id: &str, entry: HistoryEntry) -> Result<(), WorkflowError> {
        check_history(entry)?;
        let data = serde_json::to_vec(&HistoryDocument {
            version: FORMAT_VERSION,
            entry,
        })
        .map_err(WorkflowError::Json)?;
        self.write("history", id, &data)
    }

    pub fn load_history(&self, id: &str) -> Result<HistoryEntry, WorkflowError> {
        self.read("history", id, |file| {
            const MAX_HISTORY_BYTES: u64 = 4096;
            let mut data = Vec::new();
            file.take(MAX_HISTORY_BYTES + 1)
                .read_to_end(&mut data)
                .map_err(WorkflowError::Io)?;
            if data.len() as u64 > MAX_HISTORY_BYTES {
                return Err(WorkflowError::LimitExceeded(
                    "Workflow history entry is too large",
                ));
            }
            let document: HistoryDocument =
                serde_json::from_slice(&data).map_err(WorkflowError::Json)?;
            if document.version != FORMAT_VERSION {
                return Err(WorkflowError::UnsupportedVersion(document.version));
            }
            check_history(document.entry)?;
            Ok(document.entry)
        })
    }

    fn verify_root(&self) -> Result<(), WorkflowError> {
        check_directory(&self.root)?;
        if directory_identity(&self.root).map_err(WorkflowError::Io)? != self.identity {
            return Err(WorkflowError::Invalid("Workflow storage directory changed"));
        }
        Ok(())
    }

    fn path(&self, prefix: &str, id: &str) -> Result<PathBuf, WorkflowError> {
        if id.is_empty()
            || id.len() > 64
            || !id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(WorkflowError::Invalid("Invalid workflow record identifier"));
        }
        Ok(self.root.join(format!("{prefix}-{id}.json")))
    }

    fn read<T>(
        &self,
        prefix: &str,
        id: &str,
        read: impl FnOnce(&std::fs::File) -> Result<T, WorkflowError>,
    ) -> Result<T, WorkflowError> {
        self.verify_root()?;
        let path = self.path(prefix, id)?;
        let (file, metadata) = open_checked(&path).map_err(WorkflowError::Io)?;
        let result = read(&file)?;
        verify_checked(&path, &file, &metadata).map_err(WorkflowError::Io)?;
        self.verify_root()?;
        Ok(result)
    }

    fn write(&self, prefix: &str, id: &str, data: &[u8]) -> Result<(), WorkflowError> {
        self.verify_root()?;
        let path = self.path(prefix, id)?;
        let mut staged = tempfile::Builder::new()
            .prefix(".fileworks-record-")
            .tempfile_in(&self.root)
            .map_err(WorkflowError::Io)?;
        staged.write_all(data).map_err(WorkflowError::Io)?;
        staged.as_file().sync_all().map_err(WorkflowError::Io)?;
        self.verify_root()?;
        let metadata = staged.as_file().metadata().map_err(WorkflowError::Io)?;
        verify_checked(staged.path(), staged.as_file(), &metadata).map_err(WorkflowError::Io)?;
        staged
            .persist_noclobber(path)
            .map_err(|error| WorkflowError::Io(error.error))?;
        #[cfg(unix)]
        std::fs::File::open(&self.root)
            .and_then(|root| root.sync_all())
            .map_err(WorkflowError::Io)?;
        Ok(())
    }
}

fn check_history(entry: HistoryEntry) -> Result<(), WorkflowError> {
    if entry.actions > MAX_ACTIONS {
        return Err(WorkflowError::LimitExceeded(
            "Too many workflow history actions",
        ));
    }
    Ok(())
}
