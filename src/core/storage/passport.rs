use super::index::{decode_path, encode_path, validate_database_files};
use super::{IndexObservation, IndexResult, ScanCancellation, read_storage_metadata};
use crate::core::hashing::{open_checked, verify_checked};
use crate::core::identity::identity_from_handle;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::io::{self, Read};
use std::path::Path;
use std::time::Duration;

const APPLICATION_ID: i32 = 0x46575050;
const SCHEMA_VERSION: i32 = 1;
const MAX_HISTORY: u32 = 10_000;
const MAX_PAGE_SIZE: u32 = 1000;

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn check_cancel(cancellation: &ScanCancellation) -> io::Result<()> {
    if cancellation.is_cancelled() {
        return Err(io::Error::other("File record operation cancelled"));
    }

    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassportObservation {
    pub path_bytes: Vec<u8>,
    pub path_display: String,
    pub metadata: IndexObservation,
    pub blake3: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassportEvent {
    pub sequence: u32,
    pub observed_at: i64,
    pub initial: bool,
    pub path_changed: bool,
    pub content_changed: bool,
    pub metadata_changed: bool,
    pub observation: PassportObservation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassportRecord {
    pub id: String,
    pub associated_source: Option<String>,
    pub latest: PassportEvent,
}

pub struct PassportStore {
    connection: Connection,
}

pub(super) fn observe(
    path: &Path,
    cancellation: &ScanCancellation,
) -> IndexResult<PassportObservation> {
    check_cancel(cancellation)?;

    if !path.is_absolute() {
        return Err(invalid("File record requires an absolute path").into());
    }

    let before = read_storage_metadata(path)?;

    let (mut file, metadata) = open_checked(path)?;

    if identity_from_handle(&file)? != before.identity
        || metadata.len() != before.logical_bytes
        || metadata.modified().ok() != before.metadata.modified
        || metadata.created().ok() != before.metadata.created
    {
        return Err(io::Error::other("File changed before calculating the checksum").into());
    }

    let mut hasher = blake3::Hasher::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut bytes_read = 0u64;

    loop {
        check_cancel(cancellation)?;

        let count = file.read(&mut buffer)?;

        if count == 0 {
            break;
        }

        bytes_read = bytes_read
            .checked_add(count as u64)
            .ok_or_else(|| io::Error::other("File size overflow"))?;

        if bytes_read > before.logical_bytes {
            return Err(io::Error::other("File grew while calculating the checksum").into());
        }

        hasher.update(&buffer[..count]);
    }

    verify_checked(path, &file, &metadata)?;

    let after = read_storage_metadata(path)?;

    if bytes_read != before.logical_bytes
        || IndexObservation::from(&before) != IndexObservation::from(&after)
    {
        return Err(io::Error::other("File changed while its history was being recorded").into());
    }

    check_cancel(cancellation)?;

    Ok(PassportObservation {
        path_bytes: encode_path(path),
        path_display: path.to_string_lossy().into_owned(),
        metadata: IndexObservation::from(&after),
        blake3: hasher.finalize().to_hex().to_string(),
    })
}

fn now(connection: &Connection) -> rusqlite::Result<i64> {
    connection.query_row("SELECT unixepoch()", [], |row| row.get(0))
}

fn append_event(tx: &Transaction<'_>, id: &str, event: &PassportEvent) -> IndexResult<()> {
    if event.sequence == 0 || event.sequence > MAX_HISTORY {
        return Err(invalid("File record history limit reached").into());
    }

    let data = serde_json::to_vec(event)?;

    tx.execute(
        "INSERT INTO events(passport_id, sequence, payload)
         VALUES (?1, ?2, ?3)",
        params![id, event.sequence, data],
    )?;

    Ok(())
}

fn load_record(connection: &Connection, id: &str) -> IndexResult<PassportRecord> {
    let row: Option<(Option<String>, Vec<u8>)> = connection
        .query_row(
            "SELECT p.associated_source, e.payload
             FROM passports p
             JOIN events e ON e.passport_id = p.id
             WHERE p.id = ?1
             ORDER BY e.sequence DESC
             LIMIT 1",
            params![id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;

    let (associated_source, payload) =
        row.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "File record not found"))?;

    Ok(PassportRecord {
        id: id.to_owned(),
        associated_source,
        latest: serde_json::from_slice(&payload)?,
    })
}

fn insert_passport(
    tx: &Transaction<'_>,
    observation: PassportObservation,
    source: Option<&str>,
) -> IndexResult<PassportRecord> {
    let id: String = tx.query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))?;

    let identity = serde_json::to_vec(&observation.metadata.identity)?;

    tx.execute(
        "INSERT INTO passports(id, identity, associated_source)
         VALUES (?1, ?2, ?3)",
        params![id, identity, source],
    )?;

    let event = PassportEvent {
        sequence: 1,
        observed_at: now(tx)?,
        initial: true,
        path_changed: false,
        content_changed: false,
        metadata_changed: false,
        observation,
    };

    append_event(tx, &id, &event)?;

    load_record(tx, &id)
}

impl PassportStore {
    pub fn open(path: impl AsRef<Path>) -> IndexResult<Self> {
        let path = path.as_ref();
        validate_database_files(path)?;
        let mut connection = Connection::open(path)?;
        connection.pragma_update(None, "trusted_schema", false)?;

        connection.busy_timeout(Duration::from_secs(5))?;
        connection.pragma_update(None, "foreign_keys", true)?;
        connection.pragma_update(None, "secure_delete", true)?;

        {
            let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;

            let application_id: i32 =
                tx.pragma_query_value(None, "application_id", |row| row.get(0))?;

            let version: i32 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;

            if application_id == 0 && version == 0 {
                let objects: u64 = tx.query_row(
                    "SELECT COUNT(*) FROM sqlite_master
                     WHERE name NOT LIKE 'sqlite_%'",
                    [],
                    |row| row.get(0),
                )?;

                if objects != 0 {
                    return Err(
                        invalid("Cannot store file history in an unrelated database").into(),
                    );
                }

                tx.execute_batch(
                    "CREATE TABLE passports (
                        id TEXT PRIMARY KEY NOT NULL,
                        identity BLOB UNIQUE NOT NULL,
                        associated_source TEXT,
                        FOREIGN KEY(associated_source)
                            REFERENCES passports(id)
                            ON DELETE SET NULL
                    );

                    CREATE TABLE events (
                        passport_id TEXT NOT NULL,
                        sequence INTEGER NOT NULL,
                        payload BLOB NOT NULL,
                        PRIMARY KEY(passport_id, sequence),
                        FOREIGN KEY(passport_id)
                            REFERENCES passports(id)
                            ON DELETE CASCADE
                    ) WITHOUT ROWID;",
                )?;

                tx.pragma_update(None, "application_id", APPLICATION_ID)?;

                tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            } else if application_id != APPLICATION_ID || version != SCHEMA_VERSION {
                return Err(invalid("Unsupported file record database").into());
            }

            tx.commit()?;
        }

        Ok(Self { connection })
    }

    pub fn track(
        &mut self,
        path: impl AsRef<Path>,
        cancellation: &ScanCancellation,
    ) -> IndexResult<PassportRecord> {
        let observation = observe(path.as_ref(), cancellation)?;

        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        let record = insert_passport(&tx, observation, None)?;

        check_cancel(cancellation)?;
        tx.commit()?;

        Ok(record)
    }

    pub fn get(&self, id: &str) -> IndexResult<PassportRecord> {
        load_record(&self.connection, id)
    }

    /// Observe the same file identity at its current path.
    /// A changed path does not prove a rename or move occurred.
    pub fn refresh(
        &mut self,
        id: &str,
        path: impl AsRef<Path>,
        cancellation: &ScanCancellation,
    ) -> IndexResult<PassportRecord> {
        let expected = self.get(id)?;
        let current = observe(path.as_ref(), cancellation)?;

        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        let previous = load_record(&tx, id)?;

        if previous != expected {
            return Err(invalid("File record changed during refresh").into());
        }
        let old = &previous.latest.observation;

        if current.metadata.identity != old.metadata.identity {
            return Err(invalid("File identity differs from tracked file record").into());
        }

        if &current == old {
            check_cancel(cancellation)?;
            tx.commit()?;
            return Ok(previous);
        }

        let event = PassportEvent {
            sequence: previous.latest.sequence + 1,
            observed_at: now(&tx)?,
            initial: false,
            path_changed: current.path_bytes != old.path_bytes,
            content_changed: current.blake3 != old.blake3,
            metadata_changed: current.metadata != old.metadata,
            observation: current,
        };

        append_event(&tx, id, &event)?;

        let record = load_record(&tx, id)?;

        check_cancel(cancellation)?;
        tx.commit()?;

        Ok(record)
    }

    /// Associate an independent file with a tracked source.
    /// Matching hashes do not prove historical ancestry.
    pub fn associate_copy(
        &mut self,
        source_id: &str,
        destination: impl AsRef<Path>,
        cancellation: &ScanCancellation,
    ) -> IndexResult<PassportRecord> {
        let source = self.get(source_id)?;

        let source_path = decode_path(source.latest.observation.path_bytes.clone())?;

        let current_source = observe(&source_path, cancellation)?;

        if current_source != source.latest.observation {
            return Err(invalid("Refresh source file record before association").into());
        }

        let target = observe(destination.as_ref(), cancellation)?;

        if target.metadata.identity == current_source.metadata.identity
            || target.metadata.logical_bytes != current_source.metadata.logical_bytes
            || target.blake3 != current_source.blake3
        {
            return Err(invalid("Independent matching copy required").into());
        }

        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        if load_record(&tx, source_id)? != source {
            return Err(invalid("Source file record changed during association").into());
        }

        let record = insert_passport(&tx, target, Some(source_id))?;

        check_cancel(cancellation)?;
        tx.commit()?;

        Ok(record)
    }

    pub fn history(&self, id: &str, offset: u32, limit: u32) -> IndexResult<Vec<PassportEvent>> {
        if limit == 0 || limit > MAX_PAGE_SIZE {
            return Err(invalid("Invalid file record page size").into());
        }

        self.get(id)?;

        let mut statement = self.connection.prepare(
            "SELECT payload FROM events
             WHERE passport_id = ?1
             ORDER BY sequence
             LIMIT ?2 OFFSET ?3",
        )?;

        let mut rows = statement.query(params![id, limit, offset])?;

        let mut result = Vec::new();

        while let Some(row) = rows.next()? {
            let payload: Vec<u8> = row.get(0)?;

            result.push(serde_json::from_slice(&payload)?);
        }

        Ok(result)
    }

    pub fn export_json(&self, id: &str) -> IndexResult<String> {
        let record = self.get(id)?;

        let mut history = Vec::new();
        let mut offset = 0u32;

        while offset < record.latest.sequence {
            let page = self.history(id, offset, MAX_PAGE_SIZE)?;

            if page.is_empty() {
                return Err(io::Error::other("Incomplete file record history").into());
            }

            offset += page.len() as u32;
            history.extend(page);
        }

        if offset != record.latest.sequence || self.get(id)? != record {
            return Err(io::Error::other("File record changed during export").into());
        }

        Ok(serde_json::to_string_pretty(&serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "platform": std::env::consts::OS,
            "hash_algorithm": "BLAKE3",
            "passport": record,
            "history": history
        }))?)
    }

    pub fn delete(&mut self, id: &str) -> IndexResult<bool> {
        let removed = self
            .connection
            .execute("DELETE FROM passports WHERE id = ?1", params![id])?;

        Ok(removed != 0)
    }

    pub fn clear_all(&mut self) -> IndexResult<()> {
        self.connection.execute("DELETE FROM passports", [])?;

        Ok(())
    }
}

impl PassportStore {
    pub(super) fn family_snapshot(
        &mut self,
        focus_id: &str,
        max_passports: u32,
    ) -> IndexResult<(Vec<PassportRecord>, Vec<PassportEvent>)> {
        let tx = self.connection.transaction()?;

        let focus = load_record(&tx, focus_id)?;

        let records = {
            let mut statement = tx.prepare(
                "SELECT p.id, p.associated_source, e.payload
                 FROM passports p
                 LEFT JOIN events e
                    ON e.passport_id = p.id
                    AND e.sequence = (
                        SELECT MAX(sequence)
                        FROM events
                        WHERE passport_id = p.id
                    )
                 ORDER BY p.id
                 LIMIT ?1",
            )?;

            let mut rows = statement.query(params![max_passports + 1])?;

            let mut records = Vec::new();

            while let Some(row) = rows.next()? {
                if records.len() >= max_passports as usize {
                    return Err(invalid("Too many related file records").into());
                }

                let payload: Vec<u8> = row.get(2)?;

                records.push(PassportRecord {
                    id: row.get(0)?,
                    associated_source: row.get(1)?,
                    latest: serde_json::from_slice(&payload)?,
                });
            }

            records
        };

        let history: Vec<PassportEvent> = {
            let mut statement = tx.prepare(
                "SELECT payload FROM events
                 WHERE passport_id = ?1
                 ORDER BY sequence
                 LIMIT ?2",
            )?;

            let mut rows = statement.query(params![focus_id, MAX_HISTORY + 1])?;

            let mut history = Vec::new();

            while let Some(row) = rows.next()? {
                if history.len() >= MAX_HISTORY as usize {
                    return Err(invalid("File record history limit reached").into());
                }

                let payload: Vec<u8> = row.get(0)?;

                history.push(serde_json::from_slice(&payload)?);
            }

            history
        };

        if history.len() != focus.latest.sequence as usize
            || history.last() != Some(&focus.latest)
            || history
                .iter()
                .enumerate()
                .any(|(index, event)| event.sequence as usize != index + 1)
        {
            return Err(invalid("Inconsistent file record history").into());
        }

        tx.commit()?;

        Ok((records, history))
    }
}

impl PassportStore {
    /// Read a bounded page of Passport records.
    pub fn list_records(&mut self, offset: u32, limit: u32) -> IndexResult<Vec<PassportRecord>> {
        if limit == 0 || limit > MAX_PAGE_SIZE {
            return Err(invalid("Invalid file record page size").into());
        }

        let tx = self.connection.transaction()?;

        let ids = {
            let mut statement = tx.prepare(
                "SELECT id FROM passports
                 ORDER BY id LIMIT ?1 OFFSET ?2",
            )?;

            statement
                .query_map(params![limit, offset], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };

        let mut records = Vec::with_capacity(ids.len());

        for id in ids {
            records.push(load_record(&tx, &id)?);
        }

        tx.commit()?;

        Ok(records)
    }
}
