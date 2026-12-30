//! The background service. It holds the only connection of this computer and
//! takes its few commands from a local pipe.

#[cfg(all(test, feature = "network-writer"))]
compile_error!("tests must never be built with the code that changes Windows");

pub mod log;
mod preview;
pub mod runner;
pub mod service;
pub mod settings;

#[cfg(windows)]
pub mod networks;
#[cfg(windows)]
pub mod simulation;
#[cfg(all(windows, target_arch = "x86_64", feature = "network-writer"))]
pub mod windows;
