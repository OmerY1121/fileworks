use super::*;

fn descriptor() -> VolumeDescriptor {
    VolumeDescriptor {
        root: PathBuf::from("/storage"),
        source: Some(OsString::from("/dev/test")),
        filesystem: Some("ext4".into()),
        kind: VolumeKind::Local,
        mount_id: Some(42),
    }
}

#[test]
fn calculates_used_space_and_percentage() {
    let space = VolumeSpace {
        total_bytes: 1000,
        free_bytes: 400,
        available_bytes: 350,
        scope: SpaceScope::Filesystem,
    };

    assert_eq!(space.used_bytes(), Some(600));
    assert_eq!(space.used_percent(), Some(60.0));
}

#[test]
fn quota_limited_space_is_not_misrepresented() {
    let space = VolumeSpace {
        total_bytes: 1000,
        free_bytes: 600,
        available_bytes: 300,
        scope: SpaceScope::CallerMayBeQuotaLimited,
    };

    assert_eq!(space.used_bytes(), None);
    assert_eq!(space.used_percent(), None);
}

#[test]
fn windows_space_without_visible_quota_difference() {
    let space = VolumeSpace {
        total_bytes: 1000,
        free_bytes: 250,
        available_bytes: 250,
        scope: SpaceScope::CallerMayBeQuotaLimited,
    };

    assert_eq!(space.used_bytes(), Some(750));
    assert_eq!(space.used_percent(), Some(75.0));
}

#[test]
fn invalid_and_empty_capacities_are_safe() {
    let invalid = VolumeSpace {
        total_bytes: 100,
        free_bytes: 200,
        available_bytes: 50,
        scope: SpaceScope::Filesystem,
    };

    assert_eq!(invalid.used_bytes(), None);

    let empty = VolumeSpace {
        total_bytes: 0,
        free_bytes: 0,
        available_bytes: 0,
        scope: SpaceScope::Filesystem,
    };

    assert_eq!(empty.used_bytes(), Some(0));
    assert_eq!(empty.used_percent(), None);
}

#[test]
fn offline_attributes_require_exclusion() {
    for attributes in [0x00000400, 0x00001000, 0x00040000, 0x00400000, 0x00401020] {
        assert!(windows_attributes_require_skip(attributes));
    }
}

#[test]
fn normal_attributes_are_not_excluded() {
    for attributes in [0, 0x01, 0x02, 0x10, 0x20, 0x200, 0x800] {
        assert!(!windows_attributes_require_skip(attributes));
    }
}

#[test]
fn disconnected_volume_is_rejected() {
    let volume = descriptor();

    let error = ensure_current(&volume, &[]).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

#[test]
fn changed_volume_is_rejected() {
    let previous = descriptor();
    let mut current = previous.clone();

    current.mount_id = Some(99);

    assert!(ensure_current(&previous, &[current]).is_err());
}

#[test]
fn ambiguous_mount_point_is_rejected() {
    let volume = descriptor();
    let mut other = volume.clone();

    other.mount_id = Some(99);

    assert!(ensure_current(&volume, &[volume.clone(), other],).is_err());
}

#[cfg(target_os = "linux")]
#[test]
fn parses_linux_mount_information() {
    let data = b"42 21 8:1 / / rw shared:1 - ext4 /dev/sda1 rw\n";

    let volumes = linux::parse_mountinfo(data).unwrap();

    assert_eq!(volumes.len(), 1);
    assert_eq!(volumes[0].root, PathBuf::from("/"));
    assert_eq!(volumes[0].mount_id, Some(42));
    assert_eq!(volumes[0].kind, VolumeKind::Local);
    assert_eq!(volumes[0].filesystem.as_deref(), Some("ext4"),);
}

#[cfg(target_os = "linux")]
#[test]
fn preserves_escaped_and_non_utf8_mount_paths() {
    use std::os::unix::ffi::OsStrExt;

    let data = b"42 21 8:1 / /media/My\\040Disk\\134\\377 rw - ext4 /dev/sda1 rw\n";

    let volumes = linux::parse_mountinfo(data).unwrap();

    assert_eq!(
        volumes[0].root.as_os_str().as_bytes(),
        b"/media/My Disk\\\xff",
    );
}

#[cfg(target_os = "linux")]
#[test]
fn classifies_network_memory_and_system_mounts() {
    let data = b"1 0 0:1 / /proc rw - proc proc rw\n\
2 0 0:2 / /remote rw - nfs server:/share rw\n\
3 0 0:3 / /memory rw - tmpfs tmpfs rw\n\
4 0 0:4 / / rw - overlay overlay rw\n";

    let volumes = linux::parse_mountinfo(data).unwrap();

    assert_eq!(volumes.len(), 3);

    assert!(
        volumes
            .iter()
            .any(|volume| volume.kind == VolumeKind::Network,)
    );

    assert!(
        volumes
            .iter()
            .any(|volume| volume.kind == VolumeKind::Memory,)
    );

    assert!(
        volumes
            .iter()
            .any(|volume| volume.kind == VolumeKind::Virtual,)
    );

    assert!(
        !volumes
            .iter()
            .any(|volume| volume.root == std::path::Path::new("/proc"),)
    );
}

#[cfg(target_os = "linux")]
#[test]
fn rejects_invalid_mount_records() {
    for data in [
        &b"invalid record\n"[..],
        &b"42 21 8:1 / relative rw - ext4 /dev/sda1 rw\n"[..],
        &b"42 21 8:1 / /bad\\999 rw - ext4 /dev/sda1 rw\n"[..],
    ] {
        assert!(linux::parse_mountinfo(data).is_err());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn discovers_and_probes_live_root_volume() {
    let volumes = list_volumes().unwrap();

    let root = volumes
        .iter()
        .find(|volume| volume.root == std::path::Path::new("/"))
        .expect("Root volume missing");

    let info = probe_volume(root).unwrap();

    assert!(info.space.total_bytes > 0);
    assert!(info.space.available_bytes <= info.space.free_bytes);

    assert!(info.space.used_bytes().is_some());
}

#[cfg(windows)]
#[test]
fn discovers_valid_windows_drive_roots() {
    let volumes = list_volumes().unwrap();

    assert!(!volumes.is_empty());

    for volume in volumes {
        let root = volume.root.to_string_lossy();
        let bytes = root.as_bytes();

        assert_eq!(bytes.len(), 3);
        assert!(bytes[0].is_ascii_uppercase());
        assert_eq!(bytes[1], b':');
        assert_eq!(bytes[2], b'\\');
    }
}
