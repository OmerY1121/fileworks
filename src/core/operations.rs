use super::hashing::{open_checked, verify_checked};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyPlan {
    pub source_identity: super::identity::FileIdentity,
    pub source: PathBuf,
    pub destination: PathBuf,
    pub bytes: u64,
}

pub(crate) fn validate_parent(path: &Path) -> io::Result<()> {
    for ancestor in path.ancestors().filter(|p| !p.as_os_str().is_empty()) {
        #[cfg(windows)]
        if matches!(
            ancestor.components().next_back(),
            Some(std::path::Component::Prefix(_))
        ) {
            break;
        }
        validate_directory(ancestor)?;
    }
    Ok(())
}

fn validate_directory(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;

    if metadata.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Symbolic link destinations are not supported",
        ));
    }

    if !metadata.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            "Destination parent is not a directory",
        ));
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        const REPARSE_POINT: u32 = 0x400;

        if metadata.file_attributes() & REPARSE_POINT != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Reparse point destinations are not supported",
            ));
        }
    }

    Ok(())
}

fn check_name(path: &Path) -> io::Result<()> {
    if path
        .components()
        .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Unresolved parent traversal",
        ));
    }
    #[cfg(windows)]
    for component in path.components() {
        if let std::path::Component::Normal(name) = component {
            let name = name.to_string_lossy();
            if name.contains(':') || name.ends_with(['.', ' ']) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Ambiguous Windows file path",
                ));
            }
        }
    }
    Ok(())
}

pub(crate) fn validate_destination(path: &Path) -> io::Result<()> {
    check_name(path)?;
    if path.file_name().is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid destination file name",
        ));
    }

    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Missing destination parent"))?;

    validate_parent(parent)?;

    match fs::symlink_metadata(path) {
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Destination already exists",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

pub fn plan_copy(source: impl AsRef<Path>, destination: impl AsRef<Path>) -> io::Result<CopyPlan> {
    let source = std::path::absolute(source)?;
    let destination = std::path::absolute(destination)?;

    check_name(&source)?;
    validate_parent(
        source
            .parent()
            .ok_or_else(|| io::Error::other("Missing source parent"))?,
    )?;
    let (file, metadata) = open_checked(&source)?;

    validate_destination(&destination)?;
    verify_checked(&source, &file, &metadata)?;

    Ok(CopyPlan {
        source_identity: super::identity::identity_from_handle(&file)?,
        source,
        destination,
        bytes: metadata.len(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyResult {
    pub source: PathBuf,
    pub destination: PathBuf,
    pub bytes_copied: u64,
    pub hash: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyPhase {
    Copying,
    Verifying,
    Publishing,
    Completed,
}

#[derive(Debug, Clone)]
pub struct CopyProgress {
    pub phase: CopyPhase,
    pub bytes_copied: u64,
    pub total_bytes: u64,
    pub elapsed: std::time::Duration,
    pub bytes_per_second: f64,
    pub remaining_seconds: Option<f64>,
}

impl CopyProgress {
    pub fn percentage(&self) -> f64 {
        if self.total_bytes == 0 {
            return 100.0;
        }

        (self.bytes_copied as f64 / self.total_bytes as f64 * 100.0).clamp(0.0, 100.0)
    }
}

#[derive(Debug)]
pub struct CopyCancelled;

impl std::fmt::Display for CopyCancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Copy operation cancelled")
    }
}

impl std::error::Error for CopyCancelled {}

pub(super) fn check_cancel(cancel: &std::sync::atomic::AtomicBool) -> io::Result<()> {
    use std::sync::atomic::Ordering;

    if cancel.load(Ordering::Relaxed) {
        Err(io::Error::other(CopyCancelled))
    } else {
        Ok(())
    }
}

struct CancelReader<'a, R> {
    reader: R,
    cancel: &'a std::sync::atomic::AtomicBool,
}

impl<R: io::Read> io::Read for CancelReader<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        check_cancel(self.cancel)?;
        self.reader.read(buffer)
    }
}

// A callback may replace the temporary path. Never let automatic cleanup
// remove a file whose identity no longer matches our open handle.
fn check_stage(
    temp: &tempfile::NamedTempFile,
    parent: &Path,
    id: &super::identity::FileIdentity,
) -> io::Result<()> {
    validate_parent(parent)?;
    if &super::directory_move::directory_identity(parent)? != id
        || super::identity::file_identity(temp.path())?
            != super::identity::identity_from_handle(temp.as_file())?
    {
        return Err(io::Error::other("Staging location changed"));
    }
    Ok(())
}

pub fn execute_copy(plan: &CopyPlan) -> io::Result<CopyResult> {
    let cancel = std::sync::atomic::AtomicBool::new(false);

    execute_copy_with_progress(plan, &cancel, |_| {})
}

pub fn execute_copy_with_progress(
    plan: &CopyPlan,
    cancel: &std::sync::atomic::AtomicBool,
    on_progress: impl FnMut(CopyProgress),
) -> io::Result<CopyResult> {
    execute_copy_checked(plan, cancel, on_progress, None)
}

#[derive(Debug)]
pub(crate) struct CopyExpectation {
    pub hash: String,
    pub destination_parent: super::identity::FileIdentity,
}

pub(crate) fn execute_copy_checked(
    plan: &CopyPlan,
    cancel: &std::sync::atomic::AtomicBool,
    mut on_progress: impl FnMut(CopyProgress),
    expected: Option<&CopyExpectation>,
) -> io::Result<CopyResult> {
    use super::hashing::{BUFFER_SIZE, HashAlgorithm, hash_snapshot_buffered};
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::time::Instant;

    check_cancel(cancel)?;

    let current = plan_copy(&plan.source, &plan.destination)?;

    if current.bytes != plan.bytes {
        return Err(io::Error::other("Source size changed since planning"));
    }

    if current.source_identity != plan.source_identity {
        return Err(io::Error::other("Source identity changed since planning"));
    }

    let (mut source, metadata) = open_checked(&current.source)?;

    if super::identity::identity_from_handle(&source)? != plan.source_identity {
        return Err(io::Error::other("Source identity changed before copying"));
    }

    if metadata.len() != current.bytes {
        return Err(io::Error::other("Source size changed before copying"));
    }

    let parent = current
        .destination
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Missing destination parent"))?;

    let parent_id = super::directory_move::directory_identity(parent)?;
    if expected.is_some_and(|value| value.destination_parent != parent_id) {
        return Err(io::Error::other(
            "Approved copy destination directory changed",
        ));
    }
    let start = Instant::now();

    let mut report = |phase: CopyPhase, bytes: u64| {
        let elapsed = start.elapsed();
        let seconds = elapsed.as_secs_f64();

        let speed = if phase == CopyPhase::Copying && seconds > 0.0 {
            bytes as f64 / seconds
        } else {
            0.0
        };

        let remaining = if speed > 0.0 {
            Some(current.bytes.saturating_sub(bytes) as f64 / speed)
        } else {
            None
        };

        on_progress(CopyProgress {
            phase,
            bytes_copied: bytes,
            total_bytes: current.bytes,
            elapsed,
            bytes_per_second: speed,
            remaining_seconds: remaining,
        });
    };

    report(CopyPhase::Copying, 0);
    check_cancel(cancel)?;

    validate_destination(&current.destination)?;
    if super::directory_move::directory_identity(parent)? != parent_id {
        return Err(io::Error::other("Destination directory changed"));
    }
    // Avoid staging a large partial file on a known-full volume. A later write
    // or sync can still fail, so keep all existing cleanup and publish checks.
    if current.bytes >= 64 * 1024 * 1024 {
        check_capacity(current.bytes, fs2::available_space(parent))?;
    }
    let mut temporary = tempfile::Builder::new()
        .prefix(".fileworks-")
        .suffix(".part")
        .tempfile_in(parent)?;

    temporary.disable_cleanup(true);
    let prepare = (|| -> io::Result<(u64, String)> {
        let mut buffer = vec![0u8; current.bytes.clamp(1, BUFFER_SIZE as u64) as usize];
        let mut bytes_copied = 0u64;

        while bytes_copied < current.bytes {
            check_cancel(cancel)?;

            let remaining = current.bytes - bytes_copied;

            let limit = remaining.min(BUFFER_SIZE as u64) as usize;

            let count = match source.read(&mut buffer[..limit]) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "Incomplete file copy",
                    ));
                }
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                    continue;
                }
                Err(error) => return Err(error),
            };

            check_cancel(cancel)?;

            temporary.as_file_mut().write_all(&buffer[..count])?;

            bytes_copied += count as u64;

            report(CopyPhase::Copying, bytes_copied);
        }

        check_cancel(cancel)?;

        verify_checked(&current.source, &source, &metadata)?;

        report(CopyPhase::Verifying, bytes_copied);
        check_cancel(cancel)?;

        report(CopyPhase::Publishing, bytes_copied);
        check_cancel(cancel)?;
        check_stage(&temporary, parent, &parent_id)?;
        source.seek(SeekFrom::Start(0))?;

        let source_hash = hash_snapshot_buffered(
            CancelReader {
                reader: &mut source,
                cancel,
            },
            current.bytes,
            HashAlgorithm::Blake3,
            &mut buffer,
        )?;

        temporary.as_file_mut().seek(SeekFrom::Start(0))?;

        let copied_hash = hash_snapshot_buffered(
            CancelReader {
                reader: temporary.as_file_mut(),
                cancel,
            },
            current.bytes,
            HashAlgorithm::Blake3,
            &mut buffer,
        )?;

        if source_hash != copied_hash {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Copy verification failed",
            ));
        }
        if expected.is_some_and(|value| value.hash != copied_hash) {
            return Err(io::Error::other("Approved copy source content changed"));
        }

        check_cancel(cancel)?;

        temporary.as_file().sync_all()?;

        verify_checked(&current.source, &source, &metadata)?;

        validate_destination(&current.destination)?;

        validate_parent(
            current
                .source
                .parent()
                .ok_or_else(|| io::Error::other("Missing source parent"))?,
        )?;
        if super::identity::file_identity(&current.source)? != current.source_identity {
            return Err(io::Error::other("Source changed before publication"));
        }
        check_cancel(cancel)?;
        Ok((bytes_copied, copied_hash))
    })();
    check_stage(&temporary, parent, &parent_id)?;
    temporary.disable_cleanup(false);
    let (bytes_copied, copied_hash) = prepare?;
    check_cancel(cancel)?;

    temporary
        .persist_noclobber(&current.destination)
        .map_err(|error| error.error)?;

    report(CopyPhase::Completed, bytes_copied);

    Ok(CopyResult {
        source: current.source,
        destination: current.destination,
        bytes_copied,
        hash: copied_hash,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConflictPolicy {
    #[default]
    Reject,
    Skip,
    Rename,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyDecision {
    Planned(CopyPlan),
    Skipped {
        source: PathBuf,
        destination: PathBuf,
    },
}

const MAX_RENAME_ATTEMPTS: u32 = 10_000;

fn numbered_destination(destination: &Path, number: u32) -> io::Result<PathBuf> {
    let stem = destination
        .file_stem()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid destination name"))?;

    let mut name = stem.to_os_string();

    name.push(format!(" ({number})"));

    if let Some(extension) = destination.extension() {
        name.push(".");
        name.push(extension);
    }

    Ok(destination.with_file_name(name))
}

pub fn plan_copy_with_policy(
    source: impl AsRef<Path>,
    destination: impl AsRef<Path>,
    policy: ConflictPolicy,
) -> io::Result<CopyDecision> {
    let source = std::path::absolute(source)?;
    let destination = std::path::absolute(destination)?;

    match plan_copy(&source, &destination) {
        Ok(plan) => {
            return Ok(CopyDecision::Planned(plan));
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            if policy == ConflictPolicy::Reject {
                return Err(error);
            }
        }
        Err(error) => return Err(error),
    }

    match policy {
        ConflictPolicy::Reject => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Destination already exists",
        )),

        ConflictPolicy::Skip => Ok(CopyDecision::Skipped {
            source,
            destination,
        }),

        ConflictPolicy::Rename => {
            for number in 1..=MAX_RENAME_ATTEMPTS {
                let candidate = numbered_destination(&destination, number)?;

                match plan_copy(&source, &candidate) {
                    Ok(plan) => {
                        return Ok(CopyDecision::Planned(plan));
                    }
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                        continue;
                    }
                    Err(error) => return Err(error),
                }
            }

            Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Could not find an available destination name",
            ))
        }
    }
}

fn check_capacity(required: u64, available: io::Result<u64>) -> io::Result<()> {
    if let Ok(bytes) = available
        && bytes < required
    {
        return Err(io::Error::new(
            io::ErrorKind::StorageFull,
            "Insufficient destination space for verified copy",
        ));
    }
    Ok(())
}

#[test]
fn capacity_preflight_preserves_unknown_volume_support() {
    assert_eq!(
        check_capacity(100, Ok(99)).unwrap_err().kind(),
        io::ErrorKind::StorageFull
    );
    assert!(check_capacity(100, Ok(100)).is_ok());
    assert!(check_capacity(100, Err(io::Error::other("unavailable"))).is_ok());
}
