//! Secret files of the client, encrypted by Windows (DPAPI).
//!
//! The service has to start before anybody signs in, so the files are bound to
//! the computer and not to a user. Every program on this computer that can
//! read a file could therefore decrypt it. That is why new files are readable
//! only by their owner, administrators and Windows itself.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result};
use multilink_proto::key_text::KEY_BYTES;
use zeroize::Zeroizing;

/// Far more than an encrypted key needs.
pub const MAX_FILE_BYTES: u64 = 64 * 1024;

/// What a secret file contains. One kind cannot be read as the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Secret {
    PrivateKey,
    Psk,
}

impl Secret {
    #[cfg(windows)]
    fn context(self) -> &'static [u8] {
        match self {
            Self::PrivateKey => b"MultiLink client private key v1",
            Self::Psk => b"MultiLink client PSK v1",
        }
    }
}

/// Decrypt a secret file. Errors never contain the path: somebody could have
/// written the key itself instead of a file name.
pub fn read_secret(path: &Path, kind: Secret) -> Result<Zeroizing<[u8; KEY_BYTES]>> {
    open_secret(&read_file(path)?, kind)
}

/// Decrypt the content of a secret file.
pub fn open_secret(encrypted: &[u8], kind: Secret) -> Result<Zeroizing<[u8; KEY_BYTES]>> {
    platform::open(encrypted, kind)
}

/// Read a secret file without decrypting it. The error contains no path.
pub(crate) fn read_file(path: &Path) -> Result<Vec<u8>> {
    let mut content = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MAX_FILE_BYTES).read_to_end(&mut content))
        .context("cannot read the key file")?;
    Ok(content)
}

/// Encrypt a secret into a new file. An existing file is never replaced.
pub fn write_secret(path: &Path, kind: Secret, key: &[u8; KEY_BYTES]) -> Result<()> {
    platform::write(path, kind, key)
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub(super) fn open(_: &[u8], _: Secret) -> Result<Zeroizing<[u8; KEY_BYTES]>> {
        anyhow::bail!("secret files of the client need Windows")
    }

    pub(super) fn write(_: &Path, _: Secret, _: &[u8; KEY_BYTES]) -> Result<()> {
        anyhow::bail!("secret files of the client need Windows")
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod platform {
    use std::io::{self, Write};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::FromRawHandle;
    use std::ptr::{null, null_mut};

    use anyhow::bail;
    use windows_sys::Win32::Foundation::{GENERIC_WRITE, INVALID_HANDLE_VALUE, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_LOCAL_MACHINE, CRYPTPROTECT_UI_FORBIDDEN,
        CryptProtectData, CryptUnprotectData,
    };
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::Storage::FileSystem::{CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL};
    use windows_sys::core::w;
    use zeroize::Zeroize;

    use super::*;

    pub(super) fn open(encrypted: &[u8], kind: Secret) -> Result<Zeroizing<[u8; KEY_BYTES]>> {
        let plain = decrypt(encrypted, kind.context())
            .context("the key file is damaged, of another kind, or from another computer")?;
        match <[u8; KEY_BYTES]>::try_from(plain.as_slice()) {
            Ok(key) if key != [0; KEY_BYTES] => Ok(Zeroizing::new(key)),
            _ => bail!("the key file does not contain a key"),
        }
    }

    pub(super) fn write(path: &Path, kind: Secret, key: &[u8; KEY_BYTES]) -> Result<()> {
        let encrypted = encrypt(key, kind.context()).context("cannot encrypt the key")?;
        let mut file = create_private(path).context("cannot create the key file")?;
        file.write_all(&encrypted)?;
        file.sync_all()?;
        Ok(())
    }

    fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB {
            cbData: bytes.len() as u32,
            pbData: bytes.as_ptr().cast_mut(),
        }
    }

    const FLAGS: u32 = CRYPTPROTECT_LOCAL_MACHINE | CRYPTPROTECT_UI_FORBIDDEN;

    fn encrypt(plain: &[u8], context: &[u8]) -> io::Result<Zeroizing<Vec<u8>>> {
        let (input, entropy, mut output) = (blob(plain), blob(context), blob(&[]));
        // SAFETY: both inputs live through the call and are only read. Windows
        // allocates the output, which `take` copies and frees.
        unsafe {
            let ok = CryptProtectData(&input, null(), &entropy, null(), null(), FLAGS, &mut output);
            take(ok != 0, output)
        }
    }

    fn decrypt(encrypted: &[u8], context: &[u8]) -> io::Result<Zeroizing<Vec<u8>>> {
        let (input, entropy, mut output) = (blob(encrypted), blob(context), blob(&[]));
        // SAFETY: as in `encrypt`. No description is requested.
        unsafe {
            let ok = CryptUnprotectData(
                &input,
                null_mut(),
                &entropy,
                null(),
                null(),
                FLAGS,
                &mut output,
            );
            take(ok != 0, output)
        }
    }

    /// Copy, wipe and free a result of DPAPI.
    ///
    /// # Safety
    /// After success, `output` must come from DPAPI and must not be used again.
    unsafe fn take(ok: bool, output: CRYPT_INTEGER_BLOB) -> io::Result<Zeroizing<Vec<u8>>> {
        if !ok || output.pbData.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: Windows allocated cbData initialized bytes for us alone.
        unsafe {
            let bytes = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
            let copy = Zeroizing::new(bytes.to_vec());
            bytes.zeroize();
            LocalFree(output.pbData.cast());
            Ok(copy)
        }
    }

    /// Full access for Windows (SY), administrators (BA) and the owner (OW).
    /// Nothing is inherited from the folder.
    fn create_private(path: &Path) -> io::Result<File> {
        let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut descriptor = null_mut();
        // SAFETY: a static text and a writable pointer. The descriptor and the
        // path live until the file exists, and the descriptor is freed once.
        // Only a valid new handle becomes a file.
        unsafe {
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                w!("D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;OW)"),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let attributes = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            };
            let handle = CreateFileW(
                path.as_ptr(),
                GENERIC_WRITE,
                0,
                &attributes,
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL,
                null_mut(),
            );
            let created = match handle {
                INVALID_HANDLE_VALUE => Err(io::Error::last_os_error()),
                handle => Ok(File::from_raw_handle(handle)),
            };
            LocalFree(descriptor);
            created
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("multilink-client-keys-{}-{name}", std::process::id());
            let path = std::env::temp_dir().join(name);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_secret_survives_a_round_trip_and_is_encrypted() {
        let folder = Folder::new("round-trip");
        let path = folder.0.join("client.key");
        let key = [0x5c; KEY_BYTES];
        write_secret(&path, Secret::PrivateKey, &key).unwrap();
        assert_eq!(*read_secret(&path, Secret::PrivateKey).unwrap(), key);
        let stored = fs::read(&path).unwrap();
        assert!(!stored.windows(8).any(|bytes| bytes == &key[..8]));
    }

    #[test]
    fn mistakes_are_refused_without_showing_the_secret() {
        let folder = Folder::new("mistakes");
        let path = folder.0.join("psk");
        write_secret(&path, Secret::Psk, &[7; KEY_BYTES]).unwrap();
        assert!(
            write_secret(&path, Secret::Psk, &[8; KEY_BYTES]).is_err(),
            "never replaced"
        );
        assert_eq!(*read_secret(&path, Secret::Psk).unwrap(), [7; KEY_BYTES]);
        assert!(
            read_secret(&path, Secret::PrivateKey).is_err(),
            "other kind"
        );

        let mut stored = fs::read(&path).unwrap();
        let middle = stored.len() / 2;
        stored[middle] ^= 1;
        let damaged = folder.0.join("damaged");
        fs::write(&damaged, stored).unwrap();
        let error = format!("{:#}", read_secret(&damaged, Secret::Psk).unwrap_err());
        assert!(error.contains("damaged"), "{error}");

        let zero = folder.0.join("zero");
        write_secret(&zero, Secret::Psk, &[0; KEY_BYTES]).unwrap();
        assert!(read_secret(&zero, Secret::Psk).is_err());
        assert!(read_secret(&folder.0.join("missing"), Secret::Psk).is_err());
    }

    #[test]
    fn a_key_used_as_a_file_name_is_not_shown() {
        let folder = Folder::new("name");
        let name = "5e".repeat(32);
        let path = folder.0.join(&name);
        let key = [7; KEY_BYTES];
        let mut errors = vec![read_secret(&path, Secret::Psk).unwrap_err()];
        write_secret(&path, Secret::Psk, &key).unwrap();
        errors.push(write_secret(&path, Secret::Psk, &key).unwrap_err());
        errors.push(read_secret(&path, Secret::PrivateKey).unwrap_err());
        fs::remove_file(&path).unwrap();
        write_secret(&path, Secret::Psk, &[0; KEY_BYTES]).unwrap();
        errors.push(read_secret(&path, Secret::Psk).unwrap_err());
        for error in errors {
            assert!(!format!("{error:?}").contains(&name), "{error:?}");
        }
    }

    #[test]
    fn only_the_owner_and_administrators_may_read_a_secret() {
        let folder = Folder::new("access");
        let path = folder.0.join("client.key");
        write_secret(&path, Secret::PrivateKey, &[7; KEY_BYTES]).unwrap();
        let system = std::env::var_os("SystemRoot").unwrap();
        let output = std::process::Command::new(Path::new(&system).join("System32/icacls.exe"))
            .arg(&path)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        let entries = text.matches(":(").count();
        assert_eq!(entries, 3, "{text}");
        assert!(!text.contains("(I)"), "nothing is inherited: {text}");
    }
}
