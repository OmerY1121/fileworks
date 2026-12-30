//! FileFlow v1 workflow definitions, bounded JSON interchange and file action planning.
//! Paths in documents are portable paths relative to roots supplied by the caller.
pub mod engine;
pub mod inputs;
pub mod preview;
pub mod records;
pub mod reviewed_action;
pub mod safety;

use crate::core::{
    archive::validate_entry_path,
    compare_merge::CompareError,
    moving::{MoveDecision, MovePlan, plan_move},
    operations::{ConflictPolicy, CopyPlan, plan_copy},
};
use serde::{Deserialize, Serialize};
use std::{
    error::Error,
    fmt,
    io::{self, Read},
    path::{Path, PathBuf},
};

pub const FORMAT_VERSION: u32 = 1;
pub const MAX_DOCUMENT_BYTES: usize = 1024 * 1024;
pub const MAX_ACTIONS: usize = 64;
pub const MAX_CONDITIONS: usize = 64;
const MAX_TEXT_BYTES: usize = 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workflow {
    pub name: String,
    pub trigger: Trigger,
    /// All conditions must match. An empty list imposes no filters.
    pub conditions: Vec<Condition>,
    /// Actions are listed in execution order.
    pub actions: Vec<Action>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Trigger {
    Manual {},
    FileCreated { folder: String },
    FileModified { folder: String },
    UsbConnected { volume_label: String },
    Interval { seconds: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Condition {
    Extension { value: String },
    NameContains { value: String },
    PathPrefix { path: String },
    Size { min_bytes: u64, max_bytes: u64 },
    ModifiedAfter { unix_seconds: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    CopyOriginal {},
    Copy { destination: String },
    Move { destination: String },
    Rename { destination: String },
    Zip { destination: String },
    Hash {},
    Compare { other: String },
    Sync { destination: String },
}

#[derive(Debug)]
pub enum WorkflowError {
    Io(io::Error),
    Json(serde_json::Error),
    Compare(CompareError),
    UnsupportedVersion(u32),
    Invalid(&'static str),
    LimitExceeded(&'static str),
}

impl fmt::Display for WorkflowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "Workflow I/O error: {error}"),
            Self::Json(error) => write!(f, "Invalid workflow JSON: {error}"),
            Self::Compare(error) => write!(f, "Workflow comparison: {error}"),
            Self::UnsupportedVersion(version) => {
                write!(f, "Unsupported workflow version {version}")
            }
            Self::Invalid(message) | Self::LimitExceeded(message) => f.write_str(message),
        }
    }
}

impl Error for WorkflowError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Json(error) => Some(error),
            Self::Compare(error) => Some(error),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
struct Version {
    version: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    #[serde(rename = "version")]
    _version: u32,
    workflow: Workflow,
}

impl Workflow {
    pub fn validate(&self) -> Result<(), WorkflowError> {
        validate_text(&self.name)?;
        if self.actions.is_empty() {
            return Err(WorkflowError::Invalid("A workflow must have an action"));
        }
        if self.actions.len() > MAX_ACTIONS {
            return Err(WorkflowError::LimitExceeded("Too many workflow actions"));
        }
        if self.conditions.len() > MAX_CONDITIONS {
            return Err(WorkflowError::LimitExceeded("Too many workflow conditions"));
        }

        match &self.trigger {
            Trigger::FileCreated { folder } | Trigger::FileModified { folder } => {
                watch_path(folder)?;
            }
            Trigger::UsbConnected { volume_label } => validate_text(volume_label)?,
            Trigger::Interval { seconds: 0 } => {
                return Err(WorkflowError::Invalid("An interval must be positive"));
            }
            Trigger::Interval { .. } | Trigger::Manual {} => {}
        }

        for condition in &self.conditions {
            match condition {
                Condition::Extension { value } => {
                    validate_text(value)?;
                    if value.contains(['.', '/', '\\', ':']) {
                        return Err(WorkflowError::Invalid("Expected a bare file extension"));
                    }
                }
                Condition::NameContains { value } => validate_text(value)?,
                Condition::PathPrefix { path } => {
                    relative_path(path)?;
                }
                Condition::Size {
                    min_bytes,
                    max_bytes,
                } if min_bytes > max_bytes => {
                    return Err(WorkflowError::Invalid("Minimum size exceeds maximum size"));
                }
                Condition::Size { .. } | Condition::ModifiedAfter { .. } => {}
            }
        }

        for action in &self.actions {
            match action {
                Action::Copy { destination }
                | Action::Move { destination }
                | Action::Rename { destination }
                | Action::Sync { destination } => {
                    relative_path(destination)?;
                }
                Action::Zip { destination } => {
                    let path = relative_path(destination)?;
                    if !path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
                    {
                        return Err(WorkflowError::Invalid("Expected a .zip destination"));
                    }
                }
                Action::Compare { other } => {
                    relative_path(other)?;
                }
                Action::Hash {} | Action::CopyOriginal {} => {}
            }
        }
        Ok(())
    }

    /// Read one JSON document, inspecting at most one byte past the byte limit.
    pub fn from_json(reader: impl Read) -> Result<Self, WorkflowError> {
        let mut bytes = Vec::new();
        reader
            .take(MAX_DOCUMENT_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(WorkflowError::Io)?;
        check_document_size(&bytes)?;
        let header: Version = serde_json::from_slice(&bytes).map_err(WorkflowError::Json)?;
        if header.version != FORMAT_VERSION {
            return Err(WorkflowError::UnsupportedVersion(header.version));
        }
        let Document { workflow, .. } =
            serde_json::from_slice(&bytes).map_err(WorkflowError::Json)?;
        workflow.validate()?;
        Ok(workflow)
    }

    pub fn to_json(&self) -> Result<Vec<u8>, WorkflowError> {
        #[derive(Serialize)]
        struct DocumentRef<'a> {
            version: u32,
            workflow: &'a Workflow,
        }

        self.validate()?;
        let bytes = serde_json::to_vec(&DocumentRef {
            version: FORMAT_VERSION,
            workflow: self,
        })
        .map_err(WorkflowError::Json)?;
        check_document_size(&bytes)?;
        Ok(bytes)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum FileActionPlan {
    Copy(CopyPlan),
    Move(MovePlan),
}

impl Action {
    /// Prepare a single no-clobber plan with the existing file-operation engine.
    /// The caller supplies the concrete source and the selected destination root.
    pub fn plan_file(
        &self,
        source: &Path,
        destination_root: &Path,
    ) -> Result<FileActionPlan, WorkflowError> {
        if !source.is_absolute() || !destination_root.is_absolute() {
            return Err(WorkflowError::Invalid(
                "Workflow planning requires an absolute source and destination root",
            ));
        }
        let destination = match self {
            Self::CopyOriginal {} => {
                let name = source
                    .file_name()
                    .and_then(|n| n.to_str())
                    .ok_or(WorkflowError::Invalid("Expected a file name"))?;
                destination_root.join(relative_path(name)?)
            }
            Self::Copy { destination }
            | Self::Move { destination }
            | Self::Rename { destination } => destination_root.join(relative_path(destination)?),
            _ => {
                return Err(WorkflowError::Invalid(
                    "Workflow action does not produce a copy or move plan",
                ));
            }
        };
        if matches!(self, Self::Rename { .. }) && source.parent() != destination.parent() {
            return Err(WorkflowError::Invalid(
                "Workflow rename must stay in the source directory",
            ));
        }
        if matches!(self, Self::Copy { .. } | Self::CopyOriginal {}) {
            plan_copy(source, destination)
                .map(FileActionPlan::Copy)
                .map_err(WorkflowError::Io)
        } else {
            match plan_move(source, destination, ConflictPolicy::Reject)
                .map_err(WorkflowError::Io)?
            {
                MoveDecision::Planned(plan) => Ok(FileActionPlan::Move(plan)),
                MoveDecision::Skipped { .. } => {
                    Err(WorkflowError::Invalid("Workflow move could not be planned"))
                }
            }
        }
    }
}

fn check_document_size(bytes: &[u8]) -> Result<(), WorkflowError> {
    if bytes.len() > MAX_DOCUMENT_BYTES {
        return Err(WorkflowError::LimitExceeded(
            "Workflow document is too large",
        ));
    }
    Ok(())
}

fn validate_text(value: &str) -> Result<(), WorkflowError> {
    if value.len() > MAX_TEXT_BYTES {
        return Err(WorkflowError::LimitExceeded("Workflow field is too long"));
    }
    if value.trim().is_empty() || value.chars().any(char::is_control) {
        return Err(WorkflowError::Invalid("Invalid workflow text field"));
    }
    Ok(())
}

// Only a watch trigger can refer to the selected folder itself.
fn watch_path(value: &str) -> Result<PathBuf, WorkflowError> {
    if value == "." {
        Ok(PathBuf::new())
    } else {
        relative_path(value)
    }
}

fn relative_path(value: &str) -> Result<PathBuf, WorkflowError> {
    validate_text(value)?;
    validate_entry_path(value, false)
        .map_err(|_| WorkflowError::Invalid("Expected a portable relative workflow path"))
}
