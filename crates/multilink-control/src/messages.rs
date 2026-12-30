//! The messages: a length of 4 bytes (little endian), then JSON.

use std::io::{self, ErrorKind};
use std::net::{Ipv4Addr, SocketAddrV4};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

pub const VERSION: u32 = 1;
pub const MAX_REQUEST_BYTES: usize = 4 * 1024;
pub const MAX_RESPONSE_BYTES: usize = 64 * 1024;
pub const LENGTH_BYTES: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    // Braces, because serde would ignore unknown fields without them.
    Status {},
    /// Describe what connecting would change. Changes nothing.
    Plan {},
    /// Carry out the plan that the user has seen and confirmed.
    Connect {
        plan_id: String,
        confirmed: bool,
    },
    Disconnect {},
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Response {
    Status(Status),
    Plan(Plan),
    Refused(Refusal),
}

/// The names are the ones of `docs/UI_BACKEND_CONTRACT.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    ValidationError,
    ConfigError,
    PrivilegeRequired,
    NotImplemented,
    InternalError,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    pub code: ErrorCode,
    pub message: String,
    pub retryable: bool,
}

impl Refusal {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            retryable: false,
        }
    }

    pub fn retryable(self) -> Self {
        Self {
            retryable: true,
            ..self
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// Valid once and for a short time.
    pub plan_id: String,
    /// Nothing in Windows changes.
    pub simulated: bool,
    /// Names of the networks that are connected now.
    pub networks: Vec<String>,
    pub changes: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Disconnected,
    /// None of the configured networks is connected.
    WaitingForNetwork,
    Connecting,
    Connected,
    Reconnecting,
    Disconnecting,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub state: State,
    pub simulated: bool,
    pub tunnel: Option<Tunnel>,
    /// Why the last connection failed or ended.
    pub last_error: Option<Refusal>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tunnel {
    pub server: SocketAddrV4,
    pub address: Ipv4Addr,
    pub dns: Ipv4Addr,
    pub mtu: u16,
    pub sent_bytes: u64,
    pub received_bytes: u64,
    pub paths: Vec<Path>,
    pub last_problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Path {
    pub name: String,
    pub backup: bool,
    /// `None` while the network is missing.
    pub interface: Option<u32>,
    /// `None` until the server has accepted the path.
    pub health: Option<String>,
    pub rtt_us: u64,
    pub loss_ppm: u32,
    pub sent_bytes: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope<T> {
    version: u32,
    body: T,
}

/// A complete message with its length.
pub fn encode<T: Serialize>(body: &T, max: usize) -> io::Result<Vec<u8>> {
    let mut message = vec![0; LENGTH_BYTES];
    let version = VERSION;
    serde_json::to_writer(&mut message, &Envelope { version, body })?;
    let length = message.len() - LENGTH_BYTES;
    if length > max {
        return Err(invalid("the message is too long"));
    }
    message[..LENGTH_BYTES].copy_from_slice(&(length as u32).to_le_bytes());
    Ok(message)
}

/// Check the length before any memory is reserved for the message.
pub fn length(bytes: [u8; LENGTH_BYTES], max: usize) -> io::Result<usize> {
    match usize::try_from(u32::from_le_bytes(bytes)) {
        Ok(length) if (1..=max).contains(&length) => Ok(length),
        _ => Err(invalid("the message has an invalid length")),
    }
}

/// Decode a message without its length. The error never repeats the content.
pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, Refusal> {
    #[derive(Deserialize)]
    struct Version {
        version: u32,
    }
    let refuse = |why: &str| Refusal::new(ErrorCode::ValidationError, why);
    let version = serde_json::from_slice::<Version>(bytes)
        .map_err(|_| refuse("this is not a MultiLink message"))?
        .version;
    if version != VERSION {
        return Err(refuse(
            "the service and this program have different versions, update both",
        ));
    }
    let envelope: Envelope<T> = serde_json::from_slice(bytes)
        .map_err(|_| refuse("the message has an unknown command or wrong fields"))?;
    Ok(envelope.body)
}

fn invalid(why: &str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, why)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(text: &str) -> Result<Request, Refusal> {
        decode(text.as_bytes())
    }

    #[test]
    fn every_command_survives_the_way() {
        for body in [
            Request::Status {},
            Request::Plan {},
            Request::Connect {
                plan_id: "ab".into(),
                confirmed: true,
            },
            Request::Disconnect {},
        ] {
            let message = encode(&body, MAX_REQUEST_BYTES).unwrap();
            let (start, rest) = message.split_at(LENGTH_BYTES);
            let length = length(start.try_into().unwrap(), MAX_REQUEST_BYTES).unwrap();
            assert_eq!(length, rest.len());
            assert_eq!(decode::<Request>(rest).unwrap(), body);
        }
        let known = r#"{"version":1,"body":{"command":"status"}}"#;
        assert_eq!(request(known).unwrap(), Request::Status {});
    }

    #[test]
    fn anything_unexpected_is_refused() {
        for bad in [
            "",
            "{}",
            "[]",
            "null",
            r#"{"version":1}"#,
            r#"{"version":1,"body":{}}"#,
            r#"{"version":1,"body":{"command":"set_server"}}"#,
            r#"{"version":1,"body":{"command":"STATUS"}}"#,
            r#"{"version":1,"body":{"command":"status","path":"C:\\x"}}"#,
            r#"{"version":1,"body":{"command":"plan","config":"x"}}"#,
            r#"{"version":1,"body":{"command":"disconnect"},"more":1}"#,
            r#"{"version":1,"body":{"command":"connect","plan_id":"a"}}"#,
            r#"{"version":1,"body":{"command":"connect","plan_id":1,"confirmed":true}}"#,
            r#"{"version":1,"body":{"command":"connect","plan_id":"a","confirmed":"true"}}"#,
            r#"{"version":1,"body":{"command":"status"}} x"#,
        ] {
            assert_eq!(request(bad).unwrap_err().code, ErrorCode::ValidationError);
        }
        assert!(decode::<Request>(&[0xFF; 8]).is_err());
        let deep = "[".repeat(MAX_REQUEST_BYTES);
        request(&deep).unwrap_err();
    }

    #[test]
    fn errors_do_not_repeat_the_message() {
        let text = r#"{"version":1,"body":{"command":"SECRET","x":"SECRET"}}"#;
        let error = format!("{:?}", request(text).unwrap_err());
        assert!(!error.contains("SECRET"), "{error}");
    }

    #[test]
    fn another_version_is_named_as_the_reason() {
        let text = r#"{"version":2,"body":{"command":"something_new"}}"#;
        assert!(request(text).unwrap_err().message.contains("versions"));
    }

    #[test]
    fn the_length_is_limited_in_both_directions() {
        let read = |n: u32| length(n.to_le_bytes(), 100);
        assert_eq!(read(1).unwrap(), 1);
        assert_eq!(read(100).unwrap(), 100);
        for bad in [0, 101, u32::MAX] {
            assert_eq!(read(bad).unwrap_err().kind(), ErrorKind::InvalidData);
        }
        let long = Request::Connect {
            plan_id: "a".repeat(MAX_REQUEST_BYTES),
            confirmed: true,
        };
        encode(&long, MAX_REQUEST_BYTES).unwrap_err();
    }
}
