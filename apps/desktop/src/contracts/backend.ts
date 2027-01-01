/**
 * Typed MultiLink UI <-> Backend Contract
 *
 * Authoritative specification: docs/UI_BACKEND_CONTRACT.md
 * Mirrors Rust types in:
 * - crates/multilink-core/src/model.rs
 * - crates/multilink-proto/src/scheduler.rs, reorder.rs, transport.rs
 * - crates/multilink-sim/src/report.rs
 */

export type EvidenceSource = "demo" | "simulated" | "local" | "field" | "unavailable";

export type AdapterClass =
  | "wifi"
  | "ethernet"
  | "usb_tether"
  | "bluetooth"
  | "virtual"
  | "loopback"
  | "tunnel"
  | "other";

export type InterfaceStatus = "up" | "down" | "dormant" | "testing" | "unknown";

export interface Evidence {
  kind: string;
  detail: string;
}

export interface Classification {
  class: AdapterClass;
  confidence: string;
  evidence: Evidence[];
}

export interface IpAddressInfo {
  address: string;
  prefix_length: number;
}

export interface AdapterCounters {
  rx_bytes: number | null;
  tx_bytes: number | null;
  rx_unicast_packets: number | null;
  tx_unicast_packets: number | null;
}

export interface AdapterInfo {
  name: string;
  description: string;
  if_index: number;
  ipv6_if_index: number | null;
  luid: string;
  mac: string | null;
  status: InterfaceStatus;
  adapter_type: string;
  classification: Classification;
  ipv4_addresses: IpAddressInfo[];
  ipv6_addresses: IpAddressInfo[];
  gateways: string[];
  dns_servers: string[];
  ipv4_metric: number | null;
  ipv6_metric: number | null;
  mtu: number | null;
  link_speed_bps: number | null;
  receive_link_speed_bps: number | null;
  transmit_link_speed_bps: number | null;
  counters: AdapterCounters;
  notes: string[];
}

export interface RouteInfo {
  address_family: string;
  destination_prefix: string;
  next_hop: string;
  interface_index: number;
  interface_alias: string | null;
  route_metric: number | null;
  interface_metric: number | null;
  protocol: string | null;
}

export interface DefaultRouteInfo {
  address_family: string;
  interface_index: number;
  interface_alias: string | null;
  gateway: string;
  route_metric: number | null;
  interface_metric: number | null;
}

export interface DiscoverySnapshot {
  timestamp_utc: string;
  hostname: string | null;
  os: string;
  adapters: AdapterInfo[];
  routes: RouteInfo[];
  default_routes: DefaultRouteInfo[];
  warnings: string[];
}

export type DoctorStatus = "ok" | "warn" | "fail";

export interface DoctorCheck {
  id: string;
  status: DoctorStatus;
  summary: string;
  detail: string | null;
  recommendation: string | null;
}

export interface DoctorReport {
  timestamp_utc: string;
  ok: boolean;
  checks: DoctorCheck[];
}

export type AddressFamily = "ipv4" | "ipv6";

export interface ProbeTarget {
  family: AddressFamily;
  address: string;
  port: number;
}

export interface ProbeResult {
  interface_index: number;
  interface_alias: string;
  interface_class: AdapterClass;
  family: AddressFamily;
  target: string;
  socket_option: string;
  success: boolean;
  latency_us: number | null;
  error: string | null;
}

export interface ProbeSummary {
  total: number;
  succeeded: number;
  failed: number;
}

export interface ProbeReport {
  timestamp_utc: string;
  timeout_ms: number;
  targets: ProbeTarget[];
  results: ProbeResult[];
  summary: ProbeSummary;
}

export type SchedulingPolicy = "balanced" | "throughput" | "latency" | "failover" | "redundant";

export type HealthState = "ready" | "degraded" | "suspect" | "dead";

export type BondingPathState = HealthState | "backup" | "standby" | "excluded";

export type ConnectionLifecycleState =
  | "disconnected"
  | "discovering"
  | "handshaking"
  | "connected"
  | "degraded"
  | "reconnecting"
  | "disconnecting"
  | "error"
  | "unavailable";

export const IPC_EVENT_NAMES = {
  SNAPSHOT: "multilink://snapshot",
  LIFECYCLE: "multilink://lifecycle",
  LOG: "multilink://log",
} as const;

export interface LifecycleEvent {
  lifecycle: ConnectionLifecycleState;
  reason: string | null;
  timestamp_utc: string;
  /** Same counter as `FreshnessMeta.sequence`. */
  instance_id?: string | null;
  sequence?: number | null;
}

export interface ReorderStats {
  data_received: number;
  data_delivered: number;
  bytes_delivered: number;
  duplicate_packets: number;
  late_packets: number;
  oversized_dropped: number;
  gaps_skipped: number;
  sequences_skipped: number;
  timeout_skips: number;
  overflow_skips: number;
  controls_recorded: number;
  controls_advanced: number;
  controls_evicted: number;
  peak_buffered_packets: number;
  peak_buffered_bytes: number;
  final_buffered_packets: number;
  final_buffered_bytes: number;
}

export interface TransportStats {
  sent: number;
  received: number;
  codec_errors: number;
  wrong_session: number;
  wrong_outer_type: number;
  replay_duplicates: number;
  replay_too_old: number;
  sequence_out_of_range: number;
  aead_failures: number;
  type_mismatches: number;
  send_exhausted: number;
}

export type ContractErrorCode =
  | "BACKEND_NOT_CONNECTED"
  | "SERVICE_UNAVAILABLE"
  | "NOT_IMPLEMENTED"
  | "PRIVILEGE_REQUIRED"
  | "VALIDATION_ERROR"
  | "DISCOVERY_FAILED"
  | "PROBE_FAILED"
  | "HANDSHAKE_FAILED"
  | "CONFIG_ERROR"
  | "INTERNAL_ERROR";

export interface ContractError {
  code: ContractErrorCode;
  message: string;
  action_hint: string | null;
  retryable: boolean;
}

export interface BackendCapabilities {
  adapter_id: string;
  backend_version: string | null;
  protocol_version: number;
  evidence_source: EvidenceSource;
  max_paths_supported: number | null;
  features: {
    discovery: boolean;
    doctor: boolean;
    probes: boolean;
    tunnel_control: boolean;
    wintun_routing: boolean;
    secret_storage: boolean;
    live_analytics: boolean;
    diagnostic_export: boolean;
    local_preferences?: boolean;
  };
  unavailable_reason: string | null;
}

export interface FreshnessMeta {
  captured_at_utc: string;
  age_ms: number | null;
  stale: boolean;
  note: string | null;
  /** Changes when the backend restarts, so a reset `sequence` is not read as old data. */
  instance_id?: string | null;
  /** Increases with every snapshot and lifecycle event of one backend instance. */
  sequence?: number | null;
}

export interface BondedPathView {
  path_id: number | null;
  adapter_if_index: number;
  adapter_luid: string;
  name: string;
  description: string;
  adapter_class: AdapterClass;
  network_identity: string | null;
  interface_status: InterfaceStatus;
  bonding_state: BondingPathState;
  enabled: boolean;
  backup: boolean;
  priority: number;
  weight_share_pct: number | null;
  download_bps: number | null;
  upload_bps: number | null;
  link_speed_bps: number | null;
  srtt_ms: number | null;
  min_rtt_ms: number | null;
  queue_delay_ms: number | null;
  loss_pct: number | null;
  rx_bytes: number | null;
  tx_bytes: number | null;
  inflight_bytes: number | null;
  inflight_cap_bytes: number | null;
  data_limit_bytes: number | null;
  observed_endpoint: string | null;
  warnings: string[];
  evidence: Evidence[];
}

export interface ServerStatus {
  endpoint: string | null;
  label: string | null;
  status: "unreachable" | "standby" | "handshaking" | "online" | "restarting" | "error" | "unknown";
  rtt_ms: number | null;
  handshake_protocol: string;
  server_key_fingerprint: string | null;
  psk_configured: boolean;
  replay_window_bits: number;
  effective_inner_mtu: number | null;
  configured_inner_mtu: number;
}

export interface AggregateMetrics {
  download_bps: number | null;
  upload_bps: number | null;
  combined_bps: number | null;
  sample_window_ms: number;
  active_paths: number;
  standby_paths: number;
  total_adapters: number;
  total_rx_bytes: number | null;
  total_tx_bytes: number | null;
  protocol_overhead_ppm: number | null;
  wire_overhead_ppm: number | null;
  overhead_note: string | null;
  reorder: ReorderStats | null;
  transport: TransportStats | null;
}

export interface DiagnosticEvent {
  id: string;
  timestamp_utc: string;
  severity: "info" | "warn" | "error";
  component: "discovery" | "handshake" | "scheduler" | "reorder" | "probe" | "ipc" | "system";
  message: string;
  redacted: true;
}

export interface TimeSeriesSample {
  timestamp_utc: string;
  offset_s: number;
  aggregate_download_bps: number | null;
  aggregate_upload_bps: number | null;
  per_path: Record<
    string,
    {
      throughput_bps: number | null;
      latency_ms: number | null;
      loss_pct: number | null;
      state: BondingPathState;
    }
  >;
}

export interface AnalyticsSeries {
  window_seconds: number;
  path_labels: Record<string, { name: string; adapter_class: AdapterClass }>;
  samples: TimeSeriesSample[];
}

export interface DashboardSnapshot {
  evidence_source: EvidenceSource;
  freshness: FreshnessMeta;
  connection: {
    lifecycle: ConnectionLifecycleState;
    bonding_mode: "automatic" | "manual";
    policy: SchedulingPolicy;
    session_id: string | null;
    connected_since_utc: string | null;
    uptime_seconds: number | null;
    reconnect_attempts: number;
    last_error: ContractError | null;
  };
  server: ServerStatus;
  aggregate: AggregateMetrics;
  paths: BondedPathView[];
  discovery: DiscoverySnapshot | null;
  doctor: DoctorReport | null;
  probes: ProbeReport | null;
  analytics: AnalyticsSeries;
  events: DiagnosticEvent[];
}

export interface ConnectDryRunPlan {
  /** Single-use ID that `ml_connect` must return, so only a reviewed plan can run. */
  plan_id: string;
  requires_elevation: boolean;
  simulated_only: boolean;
  selected_paths: Array<{
    name: string;
    if_index: number;
    adapter_class: AdapterClass;
    priority: number;
    backup: boolean;
  }>;
  planned_actions: Array<{
    category: "session" | "wintun" | "route" | "dns" | "ipv6" | "firewall";
    description: string;
    reversible: boolean;
  }>;
  warnings: string[];
  rollback_summary: string;
}

export interface PathPreference {
  enabled: boolean;
  priority: number;
  backup: boolean;
  data_limit_gb: number | null;
}

export interface AppSettings {
  /** True when backend/daemon config is absent over pipe and only UI `preferences` persist locally. */
  local_preferences_only?: boolean;
  backend_config_reason?: string | null;
  bonding_mode: "automatic" | "manual" | null;
  policy: SchedulingPolicy | null;
  redundant_copies: number | null;
  reorder_timeout_ms: number | null;
  configured_inner_mtu: number | null;
  fallback_inner_mtu: number | null;
  ipv6_policy: "block_v1" | "allow_with_warning" | null;
  server: {
    host: string | null;
    port: number | null;
    server_public_key: string | null;
    psk_configured: boolean | null;
  };
  adapter_overrides: Record<string, AdapterClass>;
  path_preferences: Record<string, PathPreference>;
  preferences: {
    theme: "dark" | "light" | "system";
    refresh_interval_ms: number;
    minimize_to_tray: boolean;
    auto_refresh_discovery: boolean;
  };
}

/**
 * Changed settings only. Omitted fields keep their stored value, so a save cannot undo a
 * change made elsewhere. `null` removes one adapter override.
 */
export interface AppSettingsPatch
  extends Partial<
    Pick<
      AppSettings,
      | "bonding_mode"
      | "policy"
      | "redundant_copies"
      | "reorder_timeout_ms"
      | "configured_inner_mtu"
      | "fallback_inner_mtu"
      | "ipv6_policy"
    >
  > {
  server?: Partial<Omit<AppSettings["server"], "psk_configured">>;
  preferences?: Partial<AppSettings["preferences"]>;
  adapter_overrides?: Record<string, AdapterClass | null>;
}

export interface DiagnosticBundlePreview {
  filename: string;
  redacted_fields: string[];
  json_preview: string;
}

export interface ProbeRequest {
  interface?: string;
  timeout_ms?: number;
  ipv4_target?: string;
  ipv6_target?: string;
}

export interface PathPreferencePatch {
  selector: string;
  enabled?: boolean;
  priority?: number;
  backup?: boolean;
  data_limit_gb?: number | null;
}
