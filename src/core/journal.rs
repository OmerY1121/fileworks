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
    ArchiveCreate,
    ArchiveExtract,
    ArchiveInspect,
    ArchiveVerify,
    ArchiveHash,
    ArchiveDiff,
    ArchiveXray,
    ArchiveManifestCreate,
    ArchiveManifestVerify,
    ArchiveSimulate,
    ArchiveAdvise,
}

impl OperationKind {
    pub fn is_archive(self) -> bool {
        matches!(
            self,
            Self::ArchiveCreate
                | Self::ArchiveExtract
                | Self::ArchiveInspect
                | Self::ArchiveVerify
                | Self::ArchiveHash
                | Self::ArchiveDiff
                | Self::ArchiveXray
                | Self::ArchiveManifestCreate
                | Self::ArchiveManifestVerify
                | Self::ArchiveSimulate
                | Self::ArchiveAdvise
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationOutcome {
    Completed,
    Failed,
    Cancelled,
    SourceRetained,
    Partial,
    Unconfirmed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationStart {
    pub id: String,
    pub kind: OperationKind,
    pub source: PathBuf,
    pub destination: Option<PathBuf>,
    pub bytes: u64,
    pub started_at: u64,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub archive_inputs: Vec<PathBuf>,

    #[serde(default)]
    pub fingerprint: Option<super::identity::FileFingerprint>,

    #[serde(default)]
    pub backup: Option<PathBuf>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_delivery_package: Option<String>,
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
    identity: super::identity::FileIdentity,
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

const MAX_RECORD_BYTES: u64 = 8 * 1024 * 1024;

fn check_size(bytes: u64) -> io::Result<()> {
    if bytes > MAX_RECORD_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Journal record exceeds 8 MiB",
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
    check_size(temporary.as_file().metadata()?.len())?;
    temporary.as_file().sync_all()?;

    temporary
        .persist_noclobber(path)
        .map_err(|error| error.error)?;

    Ok(())
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> io::Result<T> {
    let (file, metadata) = super::hashing::open_checked(path)?;

    use std::io::Read;
    check_size(metadata.len())?;
    let mut bytes = Vec::new();
    (&file).take(metadata.len() + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != metadata.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Journal record changed",
        ));
    }
    let result = serde_json::from_slice(&bytes).map_err(io::Error::other)?;

    super::hashing::verify_checked(path, &file, &metadata)?;

    Ok(result)
}

impl Journal {
    pub(super) fn root(&self) -> &Path {
        &self.root
    }

    pub(super) fn verify_root(&self) -> io::Result<()> {
        super::operations::validate_parent(&self.root)?;
        if super::directory_move::directory_identity(&self.root)? != self.identity {
            return Err(io::Error::other("Journal directory changed"));
        }
        Ok(())
    }

    pub fn open(root: impl AsRef<Path>) -> io::Result<Self> {
        let root = std::path::absolute(root)?;

        for ancestor in root.ancestors() {
            match fs::symlink_metadata(ancestor) {
                Ok(_) => {
                    super::operations::validate_parent(ancestor)?;
                    break;
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            }
        }
        fs::create_dir_all(&root)?;
        super::operations::validate_parent(&root)?;

        Ok(Self {
            identity: super::directory_move::directory_identity(&root)?,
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
        self.persist_start(OperationStart {
            id: String::new(),
            kind,
            source: std::path::absolute(source)?,
            destination: destination.map(std::path::absolute).transpose()?,
            bytes,
            started_at: timestamp()?,
            backup: backup.map(std::path::absolute).transpose()?,
            fingerprint,
            archive_inputs: Vec::new(),
            expected_delivery_package: None,
        })
    }

    pub fn begin_archive(
        &self,
        kind: OperationKind,
        inputs: &[PathBuf],
        destination: Option<&Path>,
    ) -> io::Result<String> {
        self.begin_archive_record(kind, inputs, destination, None)
    }

    pub(crate) fn begin_delivery_publication(
        &self,
        inputs: &[PathBuf],
        destination: &Path,
        package_id: String,
    ) -> io::Result<String> {
        self.begin_archive_record(
            OperationKind::ArchiveCreate,
            inputs,
            Some(destination),
            Some(package_id),
        )
    }

    fn begin_archive_record(
        &self,
        kind: OperationKind,
        inputs: &[PathBuf],
        destination: Option<&Path>,
        expected_delivery_package: Option<String>,
    ) -> io::Result<String> {
        if !kind.is_archive() || inputs.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid archive journal record",
            ));
        }

        if inputs.len() > 4096 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Too many archive input paths",
            ));
        }

        let archive_inputs = inputs
            .iter()
            .map(std::path::absolute)
            .collect::<io::Result<Vec<_>>>()?;

        let path_bytes: usize = archive_inputs
            .iter()
            .map(|path| path.as_os_str().as_encoded_bytes().len())
            .sum();

        if path_bytes > 1024 * 1024 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Archive input path limit exceeded",
            ));
        }

        self.persist_start(OperationStart {
            id: String::new(),
            kind,
            source: archive_inputs[0].clone(),
            destination: destination.map(std::path::absolute).transpose()?,
            bytes: 0,
            started_at: timestamp()?,
            backup: None,
            fingerprint: None,
            archive_inputs,
            expected_delivery_package,
        })
    }

    fn persist_start(&self, mut record: OperationStart) -> io::Result<String> {
        self.verify_root()?;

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

        record.id = id.clone();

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

        self.verify_root()?;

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

        self.verify_root()?;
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
        self.verify_root()?;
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
