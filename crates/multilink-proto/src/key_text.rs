//! Keys as text: 32 bytes written as 64 hexadecimal characters. Also keeps
//! keys that somebody pasted into the wrong place out of error messages.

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

/// Explain a mistake in a TOML file without repeating anything from the file.
/// `message` and `start` (the position in `text`) come from the TOML parser,
/// whose message can contain the wrong value.
pub fn file_mistake(text: &str, start: Option<usize>, message: &str) -> String {
    let before = start.and_then(|start| text.get(..start));
    let line = before.map_or(1, |before| before.matches('\n').count() + 1);
    // A value can contain this too, but then it is not the last one.
    let (found, expected) = match message.rsplit_once(", expected ") {
        Some((found, expected)) => (found, Some(expected)),
        None => (message, None),
    };
    let is = |start| message.starts_with(start);
    let reason = match expected {
        _ if is("missing field `") => message.to_owned(),
        Some(expected) if is("unknown field ") => format!("unknown setting, expected {expected}"),
        Some(expected) if is("invalid type: ") || is("invalid value: ") => {
            format!("wrong value, expected {expected}")
        }
        // Syntax errors have fixed texts. A quote would begin a value.
        _ if found.contains(['"', '`']) => "this is not valid".to_owned(),
        _ => message.to_owned(),
    };
    format!("line {line}: {reason}")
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
    fn mistakes_in_a_file_are_explained_without_its_content() {
        for (message, shown) in [
            (
                "invalid type: string \"KEY, expected KEY\", expected u32",
                "wrong value, expected u32",
            ),
            (
                "invalid value: integer `KEY`, expected u16",
                "wrong value, expected u16",
            ),
            (
                "unknown field `KEY`, expected one of `mtu`, `dns`",
                "unknown setting, expected one of `mtu`, `dns`",
            ),
            (
                "unknown field `KEY`, there are no fields",
                "this is not valid",
            ),
            ("a new message about `KEY`", "this is not valid"),
            ("missing field `dns`", "missing field `dns`"),
            ("invalid IPv4 address syntax", "invalid IPv4 address syntax"),
            (
                "invalid basic string, expected `\"`",
                "invalid basic string, expected `\"`",
            ),
        ] {
            let text = "a = 1\nb = 2\n";
            assert_eq!(
                file_mistake(text, Some(6), message),
                format!("line 2: {shown}")
            );
        }
        assert_eq!(file_mistake("a", None, "x"), "line 1: x");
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
