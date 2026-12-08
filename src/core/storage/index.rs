use super::{
    FileCategory, ScanCancellation, ScanCompletion, ScanLimits, StorageFileMetadata,
    inspect_scanned_file, scan_with_control,
};
use crate::core::identity::FileIdentity;
use crate::core::scanner::ScanOptions;
use rusqlite::{Connection, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const APPLICATION_ID: i32 = 0x46574958;
const SCHEMA_VERSION: i32 = 1;
const MAX_INDEX_PATH_BYTES: usize = 128 * 1024;
const MAX_INDEX_OBSERVATION_BYTES: usize = 16 * 1024;

pub type IndexResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

type Timestamp = (bool, u64, u32);

fn timestamp(value: Option<SystemTime>) -> Option<Timestamp> {
    value.map(|time| match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => (false, duration.as_secs(), duration.subsec_nanos()),
        Err(error) => (
            true,
            error.duration().as_secs(),
            error.duration().subsec_nanos(),
        ),
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexObservation {
    pub identity: FileIdentity,
    pub category: FileCategory,
    pub logical_bytes: u64,
    pub allocated_bytes: Option<u64>,
    pub created: Option<Timestamp>,
    pub modified: Option<Timestamp>,
    pub hidden: bool,
    pub readonly: bool,
}

impl From<&StorageFileMetadata> for IndexObservation {
    fn from(value: &StorageFileMetadata) -> Self {
        Self {
            identity: value.identity.clone(),
            category: value.category,
            logical_bytes: value.logical_bytes,
            allocated_bytes: value.allocated_bytes,
            created: timestamp(value.metadata.created),
            modified: timestamp(value.metadata.modified),
            hidden: value.metadata.hidden,
            readonly: value.metadata.readonly,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexRecord {
    pub path: PathBuf,
    pub observation: IndexObservation,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct IndexChanges {
    pub added: u64,
    pub changed: u64,
    pub removed: u64,
    pub unchanged: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IndexRefresh {
    Updated(IndexChanges),
    Incomplete {
        completion: ScanCompletion,
        errors: u64,
        skipped: u64,
        filtered: u64,
    },
}

pub struct StorageIndex {
    connection: Connection,
    path: PathBuf,
}

#[cfg(unix)]
pub(super) fn encode_path(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;

    path.as_os_str().as_bytes().to_vec()
}

#[cfg(unix)]
pub(super) fn decode_path(bytes: Vec<u8>) -> io::Result<PathBuf> {
    use std::os::unix::ffi::OsStringExt;

    Ok(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

#[cfg(windows)]
pub(super) fn encode_path(path: &Path) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;

    path.as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(windows)]
pub(super) fn decode_path(bytes: Vec<u8>) -> io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;

    if !bytes.len().is_multiple_of(2) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid Windows path encoding",
        ));
    }

    let wide: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|chunk| u16::from_le_bytes(*chunk))
        .collect();

    Ok(PathBuf::from(std::ffi::OsString::from_wide(&wide)))
}

fn canonical_root(path: &Path) -> io::Result<PathBuf> {
    let metadata = fs::symlink_metadata(path)?;

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        if metadata.file_attributes() & 0x400 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Index root cannot be a reparse point",
            ));
        }
    }

    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Index root must be a regular directory",
        ));
    }

    fs::canonicalize(path)
}

fn index_files(path: &Path) -> Vec<PathBuf> {
    let mut paths = vec![path.to_path_buf()];

    for suffix in ["-journal", "-wal", "-shm"] {
        let mut name = path.as_os_str().to_os_string();
        name.push(suffix);
        paths.push(PathBuf::from(name));
    }

    paths
}

// SQLite may open these files independently. Reject unsafe existing entries before
// opening the database; this is not an atomic guarantee against external changes.
pub(super) fn validate_database_files(path: &Path) -> io::Result<()> {
    for candidate in index_files(path) {
        let metadata = match fs::symlink_metadata(&candidate) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Database and sidecars must be regular files",
            ));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if metadata.nlink() != 1 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Database hardlinks are not supported",
                ));
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Database reparse points are not supported",
                ));
            }
        }
    }
    Ok(())
}

impl StorageIndex {
    pub fn open(path: impl AsRef<Path>) -> IndexResult<Self> {
        let path = path.as_ref();

        validate_database_files(path)?;
        let mut connection = Connection::open(path)?;
        connection.pragma_update(None, "trusted_schema", false)?;

        connection.busy_timeout(Duration::from_secs(5))?;
        connection.pragma_update(None, "foreign_keys", true)?;
        connection.pragma_update(None, "temp_store", "FILE")?;

        {
            let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;

            let application_id: i32 =
                tx.pragma_query_value(None, "application_id", |row| row.get(0))?;

            let version: i32 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;

            if application_id == 0 && version == 0 {
                let tables: u64 = tx.query_row(
                    "SELECT COUNT(*) FROM sqlite_master
                     WHERE name NOT LIKE 'sqlite_%'",
                    [],
                    |row| row.get(0),
                )?;

                if tables != 0 {
                    return Err(
                        io::Error::other("Refusing to overwrite an unrelated database").into(),
                    );
                }

                tx.execute_batch(
                    "CREATE TABLE roots (
                        root BLOB PRIMARY KEY NOT NULL,
                        refreshed_at INTEGER NOT NULL
                    ) WITHOUT ROWID;

                    CREATE TABLE files (
                        root BLOB NOT NULL,
                        path BLOB NOT NULL,
                        observation BLOB NOT NULL,
                        PRIMARY KEY(root, path),
                        FOREIGN KEY(root)
                            REFERENCES roots(root)
                            ON DELETE CASCADE
                    ) WITHOUT ROWID;",
                )?;

                tx.pragma_update(None, "application_id", APPLICATION_ID)?;

                tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            } else if application_id != APPLICATION_ID || version != SCHEMA_VERSION {
                return Err(io::Error::other("Unsupported storage index database").into());
            }

            tx.commit()?;
        }

        Ok(Self {
            connection,
            path: fs::canonicalize(path)?,
        })
    }

    pub fn refresh(
        &mut self,
        root: impl AsRef<Path>,
        limits: ScanLimits,
        cancellation: &ScanCancellation,
    ) -> IndexResult<IndexRefresh> {
        let root = canonical_root(root.as_ref())?;
        let key = encode_path(&root);
        let excluded = index_files(&self.path);

        // Serialize concurrent refreshes.
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        let scan = scan_with_control(&root, &ScanOptions::default(), limits, cancellation, |_| {})?;

        let incomplete = |completion| IndexRefresh::Incomplete {
            completion,
            errors: scan.progress.errors,
            skipped: scan.progress.skipped_entries,
            filtered: scan.result.filtered_entries as u64,
        };

        if !scan.is_complete() {
            return Ok(incomplete(scan.completion));
        }

        tx.execute_batch(
            "CREATE TEMP TABLE incoming (
                path BLOB PRIMARY KEY NOT NULL,
                observation BLOB NOT NULL
            ) WITHOUT ROWID;",
        )?;

        {
            let mut insert = tx.prepare(
                "INSERT INTO incoming(path, observation)
                 VALUES (?1, ?2)",
            )?;

            for entry in &scan.result.files {
                if cancellation.is_cancelled() {
                    return Ok(incomplete(ScanCompletion::Cancelled));
                }

                if excluded.contains(&entry.path) {
                    continue;
                }

                let metadata = inspect_scanned_file(entry)?;

                let observation = IndexObservation::from(&metadata);

                let encoded = serde_json::to_vec(&observation)?;
                let path = encode_path(&entry.path);
                if path.len() > MAX_INDEX_PATH_BYTES || encoded.len() > MAX_INDEX_OBSERVATION_BYTES
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Index record exceeds size limits",
                    )
                    .into());
                }

                insert.execute(params![path, encoded])?;
            }
        }

        let count = |sql: &str| -> rusqlite::Result<u64> {
            tx.query_row(sql, params![&key], |row| row.get(0))
        };

        let changes = IndexChanges {
            added: count(
                "SELECT COUNT(*) FROM incoming i
                 LEFT JOIN files f
                 ON f.root = ?1 AND f.path = i.path
                 WHERE f.path IS NULL",
            )?,
            changed: count(
                "SELECT COUNT(*) FROM incoming i
                 JOIN files f
                 ON f.root = ?1 AND f.path = i.path
                 WHERE f.observation != i.observation",
            )?,
            unchanged: count(
                "SELECT COUNT(*) FROM incoming i
                 JOIN files f
                 ON f.root = ?1 AND f.path = i.path
                 WHERE f.observation = i.observation",
            )?,
            removed: count(
                "SELECT COUNT(*) FROM files f
                 LEFT JOIN incoming i ON i.path = f.path
                 WHERE f.root = ?1 AND i.path IS NULL",
            )?,
        };

        if cancellation.is_cancelled() {
            return Ok(incomplete(ScanCompletion::Cancelled));
        }

        tx.execute(
            "INSERT INTO roots(root, refreshed_at)
             VALUES (?1, unixepoch())
             ON CONFLICT(root) DO UPDATE SET
                refreshed_at = excluded.refreshed_at",
            params![&key],
        )?;

        tx.execute(
            "DELETE FROM files
             WHERE root = ?1
             AND NOT EXISTS (
                SELECT 1 FROM incoming i
                WHERE i.path = files.path
             )",
            params![&key],
        )?;

        tx.execute(
            "INSERT INTO files(root, path, observation)
             SELECT ?1, path, observation
             FROM incoming WHERE true
             ON CONFLICT(root, path) DO UPDATE SET
                observation = excluded.observation
             WHERE files.observation != excluded.observation",
            params![&key],
        )?;

        tx.execute_batch("DROP TABLE incoming;")?;
        tx.commit()?;

        Ok(IndexRefresh::Updated(changes))
    }

    pub fn count(&self, root: impl AsRef<Path>) -> IndexResult<u64> {
        let key = encode_path(&canonical_root(root.as_ref())?);

        Ok(self.connection.query_row(
            "SELECT COUNT(*) FROM files WHERE root = ?1",
            params![key],
            |row| row.get(0),
        )?)
    }

    pub fn page(
        &self,
        root: impl AsRef<Path>,
        offset: u32,
        limit: u32,
    ) -> IndexResult<Vec<IndexRecord>> {
        if limit == 0 || limit > 1000 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Page size must be between 1 and 1000",
            )
            .into());
        }

        let root = canonical_root(root.as_ref())?;
        let key = encode_path(&root);

        let mut statement = self.connection.prepare(
            "SELECT CASE WHEN length(path) <= ?4 THEN path END,
                    CASE WHEN length(observation) <= ?5 THEN observation END FROM files
             WHERE root = ?1
             ORDER BY path LIMIT ?2 OFFSET ?3",
        )?;

        let mut rows = statement.query(params![
            key,
            limit,
            offset,
            MAX_INDEX_PATH_BYTES as u32,
            MAX_INDEX_OBSERVATION_BYTES as u32,
        ])?;

        let mut result = Vec::new();

        while let Some(row) = rows.next()? {
            let path: Vec<u8> = row.get(0)?;
            let observation: Vec<u8> = row.get(1)?;

            let path = decode_path(path)?;
            if path == root
                || !path.starts_with(&root)
                || path
                    .components()
                    .any(|part| matches!(part, std::path::Component::ParentDir))
                || path.as_os_str().to_string_lossy().contains('\0')
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Invalid indexed file path",
                )
                .into());
            }
            result.push(IndexRecord {
                path,
                observation: serde_json::from_slice(&observation)?,
            });
        }

        Ok(result)
    }

    pub fn last_refresh(&self, root: impl AsRef<Path>) -> IndexResult<Option<i64>> {
        use rusqlite::OptionalExtension;

        let key = encode_path(&canonical_root(root.as_ref())?);

        Ok(self
            .connection
            .query_row(
                "SELECT refreshed_at FROM roots WHERE root = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn check_integrity(&self) -> IndexResult<()> {
        let result: String = self
            .connection
            .query_row("PRAGMA quick_check", [], |row| row.get(0))?;

        if result != "ok" {
            return Err(io::Error::other(result).into());
        }

        Ok(())
    }

    pub fn clear_root(&mut self, root: impl AsRef<Path>) -> IndexResult<()> {
        let key = encode_path(&canonical_root(root.as_ref())?);

        self.connection
            .execute("DELETE FROM roots WHERE root = ?1", params![key])?;

        Ok(())
    }

    pub fn clear_all(&mut self) -> IndexResult<()> {
        self.connection.execute("DELETE FROM roots", [])?;

        Ok(())
    }
}
