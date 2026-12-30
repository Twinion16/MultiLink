//! The harness for the manual G3 test. It shows its steps and does nothing
//! else, unless the owners have approved the run and the gate finds the
//! disposable virtual machine that they named.

#[cfg(all(test, feature = "network-writer"))]
compile_error!("tests must never be built with the code that changes Windows");

pub mod gate;
pub mod lab;
pub mod ping;
pub mod smbios;
pub mod state;
pub mod steps;

#[cfg(windows)]
pub mod facts;
#[cfg(any(windows, target_os = "linux"))]
pub mod harness;
#[cfg(all(windows, target_arch = "x86_64", feature = "network-writer"))]
pub mod windows;
