//! Client and server engine configuration.

use multilink_proto::{
    Capabilities, DEFAULT_INNER_MTU, InitiatorConfig, MAX_LABEL_LEN, MAX_PATHS, MIN_INNER_MTU,
    ReorderConfig, ResponderConfig, SchedulerConfig,
};

use crate::addressing::InnerAddressing;
use crate::error::EngineError;

/// Default interval between path heartbeats (1 s).
pub const DEFAULT_HEARTBEAT_INTERVAL_US: u64 = 1_000_000;
/// Default interval for probing a Dead path (2 s).
pub const DEFAULT_DEAD_PROBE_INTERVAL_US: u64 = 2_000_000;
/// Initial handshake retransmission delay (250 ms).
pub const DEFAULT_HANDSHAKE_RETRY_INITIAL_US: u64 = 250_000;
/// Maximum HANDSHAKE_INIT attempts per handshake phase (5 attempts).
pub const DEFAULT_HANDSHAKE_MAX_ATTEMPTS: u32 = 5;
/// Initial reconnect delay (500 ms).
pub const DEFAULT_RECONNECT_INITIAL_BACKOFF_US: u64 = 500_000;
/// Maximum reconnect delay (30 s).
pub const DEFAULT_RECONNECT_MAX_BACKOFF_US: u64 = 30_000_000;
/// Idle session timeout on the server (120 s).
pub const DEFAULT_IDLE_TIMEOUT_US: u64 = 120_000_000;
/// Default server session cap (configurable; not a product device cap).
pub const DEFAULT_MAX_SESSIONS: usize = 16;
/// Default handshake rate limit per source IP per second.
pub const DEFAULT_HANDSHAKE_RATE_PER_IP_PER_SEC: u32 = 5;
/// Default global handshake rate limit per second.
pub const DEFAULT_HANDSHAKE_RATE_GLOBAL_PER_SEC: u32 = 100;
/// Default speed assumed for a server-side path until real feedback arrives.
pub const DEFAULT_SERVER_PATH_CAPACITY_BPS: u64 = 10_000_000;
/// Default upper limit for the measured speed of a server-side path (1 Gbps).
pub const DEFAULT_SERVER_PATH_MAX_CAPACITY_BPS: u64 = 1_000_000_000;
/// Default base RTT assumed for a server-side path until real feedback arrives.
pub const DEFAULT_SERVER_PATH_RTT_US: u64 = 20_000;

/// Client-side description of one local network path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientPathConfig {
    /// Protocol path ID (`0..MAX_PATHS`).
    pub path_id: u8,
    /// Platform interface index (diagnostic only; sent in `PATH_HELLO`).
    pub if_index: u32,
    /// Local IP as 16 bytes (IPv4-mapped IPv6 for IPv4, or native IPv6).
    pub local_ip: [u8; 16],
    /// Current inner MTU advertised for this path.
    pub mtu: u16,
    /// Human-readable diagnostic label (no secrets).
    pub label: String,
    /// Highest upload speed assumed for this path in bits per second.
    pub capacity_bps: u64,
    /// Speed assumed until the path has been measured.
    pub initial_bps: u64,
    /// Initial scheduler base RTT assumption in microseconds.
    pub base_rtt_us: u64,
    /// Whether the scheduler treats this path as a backup.
    pub backup: bool,
}

impl ClientPathConfig {
    /// Create a path with default identity fields and the given scheduler rates.
    pub fn new(path_id: u8, capacity_bps: u64, base_rtt_us: u64) -> Self {
        Self {
            path_id,
            if_index: u32::from(path_id),
            local_ip: [0u8; 16],
            mtu: DEFAULT_INNER_MTU,
            label: format!("path-{path_id}"),
            capacity_bps,
            initial_bps: capacity_bps,
            base_rtt_us,
            backup: false,
        }
    }

    /// Set link identity advertised in `PATH_HELLO`.
    pub fn with_link(
        mut self,
        if_index: u32,
        local_ip: [u8; 16],
        mtu: u16,
        label: impl Into<String>,
    ) -> Self {
        self.if_index = if_index;
        self.local_ip = local_ip;
        self.mtu = mtu;
        self.label = label.into();
        self
    }

    /// Start below the highest speed and grow with use.
    pub fn starting_at(mut self, initial_bps: u64) -> Self {
        self.initial_bps = initial_bps;
        self
    }

    /// Mark this path as a backup path.
    pub fn as_backup(mut self, backup: bool) -> Self {
        self.backup = backup;
        self
    }

    pub(crate) fn validate(&self) -> Result<(), EngineError> {
        if usize::from(self.path_id) >= MAX_PATHS {
            return Err(EngineError::InvalidConfig(format!(
                "path_id {} is outside 0..{}",
                self.path_id, MAX_PATHS
            )));
        }
        if self.mtu < MIN_INNER_MTU {
            return Err(EngineError::InvalidConfig(format!(
                "path {} MTU {} is below minimum {}",
                self.path_id, self.mtu, MIN_INNER_MTU
            )));
        }
        if self.label.len() > MAX_LABEL_LEN {
            return Err(EngineError::InvalidConfig(format!(
                "path {} label exceeds {MAX_LABEL_LEN} UTF-8 bytes",
                self.path_id
            )));
        }
        if self.capacity_bps == 0 || self.initial_bps == 0 {
            return Err(EngineError::InvalidConfig(format!(
                "path {} capacity must be non-zero",
                self.path_id
            )));
        }
        if self.base_rtt_us == 0 {
            return Err(EngineError::InvalidConfig(format!(
                "path {} base RTT must be non-zero",
                self.path_id
            )));
        }
        Ok(())
    }
}

/// Client engine configuration.
#[derive(Debug, Clone)]
pub struct ClientConfig {
    /// Client static private key, pinned server key and required PSK.
    pub initiator: InitiatorConfig,
    /// Diagnostic device label sent in the handshake (max 64 UTF-8 bytes).
    pub client_label: String,
    /// Capability bits advertised in the handshake.
    pub capabilities: Capabilities,
    /// Configured local paths. Must include path 0 for the handshake.
    pub paths: Vec<ClientPathConfig>,
    /// Scheduler settings applied to outbound data.
    pub scheduler: SchedulerConfig,
    /// Reorder buffer settings applied to inbound data.
    pub reorder: ReorderConfig,
    /// Heartbeat interval in microseconds.
    pub heartbeat_interval_us: u64,
    /// Interval for probing a Dead path in microseconds.
    pub dead_probe_interval_us: u64,
    /// Initial handshake retransmission delay in microseconds.
    pub handshake_retry_initial_us: u64,
    /// Maximum HANDSHAKE_INIT attempts before declaring the handshake failed.
    pub handshake_max_attempts: u32,
    /// Initial reconnect backoff in microseconds.
    pub reconnect_initial_backoff_us: u64,
    /// Maximum reconnect backoff in microseconds.
    pub reconnect_max_backoff_us: u64,
    /// Whether the client reconnects automatically after session loss.
    pub reconnect_enabled: bool,
}

impl ClientConfig {
    /// Create a client configuration with documented defaults.
    pub fn new(
        initiator: InitiatorConfig,
        client_label: impl Into<String>,
        paths: Vec<ClientPathConfig>,
    ) -> Self {
        Self {
            initiator,
            client_label: client_label.into(),
            capabilities: Capabilities::V1_CLIENT,
            paths,
            scheduler: SchedulerConfig::default(),
            reorder: ReorderConfig::default(),
            heartbeat_interval_us: DEFAULT_HEARTBEAT_INTERVAL_US,
            dead_probe_interval_us: DEFAULT_DEAD_PROBE_INTERVAL_US,
            handshake_retry_initial_us: DEFAULT_HANDSHAKE_RETRY_INITIAL_US,
            handshake_max_attempts: DEFAULT_HANDSHAKE_MAX_ATTEMPTS,
            reconnect_initial_backoff_us: DEFAULT_RECONNECT_INITIAL_BACKOFF_US,
            reconnect_max_backoff_us: DEFAULT_RECONNECT_MAX_BACKOFF_US,
            reconnect_enabled: true,
        }
    }

    pub(crate) fn validate(&self) -> Result<(), EngineError> {
        if !self.capabilities.contains(Capabilities::PATH_VALIDATION) {
            return Err(EngineError::InvalidConfig(
                "client capabilities must include PATH_VALIDATION".to_owned(),
            ));
        }
        if self.client_label.len() > MAX_LABEL_LEN {
            return Err(EngineError::InvalidConfig(format!(
                "client_label exceeds {MAX_LABEL_LEN} UTF-8 bytes"
            )));
        }
        self.scheduler.validate()?;
        self.reorder.validate()?;
        if self.paths.is_empty() {
            return Err(EngineError::InvalidConfig(
                "client requires at least one configured path".to_owned(),
            ));
        }
        if self.heartbeat_interval_us == 0 {
            return Err(EngineError::InvalidConfig(
                "heartbeat_interval_us must be non-zero".to_owned(),
            ));
        }
        if self.dead_probe_interval_us == 0 {
            return Err(EngineError::InvalidConfig(
                "dead_probe_interval_us must be non-zero".to_owned(),
            ));
        }
        if self.handshake_retry_initial_us == 0 {
            return Err(EngineError::InvalidConfig(
                "handshake_retry_initial_us must be non-zero".to_owned(),
            ));
        }
        if self.handshake_max_attempts == 0 {
            return Err(EngineError::InvalidConfig(
                "handshake_max_attempts must be non-zero".to_owned(),
            ));
        }
        if self.reconnect_enabled
            && (self.reconnect_initial_backoff_us == 0
                || self.reconnect_max_backoff_us < self.reconnect_initial_backoff_us)
        {
            return Err(EngineError::InvalidConfig(
                "reconnect backoff range is invalid".to_owned(),
            ));
        }
        let mut seen = [false; MAX_PATHS];
        for path in &self.paths {
            path.validate()?;
            if seen[usize::from(path.path_id)] {
                return Err(EngineError::InvalidConfig(format!(
                    "duplicate path id {}",
                    path.path_id
                )));
            }
            seen[usize::from(path.path_id)] = true;
        }
        if !seen[0] {
            return Err(EngineError::InvalidConfig(
                "client paths must include path 0 for the handshake".to_owned(),
            ));
        }
        Ok(())
    }
}

/// Server aggregation engine configuration.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    /// Server static private key, client allowlist and required PSK.
    pub responder: ResponderConfig,
    /// Inner IPv4 address of every allowlisted client.
    pub addressing: InnerAddressing,
    /// Diagnostic server label sent in the handshake (max 64 UTF-8 bytes).
    pub server_label: String,
    /// Capability bits advertised in the handshake.
    pub capabilities: Capabilities,
    /// Server-accepted inner MTU.
    pub accepted_mtu: u16,
    /// Maximum concurrent sessions (configurable server cap).
    pub max_sessions: usize,
    /// Maximum paths accepted per session (bounded by v1 wire `MAX_PATHS`).
    pub max_paths: usize,
    /// Scheduler settings applied to outbound return data.
    pub scheduler: SchedulerConfig,
    /// Reorder buffer settings applied to inbound client data.
    pub reorder: ReorderConfig,
    /// Heartbeat interval in microseconds.
    pub heartbeat_interval_us: u64,
    /// Interval for probing a Dead path in microseconds.
    pub dead_probe_interval_us: u64,
    /// Idle session timeout in microseconds.
    pub idle_timeout_us: u64,
    /// Handshake attempts allowed per source IP per second.
    pub handshake_rate_per_ip_per_sec: u32,
    /// Handshake attempts allowed globally per second.
    pub handshake_rate_global_per_sec: u32,
    /// Speed assumed for a new server path (bits per second).
    pub default_path_capacity_bps: u64,
    /// Upper limit for the measured speed of server paths (bits per second).
    pub max_path_capacity_bps: u64,
    /// Initial scheduler base RTT for server paths (microseconds).
    pub default_path_rtt_us: u64,
}

impl ServerConfig {
    /// Create a server configuration with documented defaults.
    pub fn new(
        responder: ResponderConfig,
        addressing: InnerAddressing,
        server_label: impl Into<String>,
    ) -> Self {
        Self {
            responder,
            addressing,
            server_label: server_label.into(),
            capabilities: Capabilities::V1_CLIENT,
            accepted_mtu: DEFAULT_INNER_MTU,
            max_sessions: DEFAULT_MAX_SESSIONS,
            max_paths: MAX_PATHS,
            scheduler: SchedulerConfig::default(),
            reorder: ReorderConfig::default(),
            heartbeat_interval_us: DEFAULT_HEARTBEAT_INTERVAL_US,
            dead_probe_interval_us: DEFAULT_DEAD_PROBE_INTERVAL_US,
            idle_timeout_us: DEFAULT_IDLE_TIMEOUT_US,
            handshake_rate_per_ip_per_sec: DEFAULT_HANDSHAKE_RATE_PER_IP_PER_SEC,
            handshake_rate_global_per_sec: DEFAULT_HANDSHAKE_RATE_GLOBAL_PER_SEC,
            default_path_capacity_bps: DEFAULT_SERVER_PATH_CAPACITY_BPS,
            max_path_capacity_bps: DEFAULT_SERVER_PATH_MAX_CAPACITY_BPS,
            default_path_rtt_us: DEFAULT_SERVER_PATH_RTT_US,
        }
    }

    pub(crate) fn validate(&self) -> Result<(), EngineError> {
        if !self.capabilities.contains(Capabilities::PATH_VALIDATION) {
            return Err(EngineError::InvalidConfig(
                "server capabilities must include PATH_VALIDATION".to_owned(),
            ));
        }
        self.addressing.validate(&self.responder.allowed_clients)?;
        if self.server_label.len() > MAX_LABEL_LEN {
            return Err(EngineError::InvalidConfig(format!(
                "server_label exceeds {MAX_LABEL_LEN} UTF-8 bytes"
            )));
        }
        if self.accepted_mtu < MIN_INNER_MTU {
            return Err(EngineError::InvalidConfig(format!(
                "accepted_mtu {} is below minimum {}",
                self.accepted_mtu, MIN_INNER_MTU
            )));
        }
        if self.max_sessions == 0 {
            return Err(EngineError::InvalidConfig(
                "max_sessions must be non-zero".to_owned(),
            ));
        }
        if self.max_paths == 0 || self.max_paths > MAX_PATHS {
            return Err(EngineError::InvalidConfig(format!(
                "max_paths must be in 1..={MAX_PATHS}"
            )));
        }
        self.scheduler.validate()?;
        self.reorder.validate()?;
        if self.heartbeat_interval_us == 0 {
            return Err(EngineError::InvalidConfig(
                "heartbeat_interval_us must be non-zero".to_owned(),
            ));
        }
        if self.dead_probe_interval_us == 0 {
            return Err(EngineError::InvalidConfig(
                "dead_probe_interval_us must be non-zero".to_owned(),
            ));
        }
        if self.idle_timeout_us == 0 {
            return Err(EngineError::InvalidConfig(
                "idle_timeout_us must be non-zero".to_owned(),
            ));
        }
        if self.handshake_rate_per_ip_per_sec == 0 || self.handshake_rate_global_per_sec == 0 {
            return Err(EngineError::InvalidConfig(
                "handshake rate limits must be non-zero".to_owned(),
            ));
        }
        if self.default_path_capacity_bps == 0
            || self.max_path_capacity_bps == 0
            || self.default_path_rtt_us == 0
        {
            return Err(EngineError::InvalidConfig(
                "default server path capacity/RTT must be non-zero".to_owned(),
            ));
        }
        Ok(())
    }
}
