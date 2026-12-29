//! Wintun 0.14.1 amd64. Pinned from PROJECT_STATE.md's M0 evidence.
//! No PATH search, binary downloads, dev overrides or unsigned fallback.
use crate::{
    ring::{Pass, TrustCheck, check_trust, verify_image},
    system::program_files,
};
use std::{
    fs::{File, OpenOptions},
    io::{self, Seek},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::Path,
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::{HMODULE, INVALID_HANDLE_VALUE},
    Security::WinTrust::*,
    System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
};

// Recheck against the approved archive before packaging. The file pin also
// constrains the signer: any changed signature changes the full-file digest.
const AMD64: [u8; 32] = [
    0xE5, 0xDA, 0x84, 0x47, 0xDC, 0x2C, 0x32, 0x0E, 0xDC, 0x0F, 0xC5, 0x2F, 0xA0, 0x18, 0x85, 0xC1,
    0x03, 0xDE, 0x8C, 0x11, 0x84, 0x81, 0xF6, 0x83, 0x64, 0x3C, 0xAC, 0xC3, 0x22, 0x0D, 0xAF, 0xCE,
];

/// The pinned image, locked against changes until it is loaded.
pub(super) struct Verified {
    path: Vec<u16>,
    _file: File,
    _dirs: Vec<File>,
}

/// Check the installed image. A returned message must be logged before the
/// image runs. Caller guarantees installer-managed ACLs on every path
/// component.
pub(super) fn verify() -> io::Result<(Verified, Option<&'static str>)> {
    let dir = program_files()?.join("MultiLink");
    // Hold every folder below the drive root until the image is loaded.
    let dirs = dir
        .ancestors()
        .filter(|path| path.parent().is_some())
        .map(|path| locked(path, true))
        .collect::<io::Result<Vec<_>>>()?;
    let path = dir.join("wintun.dll");
    let file = locked(&path, false)?;
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let warning = verify_image(&file, 427_552, AMD64, || {
        check_trust(|check_revocation| match (&file).rewind() {
            Ok(()) => verify_signature(&file, &path, check_revocation),
            Err(_) => Pass::run(-1, || TrustCheck::Invalid, || 0),
        })
    })?;
    let verified = Verified {
        path,
        _file: file,
        _dirs: dirs,
    };
    Ok((verified, warning))
}

impl Verified {
    /// Load the image. It is never unloaded: after closing an adapter,
    /// Wintun still runs a cleanup routine on a system thread, and unloading
    /// its code then would crash the process. Loading it again is harmless.
    pub(super) fn load(self) -> io::Result<HMODULE> {
        // SAFETY: absolute UTF-16 path remains live. Deny write/delete on
        // the image until load completes. Resolve dependencies in System32.
        let module =
            unsafe { LoadLibraryExW(self.path.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if module.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(module)
    }
}

fn locked(path: &Path, directory: bool) -> io::Result<File> {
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

/// Never uses the network: only cached revocation data counts.
fn verify_signature(file: &File, path: &[u16], check_revocation: bool) -> Pass {
    let (revocation, revocation_flag) = if check_revocation {
        (
            WTD_REVOKE_WHOLECHAIN,
            WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT,
        )
    } else {
        (WTD_REVOKE_NONE, WTD_REVOCATION_CHECK_NONE)
    };
    let mut subject = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: path.as_ptr(),
        hFile: file.as_raw_handle(),
        pgKnownSubject: null_mut(),
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: revocation,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 {
            pFile: &mut subject,
        },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | revocation_flag,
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
    // SAFETY: Pass::run queries only on success and before closing state.
    Pass::run(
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
/// Checks every certificate, so that missing data for one cannot hide that
/// another is revoked.
unsafe fn cached_revocation(state: windows_sys::Win32::Foundation::HANDLE) -> TrustCheck {
    if state.is_null() {
        return TrustCheck::Invalid;
    }
    // SAFETY: provider data and signer pointers belong to this live trust
    // state. Check all nullable results and never free the borrowed chains.
    let provider = unsafe { WTHelperProvDataFromStateData(state) };
    if provider.is_null() {
        return TrustCheck::Invalid;
    }
    // SAFETY: first primary signer in this provider, checked before use.
    let primary = unsafe { WTHelperGetProvSignerFromChain(provider, 0, 0, 0) };
    // SAFETY: as above, require a timestamp and its evidence as well.
    let Some(signer) = (unsafe { primary.as_ref() }) else {
        return TrustCheck::Invalid;
    };
    if signer.csCounterSigners == 0 {
        return TrustCheck::Invalid;
    }
    // SAFETY: the primary and all countersigners live until state close.
    let mut worst = unsafe { check_chain(primary) };
    for i in 0..signer.csCounterSigners {
        // SAFETY: checked provider and bounded countersigner index.
        let result = unsafe { check_chain(WTHelperGetProvSignerFromChain(provider, 0, 1, i)) };
        worst = worst.max(result);
    }
    worst
}

/// Requires an optional signer borrowed from the open verification state.
unsafe fn check_chain(signer: *mut CRYPT_PROVIDER_SGNR) -> TrustCheck {
    use windows_sys::Win32::Security::Cryptography::{
        CERT_CONTEXT_REVOCATION_TYPE, CERT_REVOCATION_PARA, CERT_REVOCATION_STATUS,
        CERT_VERIFY_CACHE_ONLY_BASED_REVOCATION, CertVerifyRevocation, X509_ASN_ENCODING,
    };
    // SAFETY: provider owns the input pointer through CLOSE. Missing provider
    // details are insufficient evidence even if Authenticode returned zero.
    let Some(chain) = (unsafe { signer.as_ref() }) else {
        return TrustCheck::Invalid;
    };
    if chain.csCertChain < 2 {
        return TrustCheck::Invalid;
    }
    let mut worst = TrustCheck::Current;
    for i in 0..chain.csCertChain - 1 {
        // SAFETY: the provider lends a leaf-first chain. Both indices are
        // below csCertChain. No pointer survives the open trust state.
        let (Some(subject), Some(issuer)) = (unsafe {
            (
                WTHelperGetProvCertFromChain(signer, i).as_ref(),
                WTHelperGetProvCertFromChain(signer, i + 1).as_ref(),
            )
        }) else {
            return TrustCheck::Invalid;
        };
        if subject.pCert.is_null()
            || issuer.pCert.is_null()
            || (i + 2 == chain.csCertChain && issuer.fTrustedRoot == 0)
        {
            return TrustCheck::Invalid;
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
        worst = worst.max(TrustCheck::from_status(ok != 0, status.dwError));
    }
    worst
}
