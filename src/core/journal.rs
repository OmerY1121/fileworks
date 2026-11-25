use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationKind {
    Copy,
    Move,
    MoveFinalization,
    Rename,
    BatchCopy,
    DirectoryCopy,
    DirectoryMove,
    CreateDirectory,
    Overwrite,
    Undo,
    Trash,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationOutcome {
    Completed,
    Failed,
    Cancelled,
    SourceRetained,
    Partial,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationStart {
    pub id: String,
    pub kind: OperationKind,
    pub source: PathBuf,
    pub destination: Option<PathBuf>,
    pub bytes: u64,
    pub started_at: u64,

    #[serde(default)]
    pub fingerprint: Option<super::identity::FileFingerprint>,

    #[serde(default)]
    pub backup: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationFinish {
    pub id: String,
    pub outcome: OperationOutcome,
    pub finished_at: u64,
    pub hash: Option<String>,

    #[serde(default)]
    pub result_fingerprint: Option<super::identity::FileFingerprint>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalEntry {
    pub start: OperationStart,
    pub finish: Option<OperationFinish>,
}

impl JournalEntry {
    pub fn unresolved(&self) -> bool {
        self.finish.is_none()
    }
}

#[derive(Debug)]
pub struct Journal {
    root: PathBuf,
}

fn timestamp() -> io::Result<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .map_err(io::Error::other)
}

fn validate_id(id: &str) -> io::Result<()> {
    if !id.starts_with("op-")
        || id.len() <= 3
        || id.len() > 128
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid operation identifier",
        ));
    }

    Ok(())
}

fn persist_json<T: Serialize>(
    mut temporary: tempfile::NamedTempFile,
    path: &Path,
    value: &T,
) -> io::Result<()> {
    serde_json::to_writer(temporary.as_file_mut(), value).map_err(io::Error::other)?;

    temporary.as_file_mut().write_all(b"\n")?;
    temporary.as_file().sync_all()?;

    temporary
        .persist_noclobber(path)
        .map_err(|error| error.error)?;

    Ok(())
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> io::Result<T> {
    let (file, metadata) = super::hashing::open_checked(path)?;

    let result = serde_json::from_reader(&file).map_err(io::Error::other)?;

    super::hashing::verify_checked(path, &file, &metadata)?;

    Ok(result)
}

impl Journal {
    pub(super) fn root(&self) -> &Path {
        &self.root
    }

    pub fn open(root: impl AsRef<Path>) -> io::Result<Self> {
        let root = std::path::absolute(root)?;

        fs::create_dir_all(&root)?;
        super::operations::validate_parent(&root)?;

        Ok(Self {
            root: fs::canonicalize(root)?,
        })
    }

    fn start_path(&self, id: &str) -> PathBuf {
        self.root.join(format!("{id}.started.json"))
    }

    fn finish_path(&self, id: &str) -> PathBuf {
        self.root.join(format!("{id}.finished.json"))
    }

    pub fn begin(
        &self,
        kind: OperationKind,
        source: &Path,
        destination: Option<&Path>,
        bytes: u64,
    ) -> io::Result<String> {
        self.begin_with_fingerprint(kind, source, destination, bytes, None)
    }

    pub fn begin_with_fingerprint(
        &self,
        kind: OperationKind,
        source: &Path,
        destination: Option<&Path>,
        bytes: u64,
        fingerprint: Option<super::identity::FileFingerprint>,
    ) -> io::Result<String> {
        self.begin_record(kind, source, destination, bytes, fingerprint, None)
    }

    pub fn begin_overwrite(
        &self,
        source: &Path,
        destination: &Path,
        backup: &Path,
        bytes: u64,
        fingerprint: super::identity::FileFingerprint,
    ) -> io::Result<String> {
        self.begin_record(
            OperationKind::Overwrite,
            source,
            Some(destination),
            bytes,
            Some(fingerprint),
            Some(backup),
        )
    }

    pub(super) fn begin_overwrite_undo(
        &self,
        source: &Path,
        destination: &Path,
        backup: &Path,
        fingerprint: super::identity::FileFingerprint,
    ) -> io::Result<String> {
        self.begin_record(
            OperationKind::Undo,
            source,
            Some(destination),
            fingerprint.bytes,
            Some(fingerprint),
            Some(backup),
        )
    }

    pub(super) fn begin_move_finalization(
        &self,
        source: &Path,
        destination: &Path,
        recovery: &Path,
        fingerprint: super::identity::FileFingerprint,
    ) -> io::Result<String> {
        self.begin_record(
            OperationKind::MoveFinalization,
            source,
            Some(destination),
            fingerprint.bytes,
            Some(fingerprint),
            Some(recovery),
        )
    }

    fn begin_record(
        &self,
        kind: OperationKind,
        source: &Path,
        destination: Option<&Path>,
        bytes: u64,
        fingerprint: Option<super::identity::FileFingerprint>,
        backup: Option<&Path>,
    ) -> io::Result<String> {
        super::operations::validate_parent(&self.root)?;

        let temporary = tempfile::Builder::new()
            .prefix("op-")
            .suffix(".tmp")
            .rand_bytes(16)
            .tempfile_in(&self.root)?;

        let id = temporary
            .path()
            .file_stem()
            .and_then(|name| name.to_str())
            .ok_or_else(|| io::Error::other("Could not create operation identifier"))?
            .to_owned();

        validate_id(&id)?;

        let record = OperationStart {
            id: id.clone(),
            kind,
            source: std::path::absolute(source)?,
            destination: destination.map(std::path::absolute).transpose()?,
            bytes,
            started_at: timestamp()?,
            backup: backup.map(std::path::absolute).transpose()?,
            fingerprint,
        };

        persist_json(temporary, &self.start_path(&id), &record)?;

        Ok(id)
    }

    pub fn finish(
        &self,
        id: &str,
        outcome: OperationOutcome,
        hash: Option<String>,
        message: Option<String>,
    ) -> io::Result<()> {
        self.finish_with_fingerprint(id, outcome, hash, message, None)
    }

    pub fn finish_with_fingerprint(
        &self,
        id: &str,
        outcome: OperationOutcome,
        hash: Option<String>,
        message: Option<String>,
        result_fingerprint: Option<super::identity::FileFingerprint>,
    ) -> io::Result<()> {
        validate_id(id)?;

        super::operations::validate_parent(&self.root)?;

        let entry = self.get(id)?;

        if entry.finish.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Operation already finalized",
            ));
        }

        let record = OperationFinish {
            id: id.to_owned(),
            outcome,
            finished_at: timestamp()?,
            result_fingerprint,
            hash,
            message,
        };

        let temporary = tempfile::NamedTempFile::new_in(&self.root)?;

        persist_json(temporary, &self.finish_path(id), &record)
    }

    pub fn get(&self, id: &str) -> io::Result<JournalEntry> {
        validate_id(id)?;

        let start: OperationStart = read_json(&self.start_path(id))?;

        if start.id != id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Operation identifier mismatch",
            ));
        }

        let finish: Option<OperationFinish> = match read_json(&self.finish_path(id)) {
            Ok(record) => Some(record),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };

        if finish.as_ref().is_some_and(|record| record.id != id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Result identifier mismatch",
            ));
        }

        Ok(JournalEntry { start, finish })
    }

    pub fn entries(&self) -> io::Result<Vec<JournalEntry>> {
        let mut entries = Vec::new();

        for file in fs::read_dir(&self.root)? {
            let file = file?;
            let name = file.file_name();

            let Some(name) = name.to_str() else {
                continue;
            };

            if let Some(id) = name.strip_suffix(".started.json") {
                entries.push(self.get(id)?);
            }
        }

        entries.sort_by(|left, right| {
            right
                .start
                .started_at
                .cmp(&left.start.started_at)
                .then_with(|| left.start.id.cmp(&right.start.id))
        });

        Ok(entries)
    }

    pub fn unresolved(&self) -> io::Result<Vec<JournalEntry>> {
        Ok(self
            .entries()?
            .into_iter()
            .filter(JournalEntry::unresolved)
            .collect())
    }
}
