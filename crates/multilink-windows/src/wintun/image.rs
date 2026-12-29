//! Wintun 0.14.1 amd64. Pinned from PROJECT_STATE.md's M0 evidence.
//! No PATH search, binary downloads, dev overrides or unsigned fallback.
use crate::ring::verify_image;
use std::{
    fs::{File, OpenOptions},
    io::{self, Seek},
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::{FreeLibrary, HMODULE, INVALID_HANDLE_VALUE},
    Security::WinTrust::*,
    System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
};

// Recheck against the approved archive before packaging. The file pin also
// constrains the signer: any changed signature changes the full-file digest.
const AMD64: [u8; 32] = [
    0xE5, 0xDA, 0x84, 0x47, 0xDC, 0x2C, 0x32, 0x0E, 0xDC, 0x0F, 0xC5, 0x2F, 0xA0, 0x18, 0x85, 0xC1,
    0x03, 0xDE, 0x8C, 0x11, 0x84, 0x81, 0xF6, 0x83, 0x64, 0x3C, 0xAC, 0xC3, 0x22, 0x0D, 0xAF, 0xCE,
];
const PATH: &str = r"C:\Program Files\MultiLink\wintun.dll";

pub(super) struct Module(pub(super) HMODULE);

impl Drop for Module {
    fn drop(&mut self) {
        // SAFETY: one reference from LoadLibraryExW. The session and adapter
        // are released before their API table drops this final reference.
        unsafe {
            FreeLibrary(self.0);
        }
    }
}

impl Module {
    /// Caller guarantees installer-managed ACLs on every path component.
    pub(super) fn load() -> io::Result<Self> {
        let _root = locked(r"C:\Program Files", true)?;
        let _dir = locked(r"C:\Program Files\MultiLink", true)?;
        let file = locked(PATH, false)?;
        let path: Vec<u16> = PATH.encode_utf16().chain([0]).collect();
        verify_image(&file, 427_552, AMD64, || {
            (&file).rewind()?;
            trust(&file, &path)
        })?;
        // SAFETY: absolute UTF-16 path remains live. Deny write/delete on
        // the image until load completes. Resolve dependencies in System32.
        let module =
            unsafe { LoadLibraryExW(path.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if module.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(module))
    }
}

fn locked(path: &str, directory: bool) -> io::Result<File> {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    let mut opts = OpenOptions::new();
    opts.read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .share_mode(if directory {
            FILE_SHARE_READ | FILE_SHARE_WRITE
        } else {
            FILE_SHARE_READ
        });
    let file = opts.open(path)?;
    let metadata = file.metadata()?;
    if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || metadata.is_dir() != directory
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(file)
}

fn trust(file: &File, path: &[u16]) -> io::Result<()> {
    let mut subject = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: path.as_ptr(),
        hFile: file.as_raw_handle(),
        pgKnownSubject: null_mut(),
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_WHOLECHAIN,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 {
            pFile: &mut subject,
        },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: WTD_CHOICE_FILE selects the initialized union arm; path,
    // file, subject and data remain live through the paired state close.
    // WinVerifyTrust returns a LONG. Only exactly zero indicates trust.
    let call = |data: &mut WINTRUST_DATA, action: &mut windows_sys::core::GUID| unsafe {
        WinVerifyTrust(
            INVALID_HANDLE_VALUE,
            action,
            std::ptr::from_mut(data).cast(),
        )
    };
    let status = call(&mut data, &mut action);
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    let close = call(&mut data, &mut action);
    if status != 0 || close != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Wintun signature verification failed",
        ));
    }
    Ok(())
}
