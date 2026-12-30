//! MultiLink client: one UDP socket per network on one side, the tunnel device
//! on the other and the portable engine between them.
//!
//! This crate never creates an adapter and changes no Windows setting. The
//! caller provides a device that is ready to use.

#![deny(unsafe_code)]

mod client;
pub mod config;
pub mod device;
mod journal;
pub mod keys;
pub mod networks;
mod sockets;
pub mod status;

#[cfg(windows)]
pub mod adapters;

pub use client::{Client, run};
