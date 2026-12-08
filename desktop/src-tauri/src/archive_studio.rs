mod history;

mod advanced;

use fileworks::core::archive::{ArchiveFormat, ArchiveLimits};

use fileworks::core::archive::content::hash_archive;
use fileworks::core::archive::detection::detect_archive;

use fileworks::core::archive::gzip_io::{create_gzip, extract_gzip, inspect_gzip, verify_gzip};

use fileworks::core::archive::inspection::ArchiveReport;

use fileworks::core::archive::progress::{OperationControl, ProgressSnapshot};

use fileworks::core::archive::tar_extract::{extract_tar, inspect_tar, verify_tar};

use fileworks::core::archive::tar_io::create_tar;

use fileworks::core::archive::zip_extract::{extract_zip, inspect_zip, verify_zip};

use fileworks::core::archive::zip_io::{CompressionLevel, create_zip};

use serde::Deserialize;
use serde_json::{Value, json};

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

const MAX_ACTIVE_JOBS: usize = 4;

type JobMap = HashMap<String, OperationControl>;

static JOBS: OnceLock<Mutex<JobMap>> = OnceLock::new();

fn jobs() -> MutexGuard<'static, JobMap> {
    JOBS.get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

struct JobGuard {
    id: String,
}

impl JobGuard {
    fn register(id: String, control: OperationControl) -> io::Result<Self> {
        if id.is_empty()
            || id.len() > 80
            || !id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        {
            return Err(invalid("Invalid job ID"));
        }

        let mut active = jobs();

        if active.contains_key(&id) {
            return Err(invalid("Job ID is already active"));
        }

        if active.len() >= MAX_ACTIVE_JOBS {
            return Err(io::Error::other("Too many active archive operations"));
        }

        active.insert(id.clone(), control);

        Ok(Self { id })
    }
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        jobs().remove(&self.id);
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudioFormat {
    Zip,
    Tar,
    TarGz,
    Gzip,
}

impl From<StudioFormat> for ArchiveFormat {
    fn from(value: StudioFormat) -> Self {
        match value {
            StudioFormat::Zip => Self::Zip,
            StudioFormat::Tar => Self::Tar,
            StudioFormat::TarGz => Self::TarGz,
            StudioFormat::Gzip => Self::Gzip,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudioCompression {
    Store,
    Fast,
    Balanced,
    Maximum,
}

impl From<StudioCompression> for CompressionLevel {
    fn from(value: StudioCompression) -> Self {
        match value {
            StudioCompression::Store => Self::Store,
            StudioCompression::Fast => Self::Fast,
            StudioCompression::Balanced => Self::Balanced,
            StudioCompression::Maximum => Self::Maximum,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudioGoal {
    Compatibility,
    Speed,
    SmallestSize,
    UnixCompatibility,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum ArchiveRequest {
    Create {
        sources: Vec<PathBuf>,
        destination: PathBuf,
        format: StudioFormat,
        compression: StudioCompression,
    },

    Extract {
        source: PathBuf,
        destination: PathBuf,
    },

    Inspect {
        source: PathBuf,
    },

    Verify {
        source: PathBuf,
    },

    Hash {
        source: PathBuf,
    },

    Diff {
        left: PathBuf,
        right: PathBuf,
        #[serde(default)]
        deep: bool,
    },

    ManifestCreate {
        source: PathBuf,
        destination: Option<PathBuf>,
    },

    ManifestVerify {
        source: PathBuf,
        manifest: PathBuf,
    },

    Xray {
        source: PathBuf,
        #[serde(default)]
        verify: bool,
    },

    Simulate {
        source: PathBuf,
        destination: PathBuf,
    },

    Advise {
        sources: Vec<PathBuf>,
        goal: StudioGoal,
    },
}

fn detect_format(source: &Path) -> io::Result<ArchiveFormat> {
    detect_archive(source)?
        .content
        .ok_or_else(|| invalid("Unrecognized archive format"))
}

fn progress_json(snapshot: ProgressSnapshot) -> Value {
    json!({
        "status": format!("{:?}", snapshot.status)
            .to_ascii_lowercase(),

        "processed_bytes": snapshot.processed_bytes,
        "total_bytes": snapshot.total_bytes,

        "processed_entries": snapshot.processed_entries,
        "total_entries": snapshot.total_entries,

        "elapsed_seconds": snapshot.elapsed.as_secs_f64(),

        "bytes_per_second": snapshot.bytes_per_second,
        "remaining_seconds": snapshot.remaining_seconds,
        "percentage": snapshot.percentage,

        "cancellation_requested":
            snapshot.cancellation_requested
    })
}

fn with_json_fields<const N: usize>(mut object: Value, fields: [(&str, Value); N]) -> Value {
    for (key, value) in fields {
        object[key] = value;
    }

    object
}

fn report_json(report: &ArchiveReport) -> Value {
    let entries: Vec<Value> = report
        .entries
        .iter()
        .map(|entry| {
            json!({
                "name": entry.name,
                "directory": entry.directory,
                "original_bytes": entry.original_bytes,
                "compressed_bytes": entry.compressed_bytes,
                "crc32": entry.crc32
            })
        })
        .collect();

    with_json_fields(
        json!({
            "format": report.format.extension(),
            "archive_bytes": report.archive_bytes,
            "original_bytes": report.total_bytes,
            "files": report.file_count(),
            "directories": report.directory_count(),
            "integrity": format!("{:?}", report.integrity),
        }),
        [("entries", Value::Array(entries))],
    )
}

fn inspect(source: &Path, verify: bool, limits: ArchiveLimits) -> io::Result<ArchiveReport> {
    match (detect_format(source)?, verify) {
        (ArchiveFormat::Zip, false) => inspect_zip(source, limits),

        (ArchiveFormat::Zip, true) => verify_zip(source, limits),

        (format @ (ArchiveFormat::Tar | ArchiveFormat::TarGz), false) => {
            inspect_tar(source, format, limits)
        }

        (format @ (ArchiveFormat::Tar | ArchiveFormat::TarGz), true) => {
            verify_tar(source, format, limits)
        }

        (ArchiveFormat::Gzip, false) => inspect_gzip(source, limits),

        (ArchiveFormat::Gzip, true) => verify_gzip(source, limits),
    }
}

fn hash_hex(hash: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";

    let mut output = String::with_capacity(64);

    for &byte in hash {
        output.push(HEX[(byte >> 4) as usize] as char);
        output.push(HEX[(byte & 15) as usize] as char);
    }

    output
}

fn run_request(request: ArchiveRequest) -> io::Result<Value> {
    let limits = ArchiveLimits::default();

    match request {
        ArchiveRequest::Create {
            sources,
            destination,
            format,
            compression,
        } => {
            let format = ArchiveFormat::from(format);
            let level = CompressionLevel::from(compression);

            if sources.is_empty() {
                return Err(invalid("Select at least one source"));
            }

            if format == ArchiveFormat::Gzip && sources.len() != 1 {
                return Err(invalid("GZIP requires exactly one source file"));
            }

            if format == ArchiveFormat::Tar && level != CompressionLevel::Store {
                return Err(invalid("Uncompressed TAR requires the store level"));
            }

            let result = match format {
                ArchiveFormat::Zip => create_zip(&sources, &destination, level, limits)?,

                ArchiveFormat::Tar | ArchiveFormat::TarGz => {
                    create_tar(&sources, &destination, format, level, limits)?
                }

                ArchiveFormat::Gzip => create_gzip(&sources[0], &destination, level, limits)?,
            };

            Ok(json!({
                "operation": "create",
                "format": format.extension(),
                "destination": result.destination,
                "entries": result.entries,
                "original_bytes": result.original_bytes,
                "archive_bytes": result.archive_bytes
            }))
        }

        ArchiveRequest::Extract {
            source,
            destination,
        } => {
            let format = detect_format(&source)?;

            match format {
                ArchiveFormat::Zip => {
                    extract_zip(&source, &destination, limits)?;
                }

                ArchiveFormat::Tar | ArchiveFormat::TarGz => {
                    extract_tar(&source, &destination, format, limits)?;
                }

                ArchiveFormat::Gzip => {
                    extract_gzip(&source, &destination, limits)?;
                }
            }

            Ok(json!({
                "operation": "extract",
                "format": format.extension(),
                "destination": destination
            }))
        }

        ArchiveRequest::Inspect { source } => {
            let report = inspect(&source, false, limits)?;

            Ok(with_json_fields(
                json!({
                    "operation": "inspect",
                }),
                [("archive", report_json(&report))],
            ))
        }

        ArchiveRequest::Verify { source } => {
            let report = inspect(&source, true, limits)?;

            Ok(with_json_fields(
                json!({
                    "operation": "verify",
                }),
                [("archive", report_json(&report))],
            ))
        }

        ArchiveRequest::Hash { source } => {
            let report = hash_archive(&source, limits)?;

            let hashes: Vec<Value> = report
                .hashes
                .iter()
                .map(|(name, hash)| {
                    json!({
                        "name": name,
                        "sha256": hash_hex(hash)
                    })
                })
                .collect();

            Ok(with_json_fields(
                json!({
                    "operation": "hash",
                }),
                [
                    ("archive", report_json(&report.archive)),
                    ("hashes", Value::Array(hashes)),
                ],
            ))
        }

        ArchiveRequest::Diff { left, right, deep } => advanced::diff(&left, &right, deep, limits),

        ArchiveRequest::ManifestCreate {
            source,
            destination,
        } => advanced::manifest_create(&source, destination.as_deref(), limits),

        ArchiveRequest::ManifestVerify { source, manifest } => {
            advanced::manifest_verify(&source, &manifest, limits)
        }

        ArchiveRequest::Xray { source, verify } => advanced::xray(&source, verify, limits),

        ArchiveRequest::Simulate {
            source,
            destination,
        } => advanced::simulate(&source, &destination, limits),

        ArchiveRequest::Advise { sources, goal } => advanced::advise(&sources, goal, limits),
    }
}

#[tauri::command]
pub async fn archive_studio_run(
    app: tauri::AppHandle,
    job_id: String,
    request: ArchiveRequest,
) -> Result<Value, String> {
    use tauri::Manager;

    let app_root = app
        .path()
        .app_local_data_dir()
        .map_err(|error| error.to_string())?;
    let journal_path = app_root.join("journal");

    let control = OperationControl::new(None, None);

    let guard =
        JobGuard::register(job_id.clone(), control.clone()).map_err(|error| error.to_string())?;

    tauri::async_runtime::spawn_blocking(move || {
        let _guard = guard;

        let mut history = history::RecordState::default();

        let result = control.run(|| {
            history::protect_application_request(&app_root, &request)?;
            history::run_recorded(&journal_path, request, &mut history)
        });

        let progress = progress_json(control.snapshot());

        match result {
            Ok(data) => with_json_fields(
                json!({
                    "job_id": job_id,
                    "ok": true,
                    "progress": progress,
                    "history_id": history.id,
                    "history_warning": history.warning
                }),
                [("data", data)],
            ),

            Err(error) => json!({
                "job_id": job_id,
                "ok": false,
                "error": error.to_string(),
                "progress": progress,
                "history_id": history.id,
                "history_warning": history.warning
            }),
        }
    })
    .await
    .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn archive_studio_progress(job_id: String) -> Option<Value> {
    let control = jobs().get(&job_id).cloned()?;

    Some(progress_json(control.snapshot()))
}

#[tauri::command]
pub fn archive_studio_cancel(job_id: String) -> bool {
    let control = jobs().get(&job_id).cloned();

    if let Some(control) = control {
        control.cancel();
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests;
