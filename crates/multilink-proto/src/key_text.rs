//! Keys as text: 32 bytes written as 64 hexadecimal characters.

use std::fmt;

use zeroize::Zeroizing;

pub const KEY_BYTES: usize = 32;

/// Why a text is not a key. Never contains the text: it may be a secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyTextError {
    Length,
    Digit,
    Zero,
}

impl fmt::Display for KeyTextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Length => "a key has 64 hexadecimal characters",
            Self::Digit => "a key contains only the characters 0-9 and a-f",
            Self::Zero => "the key is all zeros",
        })
    }
}

impl std::error::Error for KeyTextError {}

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
pub fn decode_key(text: &str) -> Result<Zeroizing<[u8; KEY_BYTES]>, KeyTextError> {
    let digits = text.trim().as_bytes();
    if digits.len() != KEY_BYTES * 2 {
        return Err(KeyTextError::Length);
    }
    let mut key = Zeroizing::new([0; KEY_BYTES]);
    for (byte, pair) in key.iter_mut().zip(digits.as_chunks::<2>().0) {
        *byte = hex_digit(pair[0])? << 4 | hex_digit(pair[1])?;
    }
    if key.iter().all(|&byte| byte == 0) {
        return Err(KeyTextError::Zero);
    }
    Ok(key)
}

fn hex_digit(digit: u8) -> Result<u8, KeyTextError> {
    match char::from(digit).to_digit(16) {
        Some(value) => Ok(value as u8),
        None => Err(KeyTextError::Digit),
    }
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
            let error = decode_key(bad).unwrap_err().to_string();
            assert!(bad.len() < 4 || !error.contains(bad), "{error}");
        }
    }
}
