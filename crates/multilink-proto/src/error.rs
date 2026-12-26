//! Typed errors for the protocol core.

use std::fmt;

/// Decoding/encoding failure. No variant contains secret material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodecError {
    DatagramTooLarge {
        len: usize,
    },
    Truncated {
        context: &'static str,
        needed: usize,
        available: usize,
    },
    InvalidMagic([u8; 2]),
    UnsupportedVersion(u8),
    InvalidOuterType(u8),
    UnexpectedOuterType(&'static str),
    InvalidInnerType(u8),
    ReservedInnerType(u8),
    InvalidPathId(u8),
    PathIdMismatch {
        header: u8,
        body: u8,
    },
    LengthMismatch {
        declared: usize,
        actual: usize,
    },
    TrailingBytes {
        remaining: usize,
    },
    NonEmptyPayload {
        kind: &'static str,
        len: usize,
    },
    EmptyPayload {
        kind: &'static str,
    },
    EmptyData,
    LabelTooLong {
        len: usize,
    },
    InvalidLabelUtf8,
    TextTooLong {
        len: usize,
    },
    InvalidTextUtf8,
    PayloadTooLarge {
        len: usize,
    },
    InvalidMtu(u16),
    InvalidPathAckStatus(u8),
    InvalidSessionCloseReason(u8),
    InvalidErrorCode(u16),
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DatagramTooLarge { len } => {
                write!(f, "datagram length {len} exceeds UDP payload limit")
            }
            Self::Truncated {
                context,
                needed,
                available,
            } => write!(
                f,
                "truncated {context}: need {needed} bytes, have {available}"
            ),
            Self::InvalidMagic(magic) => write!(f, "invalid magic {magic:02x?}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported protocol version {v}"),
            Self::InvalidOuterType(t) => write!(f, "invalid outer type {t}"),
            Self::UnexpectedOuterType(context) => {
                write!(f, "outer type is not valid for {context}")
            }
            Self::InvalidInnerType(t) => write!(f, "invalid inner type {t}"),
            Self::ReservedInnerType(t) => write!(f, "reserved inner type {t} is unsupported in v1"),
            Self::InvalidPathId(id) => write!(f, "invalid path id {id}"),
            Self::PathIdMismatch { header, body } => {
                write!(f, "path id mismatch: header {header}, body {body}")
            }
            Self::LengthMismatch { declared, actual } => {
                write!(
                    f,
                    "payload length mismatch: declared {declared}, actual {actual}"
                )
            }
            Self::TrailingBytes { remaining } => write!(f, "{remaining} trailing byte(s)"),
            Self::NonEmptyPayload { kind, len } => {
                write!(f, "{kind} must have an empty payload, got {len} bytes")
            }
            Self::EmptyPayload { kind } => write!(f, "{kind} payload is empty"),
            Self::EmptyData => write!(f, "DATA payload must not be empty"),
            Self::LabelTooLong { len } => write!(f, "label length {len} exceeds limit"),
            Self::InvalidLabelUtf8 => write!(f, "label is not valid UTF-8"),
            Self::TextTooLong { len } => write!(f, "text length {len} exceeds limit"),
            Self::InvalidTextUtf8 => write!(f, "text is not valid UTF-8"),
            Self::PayloadTooLarge { len } => write!(f, "payload length {len} exceeds u16"),
            Self::InvalidMtu(mtu) => write!(f, "invalid MTU {mtu}"),
            Self::InvalidPathAckStatus(s) => write!(f, "invalid PATH_ACK status {s}"),
            Self::InvalidSessionCloseReason(r) => write!(f, "invalid SESSION_CLOSE reason {r}"),
            Self::InvalidErrorCode(c) => write!(f, "invalid ERROR code {c}"),
        }
    }
}

impl std::error::Error for CodecError {}

/// Handshake failure. Never contains keys or PSKs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandshakeError {
    Codec(CodecError),
    Noise(String),
    WrongMessageType {
        expected: &'static str,
        actual: &'static str,
    },
    TimestampOutOfRange {
        skew_us: u64,
    },
    UnsupportedProtocolVersion(u16),
    InvalidMtu(u16),
    InvalidSessionId,
    KeyIdMismatch {
        expected: [u8; 4],
        actual: [u8; 4],
    },
    ClientNotAllowed,
    MissingRemoteStatic,
    RemoteStaticMismatch,
    IncompleteHandshake,
    RandomSource(String),
}

impl fmt::Display for HandshakeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Codec(e) => write!(f, "handshake codec error: {e}"),
            Self::Noise(e) => write!(f, "Noise handshake failed: {e}"),
            Self::WrongMessageType { expected, actual } => {
                write!(
                    f,
                    "wrong handshake message type: expected {expected}, got {actual}"
                )
            }
            Self::TimestampOutOfRange { skew_us } => {
                write!(f, "handshake timestamp outside ±120 s (skew {skew_us} us)")
            }
            Self::UnsupportedProtocolVersion(v) => {
                write!(f, "unsupported handshake protocol version {v}")
            }
            Self::InvalidMtu(mtu) => write!(f, "invalid accepted MTU {mtu}"),
            Self::InvalidSessionId => write!(f, "invalid zero session id"),
            Self::KeyIdMismatch { expected, actual } => write!(
                f,
                "handshake key_id mismatch: expected {}, got {}",
                hex4(*expected),
                hex4(*actual)
            ),
            Self::ClientNotAllowed => write!(f, "client static key is not allowlisted"),
            Self::MissingRemoteStatic => write!(f, "handshake did not expose a remote static key"),
            Self::RemoteStaticMismatch => {
                write!(
                    f,
                    "authenticated remote static key does not match pinned key"
                )
            }
            Self::IncompleteHandshake => write!(f, "Noise handshake is not complete"),
            Self::RandomSource(e) => write!(f, "system random source failed: {e}"),
        }
    }
}

impl std::error::Error for HandshakeError {}

impl From<CodecError> for HandshakeError {
    fn from(value: CodecError) -> Self {
        Self::Codec(value)
    }
}

/// Transport encryption/decryption failure. All variants are drop-worthy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    Codec(CodecError),
    SessionExhausted,
    NonceDesync {
        expected: u64,
        actual: u64,
    },
    WrongOuterType(OuterTypeName),
    WrongSession {
        expected: u64,
        actual: u64,
    },
    ReplayDuplicate(u64),
    ReplayTooOld(u64),
    SequenceOutOfRange(u64),
    AeadFailure,
    Noise(String),
    TypeMismatch {
        outer: &'static str,
        inner: InnerTypeName,
    },
    DatagramTooLarge {
        len: usize,
    },
}

/// Name-only wrapper so error enums stay Copy/PartialEq without exposing internals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OuterTypeName(pub &'static str);

/// Name-only inner type in errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InnerTypeName(pub &'static str);

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Codec(e) => write!(f, "transport codec error: {e}"),
            Self::SessionExhausted => write!(f, "session send sequence exhausted; re-establish"),
            Self::NonceDesync { expected, actual } => {
                write!(
                    f,
                    "transport nonce desync: expected {expected}, actual {actual}"
                )
            }
            Self::WrongOuterType(t) => write!(f, "unexpected encrypted outer type {}", t.0),
            Self::WrongSession { expected, actual } => {
                write!(f, "wrong session id: expected {expected}, got {actual}")
            }
            Self::ReplayDuplicate(seq) => write!(f, "duplicate/replayed sequence {seq}"),
            Self::ReplayTooOld(seq) => write!(f, "sequence {seq} is older than replay window"),
            Self::SequenceOutOfRange(seq) => {
                write!(
                    f,
                    "sequence {seq} is at or above the 2^32 transport ceiling"
                )
            }
            Self::AeadFailure => write!(f, "AEAD authentication failed"),
            Self::Noise(err) => write!(f, "Noise transport failure: {err}"),
            Self::TypeMismatch { outer, inner } => {
                write!(
                    f,
                    "outer type {outer} inconsistent with inner type {}",
                    inner.0
                )
            }
            Self::DatagramTooLarge { len } => {
                write!(
                    f,
                    "encrypted datagram length {len} exceeds UDP payload limit"
                )
            }
        }
    }
}

impl std::error::Error for TransportError {}

impl From<CodecError> for TransportError {
    fn from(value: CodecError) -> Self {
        Self::Codec(value)
    }
}

/// Reorder-buffer configuration error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReorderError {
    TimeoutTooLarge { timeout_us: u64, max_us: u64 },
    ZeroMaxPackets,
    ZeroMaxBytes,
}

impl fmt::Display for ReorderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TimeoutTooLarge { timeout_us, max_us } => write!(
                f,
                "reorder timeout {timeout_us} us exceeds maximum {max_us} us"
            ),
            Self::ZeroMaxPackets => f.write_str("reorder packet limit must be non-zero"),
            Self::ZeroMaxBytes => f.write_str("reorder byte limit must be non-zero"),
        }
    }
}

impl std::error::Error for ReorderError {}

/// Scheduler configuration error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchedulerError {
    InvalidPathId(u8),
    UnknownPath(u8),
    DuplicatePath(u8),
    TooManyPaths(usize),
    ZeroBandwidth(u8),
    ZeroBaseRtt(u8),
    InvalidRedundantCopies(u8),
    ZeroQueuePackets,
    ZeroQueueBytes,
    ZeroMss,
    ZeroMinRate,
}

impl fmt::Display for SchedulerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPathId(id) => write!(f, "invalid path id {id}"),
            Self::UnknownPath(id) => write!(f, "path {id} is not registered"),
            Self::DuplicatePath(id) => write!(f, "duplicate path id {id}"),
            Self::TooManyPaths(n) => write!(f, "too many paths ({n})"),
            Self::ZeroBandwidth(id) => write!(f, "path {id} has zero bandwidth"),
            Self::ZeroBaseRtt(id) => write!(f, "path {id} has a zero base RTT"),
            Self::InvalidRedundantCopies(n) => write!(f, "invalid redundant copy count {n}"),
            Self::ZeroQueuePackets => f.write_str("scheduler queue packet limit must be non-zero"),
            Self::ZeroQueueBytes => f.write_str("scheduler queue byte limit must be non-zero"),
            Self::ZeroMss => f.write_str("scheduler MSS must be non-zero"),
            Self::ZeroMinRate => f.write_str("scheduler minimum rate must be non-zero"),
        }
    }
}

impl std::error::Error for SchedulerError {}

fn hex4(bytes: [u8; 4]) -> String {
    format!(
        "{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3]
    )
}
