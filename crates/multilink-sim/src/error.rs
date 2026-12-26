//! Simulation error type.

use std::fmt;

/// Fatal error while configuring or running a simulation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimError(pub String);

impl fmt::Display for SimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SimError {}

impl From<multilink_proto::HandshakeError> for SimError {
    fn from(value: multilink_proto::HandshakeError) -> Self {
        Self(format!("simulated handshake failed: {value}"))
    }
}

impl From<multilink_proto::SchedulerError> for SimError {
    fn from(value: multilink_proto::SchedulerError) -> Self {
        Self(format!("scheduler error: {value}"))
    }
}

impl From<multilink_proto::ReorderError> for SimError {
    fn from(value: multilink_proto::ReorderError) -> Self {
        Self(format!("reorder buffer error: {value}"))
    }
}

impl From<multilink_proto::CodecError> for SimError {
    fn from(value: multilink_proto::CodecError) -> Self {
        Self(format!("simulated codec error: {value}"))
    }
}

impl From<multilink_proto::TransportError> for SimError {
    fn from(value: multilink_proto::TransportError) -> Self {
        Self(format!("simulated transport error: {value}"))
    }
}
