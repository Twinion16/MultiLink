//! MultiLink core discovery and diagnostics.
//!
//! M1 scope: read-only Windows adapter/route/DNS discovery, classification,
//! and doctor checks. No network configuration changes.

pub mod discovery;
pub mod doctor;
pub mod model;

pub use discovery::{discover, discover_routes};
pub use doctor::doctor;
pub use model::*;
