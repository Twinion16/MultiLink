//! Wintun 0.14.1 amd64. Pinned from PROJECT_STATE.md's M0 evidence.
//! No PATH search, binary downloads, dev overrides or unsigned fallback.
use crate::ring::{TrustCheck, check_trust, verify_image};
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
    let state = data.hWVTStateData;
    // SAFETY: check_trust queries only on success and before closing state.
    check_trust(
        status,
        || unsafe { cached_revocation(state) },
        || {
            data.dwStateAction = WTD_STATEACTION_CLOSE;
            call(&mut data, &mut action)
        },
    )
}

/// Requires live state from a successful WinVerifyTrust call, before CLOSE.
/// The pinned image must supply a signing chain and a timestamp chain.
unsafe fn cached_revocation(state: windows_sys::Win32::Foundation::HANDLE) -> TrustCheck {
    if state.is_null() {
        return TrustCheck::Unavailable;
    }
    // SAFETY: provider data and signer pointers belong to this live trust
    // state. Check all nullable results and never free the borrowed chains.
    let provider = unsafe { WTHelperProvDataFromStateData(state) };
    if provider.is_null() {
        return TrustCheck::Unavailable;
    }
    // SAFETY: first primary signer in this provider, checked before use.
    let primary = unsafe { WTHelperGetProvSignerFromChain(provider, 0, 0, 0) };
    // SAFETY: as above, require a timestamp and its evidence as well.
    let Some(signer) = (unsafe { primary.as_ref() }) else {
        return TrustCheck::Unavailable;
    };
    if signer.csCounterSigners == 0 {
        return TrustCheck::Unavailable;
    }
    // SAFETY: the primary and all countersigners live until state close.
    let result = unsafe { check_chain(primary) };
    if !matches!(result, TrustCheck::Current) {
        return result;
    }
    for i in 0..signer.csCounterSigners {
        // SAFETY: checked provider and bounded countersigner index.
        let result = unsafe { check_chain(WTHelperGetProvSignerFromChain(provider, 0, 1, i)) };
        if !matches!(result, TrustCheck::Current) {
            return result;
        }
    }
    TrustCheck::Current
}

/// Requires an optional signer borrowed from the open verification state.
unsafe fn check_chain(signer: *mut CRYPT_PROVIDER_SGNR) -> TrustCheck {
    use windows_sys::Win32::{
        Foundation::CRYPT_E_REVOKED,
        Security::Cryptography::{
            CERT_CONTEXT_REVOCATION_TYPE, CERT_REVOCATION_PARA, CERT_REVOCATION_STATUS,
            CERT_VERIFY_CACHE_ONLY_BASED_REVOCATION, CertVerifyRevocation, X509_ASN_ENCODING,
        },
    };
    // SAFETY: provider owns the input pointer through CLOSE. Missing provider
    // details are insufficient evidence even if Authenticode returned zero.
    let Some(chain) = (unsafe { signer.as_ref() }) else {
        return TrustCheck::Unavailable;
    };
    if chain.csCertChain < 2 {
        return TrustCheck::Unavailable;
    }
    for i in 0..chain.csCertChain - 1 {
        // SAFETY: the provider lends a leaf-first chain. Both indices are
        // below csCertChain. No pointer survives the open trust state.
        let (Some(subject), Some(issuer)) = (unsafe {
            (
                WTHelperGetProvCertFromChain(signer, i).as_ref(),
                WTHelperGetProvCertFromChain(signer, i + 1).as_ref(),
            )
        }) else {
            return TrustCheck::Unavailable;
        };
        if subject.pCert.is_null()
            || issuer.pCert.is_null()
            || (i + 2 == chain.csCertChain && issuer.fTrustedRoot == 0)
        {
            return TrustCheck::Unavailable;
        }
        let context = subject.pCert.cast::<std::ffi::c_void>();
        let params = CERT_REVOCATION_PARA {
            cbSize: size_of::<CERT_REVOCATION_PARA>() as u32,
            pIssuerCert: issuer.pCert,
            ..Default::default()
        };
        let mut status = CERT_REVOCATION_STATUS {
            cbSize: size_of::<CERT_REVOCATION_STATUS>() as u32,
            ..Default::default()
        };
        // SAFETY: one borrowed certificate, its immediate issuer and a
        // writable status buffer. Null time requests a current-time check.
        let ok = unsafe {
            CertVerifyRevocation(
                X509_ASN_ENCODING,
                CERT_CONTEXT_REVOCATION_TYPE,
                1,
                &context,
                CERT_VERIFY_CACHE_ONLY_BASED_REVOCATION,
                &params,
                &mut status,
            )
        };
        if status.dwError as i32 == CRYPT_E_REVOKED {
            return TrustCheck::Revoked;
        }
        if ok == 0 || status.dwError != 0 {
            return TrustCheck::Unavailable;
        }
    }
    TrustCheck::Current
}
