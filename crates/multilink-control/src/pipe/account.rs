//! Questions to Windows about accounts.
use std::fs::File;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::System::Pipes::ImpersonateNamedPipeClient;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, OpenProcessToken, OpenThreadToken,
};

use crate::Sid;

/// Memory that Windows allocated for us.
pub(super) struct Local(pub *mut core::ffi::c_void);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: the only owner of this allocation.
        unsafe { LocalFree(self.0) };
    }
}

fn check(ok: i32) -> io::Result<()> {
    match ok {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

/// Access rules in the text form of Windows.
pub(super) fn descriptor(rules: &str) -> io::Result<Local> {
    let rules: Vec<u16> = rules.encode_utf16().chain([0]).collect();
    let mut descriptor = null_mut();
    // SAFETY: a terminated text and a writable pointer.
    check(unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            rules.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        )
    })?;
    Ok(Local(descriptor))
}

fn sid_text(sid: PSID) -> io::Result<String> {
    let mut text = null_mut();
    // SAFETY: callers pass a valid SID.
    check(unsafe { ConvertSidToStringSidW(sid, &mut text) })?;
    let _text = Local(text.cast());
    // SAFETY: a terminated text, valid until it is freed.
    unsafe {
        let length = (0..).take_while(|i| *text.add(*i) != 0).count();
        Ok(String::from_utf16_lossy(std::slice::from_raw_parts(
            text, length,
        )))
    }
}

pub(super) fn owner_of(file: &File) -> io::Result<String> {
    let (mut owner, mut descriptor) = (null_mut(), null_mut());
    // SAFETY: an open handle and writable pointers.
    let code = unsafe {
        GetSecurityInfo(
            file.as_raw_handle(),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        )
    };
    if code != 0 {
        return Err(io::Error::from_raw_os_error(code as i32));
    }
    let _descriptor = Local(descriptor);
    if owner.is_null() {
        return Ok(String::new());
    }
    sid_text(owner)
}

fn user_of(token: &OwnedHandle) -> io::Result<String> {
    // Larger than TOKEN_USER with the longest possible SID, and aligned.
    let mut user = [0u64; 32];
    let mut length = 0;
    // SAFETY: a writable, aligned buffer with its size. On success it starts
    // with a TOKEN_USER whose SID is in the same buffer.
    unsafe {
        check(GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            user.as_mut_ptr().cast(),
            size_of_val(&user) as u32,
            &mut length,
        ))?;
        sid_text((*user.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    }
}

/// Whether administrator rights are in effect. `token` is null for this
/// thread. An administrator without elevation does not have them.
fn has_administrator_rights(token: HANDLE) -> io::Result<bool> {
    let mut group = [0u64; 32];
    let mut length = size_of_val(&group) as u32;
    let mut member = 0;
    // SAFETY: a writable, aligned buffer with its size, which then holds a
    // valid SID, and a writable result.
    unsafe {
        let group = group.as_mut_ptr().cast();
        check(CreateWellKnownSid(
            WinBuiltinAdministratorsSid,
            null_mut(),
            group,
            &mut length,
        ))?;
        check(CheckTokenMembership(token, group, &mut member))?;
    }
    Ok(member != 0)
}

/// The account of the program at the other end, and whether it has
/// administrator rights. Something must have been read from the pipe.
pub(super) fn of_client(pipe: HANDLE) -> io::Result<(String, bool)> {
    let mut token = null_mut();
    // SAFETY: the serving end of a connected pipe. The thread takes the
    // identity only to open the token. If it could not give it back, it must
    // not go on.
    let opened = unsafe {
        check(ImpersonateNamedPipeClient(pipe))?;
        let opened = check(OpenThreadToken(
            GetCurrentThread(),
            TOKEN_QUERY,
            1,
            &mut token,
        ));
        if RevertToSelf() == 0 {
            std::process::abort();
        }
        opened
    };
    opened?;
    // SAFETY: a valid new handle that nobody else owns.
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    let administrator = has_administrator_rights(token.as_raw_handle())?;
    Ok((user_of(&token)?, administrator))
}

/// The account that runs this program.
pub fn current_user() -> io::Result<Sid> {
    let mut token = null_mut();
    // SAFETY: a writable pointer, and only a valid new handle is kept.
    let token = unsafe {
        check(OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY,
            &mut token,
        ))?;
        OwnedHandle::from_raw_handle(token)
    };
    Sid::parse(&user_of(&token)?)
        .ok_or_else(|| io::Error::other("this program does not run for a normal user"))
}

pub fn is_administrator() -> io::Result<bool> {
    has_administrator_rights(null_mut())
}

/// Whether this is a person and not a group. An error means that Windows does
/// not know the account.
pub fn is_user(sid: &Sid) -> io::Result<bool> {
    let text: Vec<u16> = sid.as_str().encode_utf16().chain([0]).collect();
    let mut binary = null_mut();
    // SAFETY: a terminated text and a writable pointer.
    check(unsafe { ConvertStringSidToSidW(text.as_ptr(), &mut binary) })?;
    let binary = Local(binary);
    let (mut name, mut domain) = ([0u16; 512], [0u16; 512]);
    let (mut name_length, mut domain_length) = (name.len() as u32, domain.len() as u32);
    let mut kind = 0;
    // SAFETY: a valid SID and writable buffers with their sizes.
    check(unsafe {
        LookupAccountSidW(
            null(),
            binary.0,
            name.as_mut_ptr(),
            &mut name_length,
            domain.as_mut_ptr(),
            &mut domain_length,
            &mut kind,
        )
    })?;
    Ok(kind == SidTypeUser)
}
