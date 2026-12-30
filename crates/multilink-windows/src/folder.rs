//! The folder of the journal. Whoever can write to it decides what MultiLink
//! removes later, so nobody else may write to it or replace it.
#[cfg(test)]
pub(crate) mod tests;

use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
};

/// A private folder, held by one process at a time. On Windows only SYSTEM
/// and administrators have access. On other systems only the current user has.
pub struct PrivateFolder {
    path: PathBuf,
    /// Keeps other processes from opening or replacing the folder.
    _held: File,
}

impl PrivateFolder {
    /// Create the folder, or check an existing one. A folder that others can
    /// use is refused and not repaired: what is in it cannot be trusted.
    ///
    /// The parent folder must not let normal users delete or rename things
    /// that belong to others. `%ProgramData%` is such a folder.
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::open_for(path, None)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// `also` is one more account to trust. Only tests need that.
    fn open_for(path: &Path, also: Option<&str>) -> io::Result<Self> {
        if !path.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the journal folder needs an absolute path",
            ));
        }
        Ok(Self {
            path: path.to_owned(),
            _held: hold(path, also)?,
        })
    }
}

fn refuse(why: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("the journal folder is not safe to use: {why}"),
    )
}

fn unless_exists(created: io::Result<()>) -> io::Result<()> {
    match created {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        other => other,
    }
}

#[cfg(windows)]
fn hold(path: &Path, also: Option<&str>) -> io::Result<File> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use windows_sys::Win32::Storage::FileSystem::*;
    let mut rules = String::from("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)");
    if let Some(user) = also {
        rules += &format!("(A;OICI;FA;;;{user})");
    }
    let rules = format!("O:{}{rules}", also.unwrap_or("BA"));
    unless_exists(acl::create(path, &rules))?;
    // Asking for DELETE without sharing it admits one holder only. It also
    // prevents that anyone renames the folder. Links are not followed.
    let folder = std::fs::OpenOptions::new()
        .access_mode(DELETE | READ_CONTROL | FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let attributes = folder.metadata()?.file_attributes();
    if attributes & FILE_ATTRIBUTE_DIRECTORY == 0 || attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
    {
        return Err(refuse("it is a file or a link"));
    }
    acl::check(&folder, also)?;
    Ok(folder)
}

#[cfg(not(windows))]
fn hold(path: &Path, _also: Option<&str>) -> io::Result<File> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    unless_exists(std::fs::DirBuilder::new().mode(0o700).create(path))?;
    let found = std::fs::symlink_metadata(path)?;
    if !found.is_dir() {
        return Err(refuse("it is a file or a link"));
    }
    if found.permissions().mode() & 0o077 != 0 {
        return Err(refuse("other users have access"));
    }
    let folder = File::open(path)?;
    folder.try_lock()?;
    Ok(folder)
}

#[cfg(windows)]
mod acl {
    use super::refuse;
    use std::{
        fs::File,
        io,
        os::windows::{ffi::OsStrExt, io::AsRawHandle},
        path::Path,
        ptr::{null_mut, read_unaligned},
    };
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::{Authorization::*, *},
        Storage::FileSystem::CreateDirectoryW,
        System::SystemServices::{ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE},
    };

    /// SYSTEM and the group of administrators.
    const TRUSTED: [&str; 2] = ["S-1-5-18", "S-1-5-32-544"];

    /// Memory that Windows allocated for us.
    struct Local(*mut core::ffi::c_void);

    impl Drop for Local {
        fn drop(&mut self) {
            // SAFETY: the only owner of this allocation.
            unsafe { LocalFree(self.0) };
        }
    }

    /// Create a folder that has these rules from the first moment on.
    pub fn create(path: &Path, rules: &str) -> io::Result<()> {
        let rules: Vec<u16> = rules.encode_utf16().chain([0]).collect();
        let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut descriptor = null_mut();
        // SAFETY: a terminated string and a writable pointer.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                rules.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let descriptor = Local(descriptor);
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: 0,
        };
        // SAFETY: a terminated path; the descriptor lives until the end.
        if unsafe { CreateDirectoryW(path.as_ptr(), &attributes) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Refuse if an account that we do not trust owns the file or has access.
    /// An owner can always give itself access again.
    pub fn check(file: &File, also: Option<&str>) -> io::Result<()> {
        let trusted = |sid| -> io::Result<bool> {
            let sid = sid_text(sid)?;
            Ok(TRUSTED.contains(&sid.as_str()) || also == Some(sid.as_str()))
        };
        let (mut owner, mut list, mut descriptor) = (null_mut(), null_mut(), null_mut());
        // SAFETY: an open handle and writable pointers.
        let code = unsafe {
            GetSecurityInfo(
                file.as_raw_handle(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                null_mut(),
                &mut list,
                null_mut(),
                &mut descriptor,
            )
        };
        if code != 0 {
            return Err(io::Error::from_raw_os_error(code as i32));
        }
        let _descriptor = Local(descriptor);
        if owner.is_null() || !trusted(owner)? {
            return Err(refuse("another account owns it"));
        }
        if list.is_null() {
            return Err(refuse("everyone has access"));
        }
        // SAFETY: a valid list inside the descriptor, which is still alive.
        for index in 0..unsafe { (*list).AceCount } {
            let mut entry = null_mut();
            // SAFETY: a valid list and an index below its count.
            if unsafe { GetAce(list, u32::from(index), &mut entry) } == 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: every entry starts with this header.
            let kind = unsafe { read_unaligned(entry.cast::<ACE_HEADER>()) }.AceType;
            match u32::from(kind) {
                ACCESS_DENIED_ACE_TYPE => {}
                ACCESS_ALLOWED_ACE_TYPE => {
                    let entry: *mut ACCESS_ALLOWED_ACE = entry.cast();
                    // SAFETY: an entry of this type ends with the account.
                    let sid = unsafe { &raw mut (*entry).SidStart };
                    if !trusted(sid.cast())? {
                        return Err(refuse("other accounts have access"));
                    }
                }
                _ => return Err(refuse("its access list has unknown rules")),
            }
        }
        Ok(())
    }

    pub fn sid_text(sid: PSID) -> io::Result<String> {
        let mut text = null_mut();
        // SAFETY: callers pass a valid SID; success returns a string.
        if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let _text = Local(text.cast());
        // SAFETY: a terminated string, valid until it is freed.
        unsafe {
            let length = (0..).take_while(|i| *text.add(*i) != 0).count();
            Ok(String::from_utf16_lossy(std::slice::from_raw_parts(
                text, length,
            )))
        }
    }
}
