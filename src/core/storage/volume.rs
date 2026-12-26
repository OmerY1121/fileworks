use std::ffi::OsString;
use std::io;
#[cfg(windows)]
use std::path::Path;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeKind {
    Local,
    Removable,
    Network,
    Optical,
    Memory,
    Virtual,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeDescriptor {
    pub root: PathBuf,
    pub source: Option<OsString>,
    pub filesystem: Option<String>,
    pub kind: VolumeKind,
    pub mount_id: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpaceScope {
    Filesystem,
    CallerMayBeQuotaLimited,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VolumeSpace {
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub available_bytes: u64,
    pub scope: SpaceScope,
}

impl VolumeSpace {
    pub fn used_bytes(&self) -> Option<u64> {
        if self.available_bytes > self.free_bytes || self.available_bytes > self.total_bytes {
            return None;
        }

        if self.scope == SpaceScope::CallerMayBeQuotaLimited
            && self.available_bytes != self.free_bytes
        {
            return None;
        }

        self.total_bytes.checked_sub(self.free_bytes)
    }

    pub fn used_percent(&self) -> Option<f64> {
        if self.total_bytes == 0 {
            return None;
        }

        Some(self.used_bytes()? as f64 / self.total_bytes as f64 * 100.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeInfo {
    pub descriptor: VolumeDescriptor,
    pub label: Option<OsString>,
    pub filesystem: Option<String>,
    pub serial_number: Option<u32>,
    pub space: VolumeSpace,
}

fn ensure_current(volume: &VolumeDescriptor, current: &[VolumeDescriptor]) -> io::Result<()> {
    let mut matches = current.iter().filter(|entry| entry.root == volume.root);

    let first = matches.next();

    if matches.next().is_some() {
        return Err(io::Error::other("Ambiguous volume mount point"));
    }

    if first != Some(volume) {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "Volume is no longer available or has changed",
        ));
    }

    Ok(())
}

/// Query one selected volume without recursively scanning its files.
pub fn probe_volume(volume: &VolumeDescriptor) -> io::Result<VolumeInfo> {
    if matches!(volume.kind, VolumeKind::Network | VolumeKind::Optical) {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Network and optical volume probing is disabled",
        ));
    }

    ensure_current(volume, &list_volumes()?)?;

    let metadata = std::fs::symlink_metadata(&volume.root)?;

    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Volume root must be a directory",
        ));
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        if windows_attributes_require_skip(metadata.file_attributes()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Unsafe volume root",
            ));
        }
    }

    let info = probe_native(volume)?;

    ensure_current(volume, &list_volumes()?)?;

    Ok(info)
}

/// Conservative exclusion of reparse points and offline data.
#[cfg(any(windows, test))]
pub(crate) fn windows_attributes_require_skip(attributes: u32) -> bool {
    const REPARSE_POINT: u32 = 0x00000400;
    const OFFLINE: u32 = 0x00001000;
    const RECALL_ON_OPEN: u32 = 0x00040000;
    const RECALL_ON_DATA_ACCESS: u32 = 0x00400000;

    attributes & (REPARSE_POINT | OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::os::unix::ffi::OsStringExt;

    fn invalid_mountinfo() -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, "Invalid mountinfo record")
    }

    fn unescape(value: &[u8]) -> io::Result<OsString> {
        let mut output = Vec::with_capacity(value.len());
        let mut i = 0;

        while i < value.len() {
            if value[i] != b'\\' {
                output.push(value[i]);
                i += 1;
                continue;
            }

            let digits = value.get(i + 1..i + 4).ok_or_else(invalid_mountinfo)?;

            if !digits.iter().all(|digit| matches!(*digit, b'0'..=b'7')) {
                return Err(invalid_mountinfo());
            }

            let decoded = u16::from(digits[0] - b'0') * 64
                + u16::from(digits[1] - b'0') * 8
                + u16::from(digits[2] - b'0');

            if decoded == 0 || decoded > 255 {
                return Err(invalid_mountinfo());
            }

            output.push(decoded as u8);
            i += 4;
        }

        Ok(OsString::from_vec(output))
    }

    fn classify(filesystem: &str, source: &[u8]) -> Option<VolumeKind> {
        match filesystem {
            "proc" | "sysfs" | "devpts" | "cgroup" | "cgroup2" | "securityfs" | "debugfs"
            | "tracefs" | "configfs" | "pstore" | "mqueue" | "autofs" | "binfmt_misc"
            | "devtmpfs" | "fusectl" | "nsfs" => None,

            "nfs" | "nfs4" | "cifs" | "smb3" | "9p" | "ceph" | "fuse.sshfs" => {
                Some(VolumeKind::Network)
            }

            "tmpfs" | "ramfs" | "hugetlbfs" => Some(VolumeKind::Memory),

            "overlay" => Some(VolumeKind::Virtual),

            "iso9660" | "udf" => Some(VolumeKind::Optical),

            _ if source.starts_with(b"/dev/") => Some(VolumeKind::Local),

            _ => Some(VolumeKind::Unknown),
        }
    }

    pub(super) fn parse_mountinfo(input: &[u8]) -> io::Result<Vec<VolumeDescriptor>> {
        let mut volumes = Vec::new();

        for line in input.split(|byte| *byte == b'\n') {
            if line.is_empty() {
                continue;
            }

            let fields: Vec<&[u8]> = line
                .split(|byte| *byte == b' ')
                .filter(|field| !field.is_empty())
                .collect();

            let separator = fields
                .iter()
                .position(|field| *field == b"-")
                .ok_or_else(invalid_mountinfo)?;

            if separator < 6 || fields.len() < separator + 4 {
                return Err(invalid_mountinfo());
            }

            let mount_id = std::str::from_utf8(fields[0])
                .ok()
                .and_then(|value| value.parse::<u64>().ok())
                .ok_or_else(invalid_mountinfo)?;

            let root = PathBuf::from(unescape(fields[4])?);

            if !root.is_absolute() {
                return Err(invalid_mountinfo());
            }

            let filesystem =
                std::str::from_utf8(fields[separator + 1]).map_err(|_| invalid_mountinfo())?;

            let source = fields[separator + 2];

            let Some(kind) = classify(filesystem, source) else {
                continue;
            };

            volumes.push(VolumeDescriptor {
                root,
                source: Some(unescape(source)?),
                filesystem: Some(filesystem.to_owned()),
                kind,
                mount_id: Some(mount_id),
            });
        }

        volumes.sort_by(|a, b| a.root.cmp(&b.root).then(a.mount_id.cmp(&b.mount_id)));

        Ok(volumes)
    }
}

#[cfg(target_os = "linux")]
pub fn list_volumes() -> io::Result<Vec<VolumeDescriptor>> {
    linux::parse_mountinfo(&std::fs::read("/proc/self/mountinfo")?)
}

#[cfg(target_os = "linux")]
fn probe_native(volume: &VolumeDescriptor) -> io::Result<VolumeInfo> {
    let stats = fs2::statvfs(&volume.root)?;

    Ok(VolumeInfo {
        descriptor: volume.clone(),
        label: None,
        filesystem: volume.filesystem.clone(),
        serial_number: None,
        space: VolumeSpace {
            total_bytes: stats.total_space(),
            free_bytes: stats.free_space(),
            available_bytes: stats.available_space(),
            scope: SpaceScope::Filesystem,
        },
    })
}

#[cfg(windows)]
fn wide_path(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;

    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(windows)]
pub fn list_volumes() -> io::Result<Vec<VolumeDescriptor>> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};

    // GetLogicalDrives returns a bitmask of drive letters.
    let mask = unsafe { GetLogicalDrives() };

    if mask == 0 {
        return Err(io::Error::last_os_error());
    }

    let mut volumes = Vec::new();

    for index in 0..26u8 {
        if mask & (1u32 << index) == 0 {
            continue;
        }

        let root = PathBuf::from(format!("{}:\\", char::from(b'A' + index)));

        let wide = wide_path(&root);

        let kind = match unsafe { GetDriveTypeW(wide.as_ptr()) } {
            2 => VolumeKind::Removable,
            3 => VolumeKind::Local,
            4 => VolumeKind::Network,
            5 => VolumeKind::Optical,
            6 => VolumeKind::Memory,
            _ => VolumeKind::Unknown,
        };

        volumes.push(VolumeDescriptor {
            root,
            source: None,
            filesystem: None,
            kind,
            mount_id: None,
        });
    }

    Ok(volumes)
}

#[cfg(windows)]
fn windows_volume_details(root: &[u16]) -> io::Result<(OsString, String, u32)> {
    use std::os::windows::ffi::OsStringExt;
    use std::ptr::null_mut;
    use windows_sys::Win32::Storage::FileSystem::GetVolumeInformationW;

    let mut label = [0u16; 261];
    let mut filesystem = [0u16; 261];
    let mut serial = 0u32;

    let success = unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            &mut serial,
            null_mut(),
            null_mut(),
            filesystem.as_mut_ptr(),
            filesystem.len() as u32,
        )
    };

    if success == 0 {
        return Err(io::Error::last_os_error());
    }

    let label_end = label
        .iter()
        .position(|value| *value == 0)
        .unwrap_or(label.len());

    let fs_end = filesystem
        .iter()
        .position(|value| *value == 0)
        .unwrap_or(filesystem.len());

    Ok((
        OsString::from_wide(&label[..label_end]),
        String::from_utf16_lossy(&filesystem[..fs_end]),
        serial,
    ))
}

/// Enumerate mounted drive letters whose storage descriptor confirms a USB bus.
#[cfg(windows)]
pub(crate) fn usb_volume_labels() -> io::Result<Vec<(PathBuf, u32, String)>> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        Storage::FileSystem::{
            BusTypeUsb, CreateFileW, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
            OPEN_EXISTING,
        },
        System::{
            IO::DeviceIoControl,
            Ioctl::{
                IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR,
                STORAGE_PROPERTY_QUERY, StorageDeviceProperty,
            },
        },
    };

    let mut found = Vec::new();
    for volume in list_volumes()? {
        if !matches!(volume.kind, VolumeKind::Local | VolumeKind::Removable) {
            continue;
        }
        let root = wide_path(&volume.root);
        // list_volumes supplies only drive-letter roots, never user-supplied device paths.
        let device = [92, 92, 46, 92, root[0], 58, 0];
        let handle = unsafe {
            CreateFileW(
                device.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            continue;
        }
        // The handle is used only for the read-only storage descriptor request.
        let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
        let query = STORAGE_PROPERTY_QUERY {
            PropertyId: StorageDeviceProperty,
            QueryType: PropertyStandardQuery,
            ..Default::default()
        };
        let mut descriptor = [0u8; 4096];
        let mut returned = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                handle.as_raw_handle(),
                IOCTL_STORAGE_QUERY_PROPERTY,
                (&raw const query).cast(),
                std::mem::size_of_val(&query) as u32,
                descriptor.as_mut_ptr().cast(),
                descriptor.len() as u32,
                &mut returned,
                null_mut(),
            )
        };
        let bus = std::mem::offset_of!(STORAGE_DEVICE_DESCRIPTOR, BusType);
        if ok == 0
            || (returned as usize) < bus + 4
            || descriptor[bus..bus + 4] != BusTypeUsb.to_le_bytes()
        {
            continue;
        }
        if let Ok((label, _, serial)) = windows_volume_details(&root)
            && let Ok(label) = label.into_string()
            && !label.is_empty()
        {
            found.push((volume.root, serial, label));
        }
    }
    Ok(found)
}

#[cfg(windows)]
fn probe_native(volume: &VolumeDescriptor) -> io::Result<VolumeInfo> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let wide = wide_path(&volume.root);
    let before = windows_volume_details(&wide)?;

    let mut available = 0u64;
    let mut total = 0u64;
    let mut free = 0u64;

    let success =
        unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut available, &mut total, &mut free) };

    if success == 0 {
        return Err(io::Error::last_os_error());
    }

    let after = windows_volume_details(&wide)?;

    if before != after {
        return Err(io::Error::other("Volume changed during inspection"));
    }

    let (label, filesystem, serial) = after;

    Ok(VolumeInfo {
        descriptor: volume.clone(),
        label: Some(label),
        filesystem: Some(filesystem),
        serial_number: Some(serial),
        space: VolumeSpace {
            total_bytes: total,
            free_bytes: free,
            available_bytes: available,
            scope: SpaceScope::CallerMayBeQuotaLimited,
        },
    })
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn list_volumes() -> io::Result<Vec<VolumeDescriptor>> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Volume discovery is not supported on this platform",
    ))
}

#[cfg(not(any(target_os = "linux", windows)))]
fn probe_native(_volume: &VolumeDescriptor) -> io::Result<VolumeInfo> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Volume probing is not supported on this platform",
    ))
}

#[cfg(test)]
mod tests;
