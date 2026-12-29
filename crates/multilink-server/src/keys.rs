//! Key files: 32 bytes written as 64 hexadecimal characters.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result, bail};
use zeroize::{Zeroize, Zeroizing};

pub const KEY_BYTES: usize = 32;

/// Encode key bytes as lower-case hexadecimal.
pub fn encode_key(bytes: &[u8; KEY_BYTES]) -> Zeroizing<String> {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = Zeroizing::new(String::with_capacity(KEY_BYTES * 2));
    for byte in bytes {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    text
}

/// Decode a key. Errors never repeat the input: it may be a secret.
pub fn decode_key(text: &str) -> Result<Zeroizing<[u8; KEY_BYTES]>> {
    let digits = text.trim().as_bytes();
    if digits.len() != KEY_BYTES * 2 {
        bail!("a key has {} hexadecimal characters", KEY_BYTES * 2);
    }
    let mut key = Zeroizing::new([0; KEY_BYTES]);
    for (byte, pair) in key.iter_mut().zip(digits.as_chunks::<2>().0) {
        *byte = hex_digit(pair[0])? << 4 | hex_digit(pair[1])?;
    }
    if key.iter().all(|&byte| byte == 0) {
        bail!("the key is all zeros");
    }
    Ok(key)
}

fn hex_digit(digit: u8) -> Result<u8> {
    match char::from(digit).to_digit(16) {
        Some(value) => Ok(value as u8),
        None => bail!("a key contains only the characters 0-9 and a-f"),
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_survive_a_round_trip() {
        let mut key = [0; KEY_BYTES];
        for (index, byte) in key.iter_mut().enumerate() {
            *byte = index as u8 * 7;
        }
        let text = encode_key(&key);
        assert_eq!(*decode_key(&text).unwrap(), key);
        assert_eq!(
            *decode_key(&format!("  {}\r\n", text.to_uppercase())).unwrap(),
            key
        );
    }

    #[test]
    fn bad_keys_are_refused_without_repeating_them() {
        let secret = "12345678901234567890123456789012345678901234567890123456789012zz";
        for bad in [
            "",
            "abc",
            &secret[..63],
            secret,
            &"é".repeat(32),
            &"0".repeat(64),
        ] {
            let error = format!("{:#}", decode_key(bad).unwrap_err());
            assert!(bad.len() < 4 || !error.contains(bad), "{error}");
        }
    }
}
