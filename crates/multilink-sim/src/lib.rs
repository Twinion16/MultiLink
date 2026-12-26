//! MultiLink deterministic virtual-clock network simulator.
//!
//! This crate wires the real `multilink-proto` handshake, transport, replay,
//! reorder and scheduler code into a seeded event-driven path model. It
//! performs no real network or operating-system I/O and never sleeps. Every
//! result is **simulated** and must never be presented as an internet
//! measurement.

pub mod config;
pub mod engine;
pub mod error;
pub mod model;
pub mod report;
pub mod rng;
pub mod scenarios;

pub use config::{
    DEFAULT_HEARTBEAT_INTERVAL_US, DEFAULT_RECONNECT_INITIAL_BACKOFF_US,
    DEFAULT_RECONNECT_MAX_BACKOFF_US, DEFAULT_SEED, SimConfig, SourceConfig,
};
pub use engine::simulate;
pub use error::SimError;
pub use model::{
    IPV4_TUNNEL_OVERHEAD, IPV4_UDP_OVERHEAD, OutageWindow, PROTOCOL_OVERHEAD, PacketKind,
    PathArrival, PathDropReason, PathEnqueueResult, PathModel, PathModelStats, PathSpec,
};
pub use report::{
    Check, HandshakeReport, HealthTransition, LatencyReport, PathReport, ReorderReport,
    SchedulerReport, SimReport, TransportReport,
};
pub use rng::Rng;
pub use scenarios::{
    SCENARIOS, ScenarioInfo, list_scenarios, normalize_id, run_all, run_scenario,
    run_scenario_default, scenario_config,
};
