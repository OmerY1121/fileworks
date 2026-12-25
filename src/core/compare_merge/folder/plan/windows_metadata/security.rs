//! Handle-based owner and DACL access. No token adjustments or SACL changes.
use crate::core::identity::identity_from_handle;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::{
    GetSecurityInfo, SE_FILE_OBJECT, SetSecurityInfo,
};
use windows_sys::Win32::Security::{
    ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, GetAce, GetLengthSid, GetSecurityDescriptorControl,
    IsValidAcl, IsValidSid, OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED, UNPROTECTED_DACL_SECURITY_INFORMATION,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, READ_CONTROL, WRITE_DAC, WRITE_OWNER,
};

pub(super) struct Security {
    descriptor: PSECURITY_DESCRIPTOR,
    owner: PSID,
    dacl: *mut ACL,
    protected: bool,
}

impl Drop for Security {
    fn drop(&mut self) {
        // SAFETY: GetSecurityInfo allocates one descriptor. All other pointers
        // borrow it, and this non-cloneable owner releases it exactly once.
        unsafe {
            LocalFree(self.descriptor);
        }
    }
}

impl Security {
    pub(super) fn read(file: &File) -> io::Result<Self> {
        let mut descriptor = null_mut();
        let mut owner = null_mut();
        let mut dacl = null_mut();
        // SAFETY: file remains open and all out-parameters point to live locals.
        let status = unsafe {
            GetSecurityInfo(
                file.as_raw_handle(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                null_mut(),
                &mut dacl,
                null_mut(),
                &mut descriptor,
            )
        };
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let mut value = Self {
            descriptor,
            owner,
            dacl,
            protected: false,
        };
        let mut control = 0;
        let mut revision = 0;
        // SAFETY: pointers are owned by value and are checked before dereference.
        unsafe {
            if descriptor.is_null()
                || owner.is_null()
                || dacl.is_null()
                || IsValidSid(owner) == 0
                || IsValidAcl(dacl) == 0
            {
                return Err(io::Error::other("Missing or invalid owner or DACL"));
            }
            if GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        value.protected = control & SE_DACL_PROTECTED != 0;
        Ok(value)
    }

    fn owner_bytes(&self) -> &[u8] {
        // SAFETY: validated SID owned by self. The slice cannot outlive it.
        unsafe { std::slice::from_raw_parts(self.owner.cast(), GetLengthSid(self.owner) as usize) }
    }

    pub(super) fn digest(&self) -> io::Result<blake3::Hash> {
        let mut hash = blake3::Hasher::new();
        hash.update(self.owner_bytes());
        hash.update(&[u8::from(self.protected)]);
        // SAFETY: IsValidAcl passed. Read only the defined ACE bytes, in order,
        // without hashing uninitialized padding or free space in the ACL.
        unsafe {
            hash.update(&[(*self.dacl).AclRevision]);
            for index in 0..u32::from((*self.dacl).AceCount) {
                let mut ace = null_mut();
                if GetAce(self.dacl, index, &mut ace) == 0 || ace.is_null() {
                    return Err(io::Error::other("Cannot read DACL entry"));
                }
                let size = (*ace.cast::<ACE_HEADER>()).AceSize;
                hash.update(std::slice::from_raw_parts(ace.cast(), usize::from(size)));
            }
        }
        Ok(hash.finalize())
    }

    pub(super) fn apply_to_empty_stage(&self, staged: &tempfile::NamedTempFile) -> io::Result<()> {
        let current = Self::read(staged.as_file())?;
        let expected = self.digest()?;
        if current.digest()? == expected {
            return Ok(());
        }
        // Security updates and verification need both descriptor read access
        // and DACL write access on the independently verified staging handle.
        let mut rights = READ_CONTROL | WRITE_DAC | FILE_READ_ATTRIBUTES;
        let mut flags = DACL_SECURITY_INFORMATION
            | if self.protected {
                PROTECTED_DACL_SECURITY_INFORMATION
            } else {
                UNPROTECTED_DACL_SECURITY_INFORMATION
            };
        let mut owner = null_mut();
        if self.owner_bytes() != current.owner_bytes() {
            owner = self.owner;
            flags |= OWNER_SECURITY_INFORMATION;
            rights |= WRITE_OWNER;
        }
        let handle = OpenOptions::new()
            .access_mode(rights)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(staged.path())
            .map_err(|error| security_error("open staging security handle", error))?;
        if identity_from_handle(&handle)? != identity_from_handle(staged.as_file())?
            || staged.as_file().metadata()?.len() != 0
        {
            return Err(io::Error::other("Unexpected staging object"));
        }
        // SAFETY: the target handle is the verified new file. The source owner
        // and non-null DACL remain valid for this call. Never request privileges.
        let status = unsafe {
            SetSecurityInfo(
                handle.as_raw_handle(),
                SE_FILE_OBJECT,
                flags,
                owner,
                null_mut(),
                self.dacl,
                null_mut(),
            )
        };
        if status != 0 {
            return Err(security_error(
                "apply source owner and DACL to staging file",
                io::Error::from_raw_os_error(status as i32),
            ));
        }
        if Self::read(&handle)
            .map_err(|error| security_error("verify staging owner and DACL", error))?
            .digest()?
            != expected
        {
            return Err(io::Error::other("Cannot reproduce source owner and DACL"));
        }
        Ok(())
    }
}

fn security_error(operation: &str, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("Cannot {operation}: {error}"))
}
