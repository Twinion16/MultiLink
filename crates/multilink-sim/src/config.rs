//! Scenario-independent simulation configuration.

use multilink_proto::{ReorderConfig, SchedulerConfig};

use crate::model::{OutageWindow, PathSpec};

/// Default RNG seed used by the CLI and tests (`0x4D756C74694C696E`).
pub const DEFAULT_SEED: u64 = 0x4D75_6C74_694C_696E;
/// Default heartbeat interval: 1 s.
pub const DEFAULT_HEARTBEAT_INTERVAL_US: u64 = 1_000_000;
/// Default first reconnect backoff: 500 ms.
pub const DEFAULT_RECONNECT_INITIAL_BACKOFF_US: u64 = 500_000;
/// Default maximum reconnect backoff: 4 s.
pub const DEFAULT_RECONNECT_MAX_BACKOFF_US: u64 = 4_000_000;

/// Packet source configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceConfig {
    /// Virtual time of the first generated packet.
    pub start_us: u64,
    /// Exclusive end of generation.
    pub end_us: u64,
    /// Offered inner-payload rate in bits per second.
    pub offered_bps: u64,
    /// Inner payload size; `0` selects the effective inner MTU.
    pub payload_len: usize,
}

impl SourceConfig {
    /// Source active from `start_us` to `end_us`.
    pub const fn new(start_us: u64, end_us: u64, offered_bps: u64) -> Self {
        Self {
            start_us,
            end_us,
            offered_bps,
            payload_len: 0,
        }
    }

    /// Override the payload length instead of deriving it from path MTUs.
    pub const fn with_payload_len(mut self, payload_len: usize) -> Self {
        self.payload_len = payload_len;
        self
    }
}

/// Complete configuration for one simulation run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimConfig {
    /// Scenario identifier.
    pub scenario: String,
    /// Scenario title.
    pub title: String,
    /// Total virtual duration (exclusive end of processed events).
    pub duration_us: u64,
    /// Measurement window start (inclusive).
    pub measurement_start_us: u64,
    /// Measurement window end (exclusive).
    pub measurement_end_us: u64,
    /// Scheduler configuration.
    pub scheduler: SchedulerConfig,
    /// Reorder buffer configuration.
    pub reorder: ReorderConfig,
    /// Paths sorted by the runner before execution.
    pub paths: Vec<PathSpec>,
    /// Optional data source.
    pub source: Option<SourceConfig>,
    /// Enable periodic heartbeats.
    pub heartbeats: bool,
    /// Heartbeat interval.
    pub heartbeat_interval_us: u64,
    /// Half-open windows where the server process is down/restarting.
    pub server_down_windows: Vec<OutageWindow>,
    /// Whether an all-Dead path set triggers a reconnect campaign.
    pub reconnect_enabled: bool,
    /// First backoff after a failed reconnect attempt.
    pub reconnect_initial_backoff_us: u64,
    /// Maximum reconnect backoff.
    pub reconnect_max_backoff_us: u64,
    /// Optional timestamp to inject an oversized probe.
    pub oversize_probe_at_us: Option<u64>,
    /// Path to use for the oversized probe.
    pub oversize_probe_path_id: Option<u8>,
    /// Payload length for the oversized probe.
    pub oversize_probe_payload_len: usize,
}

impl SimConfig {
    /// Base configuration with scheduler/reorder defaults and heartbeats on.
    pub fn new(scenario: &str, title: &str, duration_us: u64) -> Self {
        Self {
            scenario: scenario.to_owned(),
            title: title.to_owned(),
            duration_us,
            measurement_start_us: 0,
            measurement_end_us: duration_us,
            scheduler: SchedulerConfig::default(),
            reorder: ReorderConfig::default(),
            paths: Vec::new(),
            source: None,
            heartbeats: true,
            heartbeat_interval_us: DEFAULT_HEARTBEAT_INTERVAL_US,
            server_down_windows: Vec::new(),
            reconnect_enabled: false,
            reconnect_initial_backoff_us: DEFAULT_RECONNECT_INITIAL_BACKOFF_US,
            reconnect_max_backoff_us: DEFAULT_RECONNECT_MAX_BACKOFF_US,
            oversize_probe_at_us: None,
            oversize_probe_path_id: None,
            oversize_probe_payload_len: 0,
        }
    }

    /// Set the throughput measurement window.
    pub const fn with_measurement_window(mut self, start_us: u64, end_us: u64) -> Self {
        self.measurement_start_us = start_us;
        self.measurement_end_us = end_us;
        self
    }

    /// Set the scheduler configuration.
    pub fn with_scheduler(mut self, scheduler: SchedulerConfig) -> Self {
        self.scheduler = scheduler;
        self
    }

    /// Set the reorder buffer configuration.
    pub const fn with_reorder(mut self, reorder: ReorderConfig) -> Self {
        self.reorder = reorder;
        self
    }

    /// Set paths.
    pub fn with_paths(mut self, paths: Vec<PathSpec>) -> Self {
        self.paths = paths;
        self
    }

    /// Set source configuration.
    pub const fn with_source(mut self, source: SourceConfig) -> Self {
        self.source = Some(source);
        self
    }

    /// Disable or enable heartbeats.
    pub const fn with_heartbeats(mut self, enabled: bool) -> Self {
        self.heartbeats = enabled;
        self
    }

    /// Set server down windows and enable reconnection logic.
    pub fn with_server_down_windows(mut self, windows: Vec<OutageWindow>) -> Self {
        self.server_down_windows = windows;
        self.reconnect_enabled = true;
        self
    }

    /// Configure the oversized probe injection.
    pub const fn with_oversize_probe(
        mut self,
        at_us: u64,
        path_id: u8,
        payload_len: usize,
    ) -> Self {
        self.oversize_probe_at_us = Some(at_us);
        self.oversize_probe_path_id = Some(path_id);
        self.oversize_probe_payload_len = payload_len;
        self
    }
}
