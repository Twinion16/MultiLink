//! Key files: 32 bytes written as 64 hexadecimal characters.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result, bail};
use zeroize::{Zeroize, Zeroizing};

pub use multilink_proto::key_text::{KEY_BYTES, decode_key, encode_key};

/// Read a secret key file that only its owner can access.
pub fn read_secret(path: &Path) -> Result<Zeroizing<[u8; KEY_BYTES]>> {
    let shown = path.display();
    check_private(path)?;
    let mut bytes = fs::read(path).with_context(|| format!("cannot read key file '{shown}'"))?;
    let key = match std::str::from_utf8(&bytes) {
        Ok(text) => decode_key(text),
        Err(_) => bail!("key file '{shown}' is not text"),
    };
    bytes.zeroize();
    key.with_context(|| format!("invalid key file '{shown}'"))
}

/// Write a new secret key file. An existing file is never replaced.
pub fn write_secret(path: &Path, key: &[u8; KEY_BYTES]) -> Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options
        .open(path)
        .with_context(|| format!("cannot create key file '{}'", path.display()))?;
    file.write_all(encode_key(key).as_bytes())?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    Ok(())
}

#[cfg(unix)]
fn check_private(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let shown = path.display();
    let metadata = fs::metadata(path).with_context(|| format!("cannot read key file '{shown}'"))?;
    if metadata.permissions().mode() & 0o077 != 0 {
        bail!("other users can access key file '{shown}'; run: chmod 600 '{shown}'");
    }
    Ok(())
}

#[cfg(not(unix))]
fn check_private(_path: &Path) -> Result<()> {
    Ok(())
}
