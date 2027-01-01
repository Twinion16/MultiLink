//! Serializable response DTOs matching `docs/UI_BACKEND_CONTRACT.md` and
//! `apps/desktop/src/contracts/backend.ts`.

use std::collections::BTreeMap;

use serde::Serialize;

#[cfg(windows)]
pub use multilink_core::{
    AdapterClass, DiscoverySnapshot, DoctorReport, Evidence, InterfaceStatus, ProbeReport,
};

#[cfg(not(windows))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AdapterClass {
    Wifi,
    Ethernet,
    UsbTether,
    Bluetooth,
    Virtual,
    Loopback,
    Tunnel,
    Other,
}

#[cfg(not(windows))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InterfaceStatus {
    Up,
    Down,
    Dormant,
    Testing,
    Unknown,
}

#[cfg(not(windows))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Evidence {
    pub kind: String,
    pub detail: String,
}

#[cfg(not(windows))]
pub type DiscoverySnapshot = serde_json::Value;
#[cfg(not(windows))]
pub type DoctorReport = serde_json::Value;
#[cfg(not(windows))]
pub type ProbeReport = serde_json::Value;

/// Mirrors `ContractError` in `docs/UI_BACKEND_CONTRACT.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ContractError {
    pub code: &'static str,
    pub message: String,
    pub action_hint: Option<String>,
    pub retryable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackendFeatureFlags {
    pub discovery: bool,
    pub doctor: bool,
    pub probes: bool,
    pub tunnel_control: bool,
    pub wintun_routing: bool,
    pub secret_storage: bool,
    pub live_analytics: bool,
    pub diagnostic_export: bool,
    pub local_preferences: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackendCapabilities {
    pub adapter_id: &'static str,
    pub backend_version: Option<&'static str>,
    pub protocol_version: u8,
    pub evidence_source: &'static str,
    pub max_paths_supported: Option<u8>,
    pub features: BackendFeatureFlags,
    pub unavailable_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FreshnessMeta {
    pub captured_at_utc: String,
    pub age_ms: Option<u64>,
    pub stale: bool,
    pub note: Option<String>,
    pub instance_id: Option<String>,
    pub sequence: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConnectionState {
    pub lifecycle: &'static str,
    pub bonding_mode: &'static str,
    pub policy: &'static str,
    pub session_id: Option<String>,
    pub connected_since_utc: Option<String>,
    pub uptime_seconds: Option<u64>,
    pub reconnect_attempts: u32,
    pub last_error: Option<ContractError>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ServerStatus {
    pub endpoint: Option<String>,
    pub label: Option<String>,
    pub status: &'static str,
    pub rtt_ms: Option<f64>,
    pub handshake_protocol: &'static str,
    pub server_key_fingerprint: Option<String>,
    pub psk_configured: bool,
    pub replay_window_bits: u32,
    pub effective_inner_mtu: Option<u16>,
    pub configured_inner_mtu: u16,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AggregateMetrics {
    pub download_bps: Option<u64>,
    pub upload_bps: Option<u64>,
    pub combined_bps: Option<u64>,
    pub sample_window_ms: u32,
    pub active_paths: usize,
    pub standby_paths: usize,
    pub total_adapters: usize,
    pub total_rx_bytes: Option<u64>,
    pub total_tx_bytes: Option<u64>,
    pub protocol_overhead_ppm: Option<u32>,
    pub wire_overhead_ppm: Option<u32>,
    pub overhead_note: Option<String>,
    pub reorder: Option<serde_json::Value>,
    pub transport: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BondedPathView {
    pub path_id: Option<u8>,
    pub adapter_if_index: u32,
    pub adapter_luid: String,
    pub name: String,
    pub description: String,
    pub adapter_class: AdapterClass,
    pub network_identity: Option<String>,
    pub interface_status: InterfaceStatus,
    pub bonding_state: &'static str,
    pub enabled: bool,
    pub backup: bool,
    pub priority: usize,
    pub weight_share_pct: Option<f64>,
    pub download_bps: Option<u64>,
    pub upload_bps: Option<u64>,
    pub link_speed_bps: Option<u64>,
    pub srtt_ms: Option<f64>,
    pub min_rtt_ms: Option<f64>,
    pub queue_delay_ms: Option<f64>,
    pub loss_pct: Option<f64>,
    pub rx_bytes: Option<u64>,
    pub tx_bytes: Option<u64>,
    pub inflight_bytes: Option<u64>,
    pub inflight_cap_bytes: Option<u64>,
    pub data_limit_bytes: Option<u64>,
    pub observed_endpoint: Option<String>,
    pub warnings: Vec<String>,
    pub evidence: Vec<Evidence>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiagnosticEvent {
    pub id: String,
    pub timestamp_utc: String,
    pub severity: &'static str,
    pub component: &'static str,
    pub message: String,
    pub redacted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PathLabel {
    pub name: String,
    pub adapter_class: AdapterClass,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AnalyticsPathSample {
    pub throughput_bps: Option<u64>,
    pub latency_ms: Option<f64>,
    pub loss_pct: Option<f64>,
    pub state: &'static str,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AnalyticsSample {
    pub timestamp_utc: String,
    pub offset_s: i64,
    pub aggregate_download_bps: Option<u64>,
    pub aggregate_upload_bps: Option<u64>,
    pub per_path: BTreeMap<String, AnalyticsPathSample>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AnalyticsSeries {
    pub window_seconds: u32,
    pub path_labels: BTreeMap<String, PathLabel>,
    pub samples: Vec<AnalyticsSample>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DashboardSnapshot {
    pub evidence_source: &'static str,
    pub freshness: FreshnessMeta,
    pub connection: ConnectionState,
    pub server: ServerStatus,
    pub aggregate: AggregateMetrics,
    pub paths: Vec<BondedPathView>,
    pub discovery: Option<DiscoverySnapshot>,
    pub doctor: Option<DoctorReport>,
    pub probes: Option<ProbeReport>,
    pub analytics: AnalyticsSeries,
    pub events: Vec<DiagnosticEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SelectedPath {
    pub name: String,
    pub if_index: u32,
    pub adapter_class: AdapterClass,
    pub priority: usize,
    pub backup: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlannedAction {
    pub category: &'static str,
    pub description: String,
    pub reversible: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConnectDryRunPlan {
    pub plan_id: String,
    pub requires_elevation: bool,
    pub simulated_only: bool,
    pub selected_paths: Vec<SelectedPath>,
    pub planned_actions: Vec<PlannedAction>,
    pub warnings: Vec<String>,
    pub rollback_summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LifecycleEvent {
    pub lifecycle: &'static str,
    pub reason: Option<String>,
    pub timestamp_utc: String,
    pub instance_id: Option<String>,
    pub sequence: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppServerSettingsView {
    pub host: Option<String>,
    pub port: Option<u16>,
    pub server_public_key: Option<String>,
    pub psk_configured: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesktopPreferences {
    pub theme: crate::ipc::Theme,
    pub refresh_interval_ms: u32,
    pub minimize_to_tray: bool,
    pub auto_refresh_discovery: bool,
}

impl Default for DesktopPreferences {
    fn default() -> Self {
        Self {
            theme: crate::ipc::Theme::Dark,
            refresh_interval_ms: 1000,
            minimize_to_tray: false,
            auto_refresh_discovery: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppSettingsView {
    pub local_preferences_only: bool,
    pub backend_config_reason: Option<String>,
    pub bonding_mode: Option<&'static str>,
    pub policy: Option<&'static str>,
    pub redundant_copies: Option<u8>,
    pub reorder_timeout_ms: Option<u16>,
    pub configured_inner_mtu: Option<u16>,
    pub fallback_inner_mtu: Option<u16>,
    pub ipv6_policy: Option<&'static str>,
    pub server: AppServerSettingsView,
    pub adapter_overrides: BTreeMap<String, AdapterClass>,
    pub path_preferences: BTreeMap<String, serde_json::Value>,
    pub preferences: DesktopPreferences,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiagnosticBundlePreview {
    pub filename: String,
    pub redacted_fields: Vec<String>,
    pub json_preview: String,
}
