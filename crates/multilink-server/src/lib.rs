//! MultiLink aggregation server: a UDP socket on one side, a tunnel device on
//! the other and the portable engine between them.
//!
//! Only the tunnel device and the waiting loop are specific to Linux.

#![deny(unsafe_code)]

pub mod config;
pub mod journal;
pub mod keys;
pub mod service;
pub mod status;

pub use multilink_engine::clock;

#[cfg(target_os = "linux")]
pub mod linux;
