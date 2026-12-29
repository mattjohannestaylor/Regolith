//! `regolith-markdown-platform`: narrow OS calls needed by the offline policy (REQ-OFF-1, D186).
//!
//! Licence: AGPL-3.0-or-later (D102, D369). The crate denies unsafe code except inside the documented
//! Windows FFI wrappers; callers never see a raw Windows handle or pointer.

#![deny(unsafe_code)]

use std::path::Path;

#[cfg(windows)]
use std::path::{Component, PathBuf};

/// Whether a path is safe to open without naming a network or device location.
///
/// UNC and NT device spellings are rejected on every platform. On Windows, mapped network drives and
/// every existing reparse-point component (symlink, junction or mount point) are rejected before the
/// caller reads the target. Missing descendants of an already-checked local directory are allowed.
pub fn path_is_local(path: &Path) -> bool {
    if lexical_network_path(path) {
        return false;
    }
    #[cfg(windows)]
    {
        windows_path_is_local(path)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        true
    }
}

fn lexical_network_path(path: &Path) -> bool {
    let text = path.to_string_lossy();
    if text.starts_with(r"\??\") {
        return true;
    }
    if text.starts_with(r"\\?\") || text.starts_with("//?/") {
        // Windows canonicalize returns `\\?\C:\...` for ordinary local directories. Only that fixed
        // disk spelling is local; verbatim UNC, GLOBALROOT and volume names remain devices.
        #[cfg(windows)]
        if windows_verbatim_disk(path) {
            return false;
        }
        return true;
    }
    text.starts_with(r"\\") || text.starts_with("//")
}

#[cfg(windows)]
fn windows_verbatim_disk(path: &Path) -> bool {
    use std::path::Prefix;
    path.has_root()
        && path.components().next().is_some_and(|part| {
            matches!(
                part,
                Component::Prefix(prefix) if matches!(prefix.kind(), Prefix::VerbatimDisk(_))
            )
        })
}

#[cfg(any(windows, test))]
fn drive_type_is_local(drive_type: u32) -> bool {
    // DRIVE_FIXED, REMOVABLE, CDROM and RAMDISK are local. DRIVE_REMOTE, NO_ROOT_DIR,
    // ROOT_NOT_MOUNTED and UNKNOWN are not safe for the default-offline policy.
    matches!(drive_type, 2 | 3 | 5 | 6)
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn windows_path_is_local(path: &Path) -> bool {
    use windows_sys::Win32::Foundation::{
        ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, GetLastError,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW, GetFileAttributesW, INVALID_FILE_ATTRIBUTES,
    };

    let Some(root) = drive_root(path) else {
        // Relative paths are checked after the caller anchors them to a local base. Root-relative and
        // drive-relative spellings depend on process state and are not accepted as already anchored.
        return !path.has_root()
            && path
                .components()
                .all(|part| !matches!(part, Component::Prefix(_)));
    };
    // A drive-relative spelling (C:foo) is relative to that drive's current directory, which is
    // process state this check cannot see; it is not already anchored, so it is refused here
    // rather than walked as if it were C:\foo.
    if !path.has_root() {
        return false;
    }
    let Some(root_wide) = wide(std::ffi::OsStr::new(&root)) else {
        return false;
    };
    // GetDriveTypeW classifies a mapped drive without opening the share. DRIVE_REMOTE is 4;
    // DRIVE_NO_ROOT_DIR and DRIVE_ROOT_NOT_MOUNTED are 1 and 0. Fixed/removable/CD/RAM are local.
    if !drive_type_is_local(unsafe { GetDriveTypeW(root_wide.as_ptr()) }) {
        return false;
    }

    // Keep the verbatim disk prefix when walking a long canonical Windows path: the plain spelling
    // of a path over MAX_PATH fails in GetFileAttributesW and would hide a reparse point.
    let mut prefix = match path.components().next() {
        Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), std::path::Prefix::VerbatimDisk(_)) =>
        {
            let mut text = prefix.as_os_str().to_os_string();
            text.push("\\");
            PathBuf::from(text)
        }
        _ => PathBuf::from(root),
    };
    for part in path.components() {
        match part {
            Component::Prefix(_) => {}
            Component::RootDir => {}
            Component::CurDir => {}
            Component::ParentDir => {
                prefix.pop();
            }
            Component::Normal(name) => {
                prefix.push(name);
                let Some(wide) = wide(prefix.as_os_str()) else {
                    return false;
                };
                let attributes = unsafe { GetFileAttributesW(wide.as_ptr()) };
                if attributes == INVALID_FILE_ATTRIBUTES {
                    let error = unsafe { GetLastError() };
                    if error == ERROR_FILE_NOT_FOUND || error == ERROR_PATH_NOT_FOUND {
                        // Keep walking: a later `..` can return to an existing component, and a junction
                        // after it must still be checked rather than hidden by this missing descendant.
                        continue;
                    }
                    return false;
                }
                if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    return false;
                }
            }
        }
    }
    true
}

#[cfg(windows)]
fn drive_root(path: &Path) -> Option<String> {
    use std::path::Prefix;
    for part in path.components() {
        if let Component::Prefix(prefix) = part {
            return match prefix.kind() {
                Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => {
                    Some(format!("{}:\\", drive as char))
                }
                Prefix::UNC(..) | Prefix::VerbatimUNC(..) => None,
                _ => None,
            };
        }
    }
    None
}

#[cfg(windows)]
fn wide(text: &std::ffi::OsStr) -> Option<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;
    let mut units: Vec<u16> = text.encode_wide().collect();
    if units.is_empty() || units.contains(&0) {
        return None;
    }
    units.push(0);
    Some(units)
}

/// Windows privacy implementation for the single-instance runtime directory (REQ-WIN-4e, D186).
///
/// The only public functions are safe wrappers. All pointers, descriptors and token handles stay inside
/// this module and are released by RAII guards.
#[cfg(windows)]
#[allow(unsafe_code)]
mod privacy {
    use std::io;
    use std::mem::size_of;
    use std::path::Path;
    use std::ptr;
    use std::slice;

    use windows_sys::Win32::{
        Foundation::{
            CloseHandle, ERROR_ALREADY_EXISTS, ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS,
            GetLastError, HANDLE, HLOCAL, LocalFree,
        },
        Security::{
            ACL,
            Authorization::{
                ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW,
                SDDL_REVISION_1, SE_FILE_OBJECT, SetNamedSecurityInfoW,
            },
            DACL_SECURITY_INFORMATION, EqualSid, GetSecurityDescriptorControl,
            GetSecurityDescriptorDacl, GetTokenInformation, IsValidAcl, IsValidSecurityDescriptor,
            OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
            PSID, SE_DACL_PROTECTED, SECURITY_ATTRIBUTES, TOKEN_OWNER, TOKEN_QUERY, TokenOwner,
        },
        Storage::FileSystem::{
            CreateDirectoryW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
            GetFileAttributesW, INVALID_FILE_ATTRIBUTES,
        },
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };

    /// Owner Rights is inheritable to files and subdirectories. `P` prevents permissive inherited ACEs
    /// from being merged into this directory. No user, group or Everyone trustee is granted access.
    const PRIVATE_SD: *const u16 = windows_sys::core::w!("D:P(A;OICI;FA;;;OW)");

    struct LocalMemory(HLOCAL);

    impl Drop for LocalMemory {
        fn drop(&mut self) {
            // SAFETY: the allocation came from ConvertStringSecurityDescriptorToSecurityDescriptorW
            // or GetNamedSecurityInfoW and this guard frees it exactly once.
            if !self.0.is_null() {
                unsafe { LocalFree(self.0) };
            }
        }
    }

    struct TokenHandle(HANDLE);

    impl Drop for TokenHandle {
        fn drop(&mut self) {
            // SAFETY: OpenProcessToken returned this handle and it has not been closed elsewhere.
            if !self.0.is_null() {
                unsafe { CloseHandle(self.0) };
            }
        }
    }

    struct TokenOwner {
        // GetTokenInformation writes TOKEN_OWNER and its SID into this suitably aligned allocation.
        storage: Vec<usize>,
    }

    impl TokenOwner {
        fn sid(&self) -> PSID {
            debug_assert!(!self.storage.is_empty());
            // SAFETY: current_token_owner filled the allocation with a TOKEN_OWNER value.
            unsafe { (*self.storage.as_ptr().cast::<TOKEN_OWNER>()).Owner }
        }
    }

    fn last_error() -> io::Error {
        // SAFETY: no intervening Windows call; callers invoke this immediately after a failure.
        io::Error::from_raw_os_error(unsafe { GetLastError() } as i32)
    }

    fn insecure(message: impl Into<String>) -> io::Error {
        io::Error::new(io::ErrorKind::PermissionDenied, message.into())
    }

    fn wide(path: &Path) -> io::Result<Vec<u16>> {
        super::wide(path.as_os_str())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid Windows path"))
    }

    fn ensure_local_path(dir: &Path) -> io::Result<()> {
        if !super::path_is_local(dir) {
            return Err(insecure(
                "the IPC directory must be a local path without network drives or reparse points",
            ));
        }
        Ok(())
    }

    fn private_descriptor() -> io::Result<LocalMemory> {
        let mut raw: PSECURITY_DESCRIPTOR = ptr::null_mut();
        // SAFETY: PRIVATE_SD is NUL-terminated and both output pointers are valid.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PRIVATE_SD,
                SDDL_REVISION_1,
                &mut raw,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            let error = last_error();
            if !raw.is_null() {
                // SAFETY: a non-null descriptor returned by the conversion API uses LocalAlloc.
                unsafe { LocalFree(raw) };
            }
            return Err(error);
        }
        if raw.is_null() {
            return Err(insecure("Windows returned no private security descriptor"));
        }
        let descriptor = LocalMemory(raw);
        // SAFETY: the conversion API produced this live descriptor.
        if unsafe { IsValidSecurityDescriptor(descriptor.0) } == 0 {
            return Err(insecure("the private security descriptor is invalid"));
        }
        dacl(descriptor.0)?;
        Ok(descriptor)
    }

    fn dacl(descriptor: PSECURITY_DESCRIPTOR) -> io::Result<*const ACL> {
        let mut present = 0;
        let mut acl: *mut ACL = ptr::null_mut();
        let mut defaulted = 0;
        // SAFETY: the descriptor is live and all three output pointers are valid.
        if unsafe { GetSecurityDescriptorDacl(descriptor, &mut present, &mut acl, &mut defaulted) }
            == 0
        {
            return Err(last_error());
        }
        // A NULL DACL grants everyone full access, so it is never acceptable.
        if present == 0 || acl.is_null() {
            return Err(insecure("the IPC directory has no private DACL"));
        }
        // SAFETY: GetSecurityDescriptorDacl returned a pointer into the live descriptor.
        if unsafe { IsValidAcl(acl) } == 0 {
            return Err(insecure("the IPC directory has an invalid DACL"));
        }
        Ok(acl)
    }

    fn acl_bytes(acl: *const ACL) -> Vec<u8> {
        // SAFETY: dacl validated this API-returned ACL. AclSize covers its complete allocation, which
        // remains alive in the security descriptor while this owned copy is made.
        let len = unsafe { (*acl).AclSize as usize };
        unsafe { slice::from_raw_parts(acl.cast::<u8>(), len) }.to_vec()
    }

    fn check_directory(path: &[u16]) -> io::Result<()> {
        // SAFETY: path is NUL-terminated.
        let attributes = unsafe { GetFileAttributesW(path.as_ptr()) };
        if attributes == INVALID_FILE_ATTRIBUTES {
            return Err(last_error());
        }
        if attributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
            return Err(insecure("the IPC path is not a directory"));
        }
        if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(insecure("the IPC directory must not be a reparse point"));
        }
        Ok(())
    }

    /// Create only the final directory, atomically associating the private DACL with it. Parents are
    /// ordinary per-user ancestors; only the directory that receives IPC files must have this policy.
    pub fn create_private_directory(dir: &Path) -> io::Result<()> {
        ensure_local_path(dir)?;
        if let Some(parent) = dir.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        ensure_local_path(dir)?;
        let path = wide(dir)?;
        let descriptor = private_descriptor()?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: 0,
        };
        // SAFETY: the NUL-terminated path and security attributes remain alive for this synchronous call.
        if unsafe { CreateDirectoryW(path.as_ptr(), &attributes) } != 0 {
            return Ok(());
        }
        let error = unsafe { GetLastError() };
        if error == ERROR_ALREADY_EXISTS {
            check_directory(&path)?;
            return Ok(());
        }
        Err(io::Error::from_raw_os_error(error as i32))
    }

    fn current_token_owner() -> io::Result<TokenOwner> {
        let mut raw_token = ptr::null_mut();
        // SAFETY: GetCurrentProcess returns the pseudo-handle for this process and the output is valid.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw_token) } == 0 {
            return Err(last_error());
        }
        let token = TokenHandle(raw_token);
        let mut needed = 0u32;
        // SAFETY: a null buffer with zero length requests the required allocation size.
        let sized =
            unsafe { GetTokenInformation(token.0, TokenOwner, ptr::null_mut(), 0, &mut needed) };
        let error = unsafe { GetLastError() };
        if sized != 0 || error != ERROR_INSUFFICIENT_BUFFER {
            return Err(io::Error::from_raw_os_error(error as i32));
        }
        let bytes = needed as usize;
        if bytes < size_of::<TOKEN_OWNER>() {
            return Err(insecure(
                "Windows returned an invalid token owner allocation size",
            ));
        }
        let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        let mut returned = 0u32;
        // SAFETY: the allocation is at least `needed` bytes and correctly aligned for TOKEN_OWNER.
        if unsafe {
            GetTokenInformation(
                token.0,
                TokenOwner,
                storage.as_mut_ptr().cast(),
                bytes as u32,
                &mut returned,
            )
        } == 0
        {
            return Err(last_error());
        }
        let owner = TokenOwner { storage };
        if owner.sid().is_null() {
            return Err(insecure("the process token has no owner"));
        }
        Ok(owner)
    }

    fn read_directory_security(path: &[u16]) -> io::Result<(LocalMemory, PSID)> {
        let mut owner: PSID = ptr::null_mut();
        let mut raw: PSECURITY_DESCRIPTOR = ptr::null_mut();
        // SAFETY: the path is NUL-terminated and every output pointer is valid.
        let status = unsafe {
            GetNamedSecurityInfoW(
                path.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | OWNER_SECURITY_INFORMATION,
                &mut owner,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                &mut raw,
            )
        };
        if status != ERROR_SUCCESS {
            if !raw.is_null() {
                // SAFETY: a non-null descriptor returned by this API uses LocalAlloc.
                unsafe { LocalFree(raw) };
            }
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        if raw.is_null() {
            return Err(insecure("Windows returned no IPC directory descriptor"));
        }
        Ok((LocalMemory(raw), owner))
    }

    fn validate_owner(owner: PSID, token_owner: &TokenOwner) -> io::Result<()> {
        if owner.is_null() || unsafe { EqualSid(owner, token_owner.sid()) } == 0 {
            return Err(insecure(
                "the IPC directory is not owned by the current process token owner",
            ));
        }
        Ok(())
    }

    fn validate_stored_policy(
        descriptor: PSECURITY_DESCRIPTOR,
        owner: PSID,
        token_owner: &TokenOwner,
        desired_acl: *const ACL,
    ) -> io::Result<()> {
        validate_owner(owner, token_owner)?;
        let actual_acl = dacl(descriptor)?;
        let mut control = 0u16;
        let mut revision = 0u32;
        // SAFETY: the descriptor is live and both output pointers are valid.
        if unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) } == 0 {
            return Err(last_error());
        }
        if control & SE_DACL_PROTECTED == 0 {
            return Err(insecure("the IPC directory DACL is not protected"));
        }
        // Conservative exact comparison: an additional or broader ACE is never accepted. Windows may
        // canonicalize ACL padding, in which case acquisition fails closed rather than weakening policy.
        if acl_bytes(actual_acl) != acl_bytes(desired_acl) {
            return Err(insecure(
                "the IPC directory DACL does not match the private policy",
            ));
        }
        Ok(())
    }

    /// Harden an existing directory, then read back and verify its stored owner and DACL. The owner is
    /// checked before SetNamedSecurityInfoW so a foreign directory is refused without modification.
    pub fn reapply_and_verify_private_directory(dir: &Path) -> io::Result<()> {
        ensure_local_path(dir)?;
        let path = wide(dir)?;
        check_directory(&path)?;
        let token_owner = current_token_owner()?;

        let (before, before_owner) = read_directory_security(&path)?;
        validate_owner(before_owner, &token_owner)?;
        drop(before);

        let desired = private_descriptor()?;
        let desired_acl = dacl(desired.0)?;
        // SAFETY: the path, desired DACL and all pointer arguments remain valid for the synchronous call.
        let status = unsafe {
            SetNamedSecurityInfoW(
                path.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                ptr::null_mut(),
                ptr::null_mut(),
                desired_acl,
                ptr::null_mut(),
            )
        };
        if status != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(status as i32));
        }

        let (after, after_owner) = read_directory_security(&path)?;
        validate_stored_policy(after.0, after_owner, &token_owner, desired_acl)
    }
}

#[cfg(windows)]
pub use privacy::{create_private_directory, reapply_and_verify_private_directory};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn req_off_1_network_and_device_spellings_are_not_local() {
        for path in [
            r"\\server\share\repo",
            r"\\?\UNC\server\share\repo",
            r"\??\UNC\server\share\repo",
            r"\\.\C:\repo",
            r"\\?\GLOBALROOT\Device\HarddiskVolume1\repo",
            r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\repo",
            "//server/share/repo",
        ] {
            assert!(!path_is_local(Path::new(path)), "{path}");
        }
        assert!(path_is_local(Path::new("relative/repo")));
    }

    #[test]
    fn req_off_1_drive_types_reject_remote_and_unknown_and_allow_local_media() {
        for local in [2, 3, 5, 6] {
            assert!(drive_type_is_local(local), "local drive type {local}");
        }
        for remote in [0, 1, 4, 7] {
            assert!(
                !drive_type_is_local(remote),
                "non-local drive type {remote}"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn req_off_1_windows_drive_relative_and_root_relative_paths_need_anchoring() {
        assert!(!path_is_local(Path::new(r"C:relative")));
        assert!(!path_is_local(Path::new(r"C:foo\bar")));
        assert!(!path_is_local(Path::new(r"\root-relative")));
        assert!(!path_is_local(Path::new("/root-relative")));
        assert!(!path_is_local(Path::new(r"\\?\C:foo")));
        assert!(!path_is_local(Path::new("//?/C:foo")));
        assert!(!path_is_local(Path::new(r"\\server\share\repo")));
        assert!(path_is_local(Path::new("relative/repo")));
    }
}
