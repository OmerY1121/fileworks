use super::hashing::{open_checked, verify_checked};
use super::operations::{ConflictPolicy, CopyDecision, CopyPlan, plan_copy_with_policy};
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovePlan {
    copy_plan: CopyPlan,
    identity: super::identity::FileIdentity,
}

impl MovePlan {
    pub(super) fn identity(&self) -> &super::identity::FileIdentity {
        &self.identity
    }

    pub fn source(&self) -> &Path {
        &self.copy_plan.source
    }

    pub fn destination(&self) -> &Path {
        &self.copy_plan.destination
    }

    pub fn bytes(&self) -> u64 {
        self.copy_plan.bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoveDecision {
    Planned(MovePlan),
    Skipped {
        source: PathBuf,
        destination: PathBuf,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveResult {
    pub source: PathBuf,
    pub destination: PathBuf,
    pub bytes_moved: u64,
}

pub fn plan_move(
    source: impl AsRef<Path>,
    destination: impl AsRef<Path>,
    policy: ConflictPolicy,
) -> io::Result<MoveDecision> {
    match plan_copy_with_policy(source, destination, policy)? {
        CopyDecision::Planned(copy_plan) => Ok(MoveDecision::Planned(MovePlan {
            identity: copy_plan.source_identity.clone(),
            copy_plan,
        })),

        CopyDecision::Skipped {
            source,
            destination,
        } => Ok(MoveDecision::Skipped {
            source,
            destination,
        }),
    }
}

#[cfg(target_os = "linux")]
pub(super) fn rename_no_replace(source: &Path, destination: &Path) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let source = CString::new(source.as_os_str().as_bytes())?;

    let destination = CString::new(destination.as_os_str().as_bytes())?;

    // Both paths are valid, null-terminated C strings.
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            source.as_ptr(),
            libc::AT_FDCWD,
            destination.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };

    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(windows)]
pub(super) fn rename_no_replace(source: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;

    fn wide_path(path: &Path) -> io::Result<Vec<u16>> {
        let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();

        if wide.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Path contains a null character",
            ));
        }

        wide.push(0);
        Ok(wide)
    }

    let source = wide_path(source)?;
    let destination = wide_path(destination)?;

    // Flags are zero to prohibit replacement
    // and cross-volume copy-and-delete.
    let result = unsafe { MoveFileExW(source.as_ptr(), destination.as_ptr(), 0) };

    if result != 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
pub(super) fn rename_no_replace(_source: &Path, _destination: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Safe move is not supported on this platform",
    ))
}

pub fn execute_move(plan: &MovePlan) -> io::Result<MoveResult> {
    let current = super::operations::plan_copy(plan.source(), plan.destination())?;

    if current.bytes != plan.bytes() {
        return Err(io::Error::other("Source size changed since planning"));
    }

    let (file, metadata) = open_checked(&current.source)?;

    if metadata.len() != current.bytes {
        return Err(io::Error::other("Source size changed before moving"));
    }

    verify_checked(&current.source, &file, &metadata)?;

    if super::identity::identity_from_handle(&file)? != *plan.identity() {
        return Err(io::Error::other(
            "Source file identity changed since planning",
        ));
    }

    super::operations::validate_parent(
        plan.source()
            .parent()
            .ok_or_else(|| io::Error::other("Missing source parent"))?,
    )?;
    super::operations::validate_destination(plan.destination())?;
    if super::identity::file_identity(plan.source())? != *plan.identity() {
        return Err(io::Error::other("Move source identity changed"));
    }
    rename_no_replace(&current.source, &current.destination)?;

    Ok(MoveResult {
        source: current.source,
        destination: current.destination,
        bytes_moved: current.bytes,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoveOutcome {
    Moved(MoveResult),
    SourceRetained(super::operations::CopyResult),
}

fn is_cross_volume_error(error: &io::Error) -> bool {
    #[cfg(target_os = "linux")]
    let platform_match = error.raw_os_error() == Some(libc::EXDEV);

    #[cfg(windows)]
    let platform_match = error.raw_os_error() == Some(17);

    #[cfg(not(any(target_os = "linux", windows)))]
    let platform_match = false;

    platform_match || error.kind() == io::ErrorKind::CrossesDevices
}

pub fn stage_cross_volume_move(plan: &MovePlan) -> io::Result<super::operations::CopyResult> {
    use super::operations::execute_copy;

    // Keep the original until recovery support is available.
    execute_copy(&plan.copy_plan)
}

pub fn execute_move_with_fallback(plan: &MovePlan) -> io::Result<MoveOutcome> {
    match execute_move(plan) {
        Ok(result) => Ok(MoveOutcome::Moved(result)),

        Err(error) if is_cross_volume_error(&error) => {
            let result = stage_cross_volume_move(plan)?;

            Ok(MoveOutcome::SourceRetained(result))
        }

        Err(error) => Err(error),
    }
}
