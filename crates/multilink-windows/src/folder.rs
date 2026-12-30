//! The folders of the journal and the settings. Whoever can write to them
//! decides what MultiLink adds and removes, so nobody else may do that.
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
    #[cfg(windows)]
    also: Option<String>,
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

    /// Read a file of this folder. The same rules apply to it, because its
    /// maker could have given others access.
    #[cfg(windows)]
    pub fn read(&self, name: &str, max: u64) -> io::Result<Vec<u8>> {
        use std::{
            io::Read,
            os::windows::fs::{MetadataExt, OpenOptionsExt},
        };
        use windows_sys::Win32::{Foundation::GENERIC_READ, Storage::FileSystem::*};
        if !is_plain(name) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a file in the MultiLink folder needs a plain name, without a path",
            ));
        }
        let file = std::fs::OpenOptions::new()
            .access_mode(GENERIC_READ)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(self.path.join(name))?;
        let found = file.metadata()?;
        if !found.is_file() || found.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(refuse("it is a folder or a link"));
        }
        acl::check(&file, self.also.as_deref())?;
        let mut content = Vec::new();
        file.take(max.saturating_add(1)).read_to_end(&mut content)?;
        match content.len() as u64 <= max {
            true => Ok(content),
            false => Err(io::ErrorKind::FileTooLarge.into()),
        }
    }

    /// Trust this account as well, for tests without administrator rights.
    /// Never for the installed service. Other systems than Windows ignore it.
    pub fn open_for_test(path: &Path, account: &str) -> io::Result<Self> {
        Self::open_for(path, Some(account))
    }

    fn open_for(path: &Path, also: Option<&str>) -> io::Result<Self> {
        if !path.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the MultiLink folder needs an absolute path",
            ));
        }
        Ok(Self {
            path: path.to_owned(),
            #[cfg(windows)]
            also: also.map(str::to_owned),
            _held: hold(path, also)?,
        })
    }
}

/// Windows gives names with other characters, or with these endings, a
/// meaning of their own.
#[cfg(windows)]
fn is_plain(name: &str) -> bool {
    let allowed = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    let stem = name.split('.').next().unwrap_or_default();
    !stem.is_empty()
        && name.len() <= 100
        && name.chars().all(allowed)
        && !name.ends_with('.')
        && !is_device(stem)
}

/// Such as `NUL` or `COM1`, with any extension.
#[cfg(windows)]
fn is_device(stem: &str) -> bool {
    let stem = stem.to_ascii_uppercase();
    let numbered = |kind| stem.strip_prefix(kind).is_some_and(|rest| rest.len() == 1);
    ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || numbered("COM") || numbered("LPT")
}

fn refuse(why: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("this is not safe to use: {why}"),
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
    /// Whoever owns the file. The owner is checked separately.
    const OWNER_RIGHTS: &str = "S-1-3-4";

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
        let trusted = |sid: &str| TRUSTED.contains(&sid) || also == Some(sid);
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
        if owner.is_null() || !trusted(&sid_text(owner)?) {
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
                    let sid = sid_text(sid.cast())?;
                    if !trusted(&sid) && sid != OWNER_RIGHTS {
                        return Err(refuse("other accounts have access"));
                    }
                }
                _ => return Err(refuse("its access list has unknown rules")),
            }
        }
        Ok(())
    }

    /// Give a file the access list of a folder.
    #[cfg(test)]
    pub fn copy(from: &Path, to: &Path) {
        let wide =
            |path: &Path| -> Vec<u16> { path.as_os_str().encode_wide().chain([0]).collect() };
        let (from, to) = (wide(from), wide(to));
        let (mut list, mut descriptor) = (null_mut(), null_mut());
        let parts = DACL_SECURITY_INFORMATION;
        // SAFETY: terminated paths and writable pointers. The list lives in
        // the descriptor, which is freed at the end.
        unsafe {
            let read = GetNamedSecurityInfoW(
                from.as_ptr(),
                SE_FILE_OBJECT,
                parts,
                null_mut(),
                null_mut(),
                &mut list,
                null_mut(),
                &mut descriptor,
            );
            assert_eq!(read, 0);
            let _descriptor = Local(descriptor);
            let set = SetNamedSecurityInfoW(
                to.as_ptr(),
                SE_FILE_OBJECT,
                parts | PROTECTED_DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                list,
                null_mut(),
            );
            assert_eq!(set, 0);
        }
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
