//! Key files: 32 bytes written as 64 hexadecimal characters.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result, bail};
use zeroize::{Zeroize, Zeroizing};

pub use multilink_proto::key_text::{KEY_BYTES, decode_key, encode_key};

/// Read a secret key file that only its owner can access. Errors never contain
/// the path: somebody could have written the key itself instead of a file name.
pub fn read_secret(path: &Path) -> Result<Zeroizing<[u8; KEY_BYTES]>> {
    check_private(path)?;
    let mut bytes = fs::read(path).context("cannot read the key file")?;
    let key = match std::str::from_utf8(&bytes) {
        Ok(text) => decode_key(text),
        Err(_) => bail!("the key file is not text"),
    };
    bytes.zeroize();
    key.context("invalid key file")
}

/// Write a new secret key file. An existing file is never replaced.
pub fn write_secret(path: &Path, key: &[u8; KEY_BYTES]) -> Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path).context("cannot create the key file")?;
    file.write_all(encode_key(key).as_bytes())?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    Ok(())
}

#[cfg(unix)]
fn check_private(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let metadata = fs::metadata(path).context("cannot read the key file")?;
    if metadata.permissions().mode() & 0o077 != 0 {
        bail!("other users can access the key file; run chmod 600 on it");
    }
    Ok(())
}

#[cfg(not(unix))]
fn check_private(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_used_as_a_file_name_is_not_shown() {
        let folder =
            std::env::temp_dir().join(format!("multilink-server-name-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let name = "5e".repeat(32);
        let path = folder.join(&name);
        let mut errors = vec![read_secret(&path).unwrap_err()];
        write_secret(&path, &[7; KEY_BYTES]).unwrap();
        errors.push(write_secret(&path, &[7; KEY_BYTES]).unwrap_err());
        fs::write(&path, "short").unwrap();
        errors.push(read_secret(&path).unwrap_err());
        fs::write(&path, [0xff; 64]).unwrap();
        errors.push(read_secret(&path).unwrap_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
            errors.push(read_secret(&path).unwrap_err());
        }
        fs::remove_dir_all(&folder).unwrap();
        for error in errors {
            assert!(!format!("{error:?}").contains(&name), "{error:?}");
        }
    }
}
