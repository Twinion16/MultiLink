//! How the command line and the desktop app talk to the MultiLink service.
//!
//! There are four commands. None of them carries a path, a key or a setting:
//! those are in files that only administrators can change.

pub mod messages;
#[cfg(windows)]
pub mod pipe;
mod sid;

pub use messages::{ErrorCode, Refusal, Request, Response, State, Status};
pub use sid::Sid;

/// Who sent a request. Windows tells the service, not the message.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Caller {
    Administrator,
    User,
}

/// The pipe of the installed service.
pub const SERVICE_PIPE: &str = r"\\.\pipe\MultiLink";
/// The pipe of `multilinkd simulate`, which changes nothing in Windows.
pub const SIMULATION_PIPE: &str = r"\\.\pipe\MultiLink.Simulation";
