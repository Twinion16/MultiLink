//! Engine error types.

use std::fmt;

use multilink_proto::{CodecError, HandshakeError, ReorderError, SchedulerError, TransportError};

/// Failure in a client or server engine operation.
#[derive(Debug)]
pub enum EngineError {
    /// Handshake wrapper failed.
    Handshake(HandshakeError),
    /// Encrypted transport failed.
    Transport(TransportError),
    /// Wire codec failed while framing/unframing a packet.
    Codec(CodecError),
    /// Scheduler configuration/operation failed.
    Scheduler(SchedulerError),
    /// Reorder-buffer configuration failed.
    Reorder(ReorderError),
    /// Operating-system randomness failed.
    Random(String),
    /// Configuration is invalid.
    InvalidConfig(String),
    /// No configured/registered path has this ID.
    UnknownPath(u8),
    /// The only open path cannot be closed.
    LastPath(u8),
    /// No active server session has this ID.
    UnknownSession(u64),
    /// Data was submitted without an established session.
    NotConnected,
    /// Payload exceeds the negotiated inner MTU.
    PayloadTooLarge { len: usize, max: usize },
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Handshake(error) => write!(f, "handshake error: {error}"),
            Self::Transport(error) => write!(f, "transport error: {error}"),
            Self::Codec(error) => write!(f, "codec error: {error}"),
            Self::Scheduler(error) => write!(f, "scheduler error: {error}"),
            Self::Reorder(error) => write!(f, "reorder error: {error}"),
            Self::Random(error) => write!(f, "random source error: {error}"),
            Self::InvalidConfig(error) => write!(f, "invalid configuration: {error}"),
            Self::UnknownPath(path_id) => write!(f, "unknown path id {path_id}"),
            Self::LastPath(path_id) => write!(f, "path {path_id} is the only open path"),
            Self::UnknownSession(session_id) => write!(f, "unknown session id {session_id}"),
            Self::NotConnected => f.write_str("no established session"),
            Self::PayloadTooLarge { len, max } => {
                write!(f, "payload of {len} bytes exceeds inner MTU {max}")
            }
        }
    }
}

impl std::error::Error for EngineError {}

impl From<HandshakeError> for EngineError {
    fn from(error: HandshakeError) -> Self {
        Self::Handshake(error)
    }
}

impl From<TransportError> for EngineError {
    fn from(error: TransportError) -> Self {
        Self::Transport(error)
    }
}

impl From<CodecError> for EngineError {
    fn from(error: CodecError) -> Self {
        Self::Codec(error)
    }
}

impl From<SchedulerError> for EngineError {
    fn from(error: SchedulerError) -> Self {
        Self::Scheduler(error)
    }
}

impl From<ReorderError> for EngineError {
    fn from(error: ReorderError) -> Self {
        Self::Reorder(error)
    }
}
