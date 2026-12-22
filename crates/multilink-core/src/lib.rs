//! MultiLink core discovery and diagnostics.
//!
//! M1 scope: read-only Windows adapter/route/DNS discovery through native
//! Win32 APIs, PnP identity evidence, manual classification overrides,
//! interface-bound reachability probes, and doctor checks. No network
//! configuration changes.

pub mod config;
pub mod discovery;
pub mod doctor;
pub mod model;
pub mod probe;

pub use config::{
    CONFIG_ENV_VAR, ClassOverride, Config, DiscoveryOptions, adapter_matches_selector,
    default_config_path, parse_override, selector_matches,
};
pub use discovery::{discover, discover_routes, discover_with_options};
pub use doctor::{doctor, doctor_with_options};
pub use model::*;
pub use probe::{
    MAX_TIMEOUT_MS, default_targets, parse_target, probe_adapters, probe_adapters_with_options,
    probe_target, select_adapters, winsock_ready,
};
