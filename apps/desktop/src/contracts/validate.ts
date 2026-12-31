import type {
  AdapterClass,
  AnalyticsSeries,
  AppSettings,
  BackendCapabilities,
  BondedPathView,
  BondingPathState,
  ConnectDryRunPlan,
  ConnectionLifecycleState,
  ContractError,
  DashboardSnapshot,
  DiagnosticBundlePreview,
  DiagnosticEvent,
  LifecycleEvent,
  PathPreference,
  SchedulingPolicy,
  TimeSeriesSample,
} from "./backend";

/** Throws an Error naming the first field that breaks the contract. */
type Check = (value: unknown, path: string) => void;

/** Lists every field of T, so adding a field to the contract without a check fails to compile. */
type Shape<T> = { [K in keyof Required<T>]: Check };

function fail(path: string, expected: string, value: unknown): never {
  const actual = value === undefined ? "missing" : value === null ? "null" : typeof value;
  throw new Error(`${path || "value"} must be ${expected} (got ${actual})`);
}

const str: Check = (v, p) => {
  if (typeof v !== "string") fail(p, "text", v);
};
const num: Check = (v, p) => {
  if (typeof v !== "number" || !Number.isFinite(v)) fail(p, "a number", v);
};
const bool: Check = (v, p) => {
  if (typeof v !== "boolean") fail(p, "true or false", v);
};
const time: Check = (v, p) => {
  if (typeof v !== "string" || Number.isNaN(Date.parse(v))) fail(p, "a UTC time", v);
};
const nullable =
  (check: Check): Check =>
  (v, p) => {
    if (v !== null) check(v, p);
  };
const optional =
  (check: Check): Check =>
  (v, p) => {
    if (v !== undefined && v !== null) check(v, p);
  };
const oneOf =
  <T extends string>(values: Record<T, true>): Check =>
  (v, p) => {
    if (typeof v !== "string" || !Object.hasOwn(values, v)) {
      fail(p, `one of ${Object.keys(values).join(", ")}`, v);
    }
  };
const list =
  (check: Check): Check =>
  (v, p) => {
    if (!Array.isArray(v)) fail(p, "a list", v);
    v.forEach((item, index) => check(item, `${p}[${index}]`));
  };
const isObject = (v: unknown): v is Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v);
const map =
  (check: Check): Check =>
  (v, p) => {
    if (!isObject(v)) fail(p, "an object", v);
    for (const [key, item] of Object.entries(v)) check(item, `${p}.${key}`);
  };
const object =
  <T>(shape: Shape<T>): Check =>
  (v, p) => {
    if (!isObject(v)) fail(p, "an object", v);
    for (const key of Object.keys(shape) as Array<keyof Shape<T> & string>) {
      shape[key](v[key], p ? `${p}.${key}` : key);
    }
  };

const adapterClass = oneOf<AdapterClass>({
  wifi: true,
  ethernet: true,
  usb_tether: true,
  bluetooth: true,
  virtual: true,
  loopback: true,
  tunnel: true,
  other: true,
});
const pathState = oneOf<BondingPathState>({
  ready: true,
  degraded: true,
  suspect: true,
  dead: true,
  backup: true,
  standby: true,
  excluded: true,
});
const lifecycle = oneOf<ConnectionLifecycleState>({
  disconnected: true,
  discovering: true,
  handshaking: true,
  connected: true,
  degraded: true,
  reconnecting: true,
  disconnecting: true,
  error: true,
  unavailable: true,
});
const policy = oneOf<SchedulingPolicy>({
  balanced: true,
  throughput: true,
  latency: true,
  failover: true,
  redundant: true,
});
const bondingMode = oneOf<"automatic" | "manual">({ automatic: true, manual: true });
const evidenceSource = oneOf<DashboardSnapshot["evidence_source"]>({
  demo: true,
  simulated: true,
  local: true,
  field: true,
  unavailable: true,
});
const contractError = object<ContractError>({
  code: str,
  message: str,
  action_hint: nullable(str),
  retryable: bool,
});
const evidenceList = list(object<{ kind: string; detail: string }>({ kind: str, detail: str }));

const path = object<BondedPathView>({
  path_id: nullable(num),
  adapter_if_index: num,
  adapter_luid: str,
  name: str,
  description: str,
  adapter_class: adapterClass,
  network_identity: nullable(str),
  interface_status: oneOf<BondedPathView["interface_status"]>({
    up: true,
    down: true,
    dormant: true,
    testing: true,
    unknown: true,
  }),
  bonding_state: pathState,
  enabled: bool,
  backup: bool,
  priority: num,
  weight_share_pct: nullable(num),
  download_bps: nullable(num),
  upload_bps: nullable(num),
  link_speed_bps: nullable(num),
  srtt_ms: nullable(num),
  min_rtt_ms: nullable(num),
  queue_delay_ms: nullable(num),
  loss_pct: nullable(num),
  rx_bytes: nullable(num),
  tx_bytes: nullable(num),
  inflight_bytes: nullable(num),
  inflight_cap_bytes: nullable(num),
  data_limit_bytes: nullable(num),
  observed_endpoint: nullable(str),
  warnings: list(str),
  evidence: evidenceList,
});

const event = object<DiagnosticEvent>({
  id: str,
  timestamp_utc: time,
  severity: oneOf<DiagnosticEvent["severity"]>({ info: true, warn: true, error: true }),
  component: str,
  message: str,
  redacted: bool,
});

const sample = object<TimeSeriesSample>({
  timestamp_utc: time,
  offset_s: num,
  aggregate_download_bps: nullable(num),
  aggregate_upload_bps: nullable(num),
  per_path: map(
    object<TimeSeriesSample["per_path"][string]>({
      throughput_bps: nullable(num),
      latency_ms: nullable(num),
      loss_pct: nullable(num),
      state: pathState,
    }),
  ),
});

/** Reports are only checked for the lists the screens iterate over. */
const report = (...lists: string[]): Check =>
  nullable((v, p) => {
    if (!isObject(v)) fail(p, "an object", v);
    for (const key of lists) list(() => {})(v[key], `${p}.${key}`);
  });

const snapshot = object<DashboardSnapshot>({
  evidence_source: evidenceSource,
  freshness: object<DashboardSnapshot["freshness"]>({
    captured_at_utc: time,
    age_ms: nullable(num),
    stale: bool,
    note: nullable(str),
    instance_id: optional(str),
    sequence: optional(num),
  }),
  connection: object<DashboardSnapshot["connection"]>({
    lifecycle,
    bonding_mode: bondingMode,
    policy,
    session_id: nullable(str),
    connected_since_utc: nullable(time),
    uptime_seconds: nullable(num),
    reconnect_attempts: num,
    last_error: nullable(contractError),
  }),
  server: object<DashboardSnapshot["server"]>({
    endpoint: nullable(str),
    label: nullable(str),
    status: oneOf<DashboardSnapshot["server"]["status"]>({
      unreachable: true,
      standby: true,
      handshaking: true,
      online: true,
      restarting: true,
      error: true,
      unknown: true,
    }),
    rtt_ms: nullable(num),
    handshake_protocol: str,
    server_key_fingerprint: nullable(str),
    psk_configured: bool,
    replay_window_bits: num,
    effective_inner_mtu: nullable(num),
    configured_inner_mtu: num,
  }),
  aggregate: object<DashboardSnapshot["aggregate"]>({
    download_bps: nullable(num),
    upload_bps: nullable(num),
    combined_bps: nullable(num),
    sample_window_ms: num,
    active_paths: num,
    standby_paths: num,
    total_adapters: num,
    total_rx_bytes: nullable(num),
    total_tx_bytes: nullable(num),
    protocol_overhead_ppm: nullable(num),
    wire_overhead_ppm: nullable(num),
    overhead_note: nullable(str),
    reorder: nullable(map(num)),
    transport: nullable(map(num)),
  }),
  paths: list(path),
  discovery: report("adapters", "routes", "default_routes", "warnings"),
  doctor: report("checks"),
  probes: report("targets", "results"),
  analytics: object<AnalyticsSeries>({
    window_seconds: num,
    path_labels: map(
      object<AnalyticsSeries["path_labels"][string]>({ name: str, adapter_class: adapterClass }),
    ),
    samples: list(sample),
  }),
  events: list(event),
});

const capabilities = object<BackendCapabilities>({
  adapter_id: str,
  backend_version: nullable(str),
  protocol_version: num,
  evidence_source: evidenceSource,
  max_paths_supported: nullable(num),
  features: object<BackendCapabilities["features"]>({
    discovery: bool,
    doctor: bool,
    probes: bool,
    tunnel_control: bool,
    wintun_routing: bool,
    secret_storage: bool,
    live_analytics: bool,
    diagnostic_export: bool,
    local_preferences: optional(bool),
  }),
  unavailable_reason: nullable(str),
});

const settings = object<AppSettings>({
  local_preferences_only: optional(bool),
  backend_config_reason: optional(nullable(str)),
  bonding_mode: nullable(bondingMode),
  policy: nullable(policy),
  redundant_copies: nullable(num),
  reorder_timeout_ms: nullable(num),
  configured_inner_mtu: nullable(num),
  fallback_inner_mtu: nullable(num),
  ipv6_policy: nullable(
    oneOf<NonNullable<AppSettings["ipv6_policy"]>>({ block_v1: true, allow_with_warning: true }),
  ),
  server: object<AppSettings["server"]>({
    host: nullable(str),
    port: nullable(num),
    server_public_key: nullable(str),
    psk_configured: nullable(bool),
  }),
  adapter_overrides: map(adapterClass),
  path_preferences: map(
    object<PathPreference>({
      enabled: bool,
      priority: num,
      backup: bool,
      data_limit_gb: nullable(num),
    }),
  ),
  preferences: object<AppSettings["preferences"]>({
    theme: oneOf<AppSettings["preferences"]["theme"]>({ dark: true, light: true, system: true }),
    refresh_interval_ms: num,
    minimize_to_tray: bool,
    auto_refresh_discovery: bool,
  }),
});

const plan = object<ConnectDryRunPlan>({
  plan_id: (v, p) => {
    if (typeof v !== "string" || v === "") fail(p, "a plan ID", v);
  },
  requires_elevation: bool,
  simulated_only: bool,
  selected_paths: list(
    object<ConnectDryRunPlan["selected_paths"][number]>({
      name: str,
      if_index: num,
      adapter_class: adapterClass,
      priority: num,
      backup: bool,
    }),
  ),
  planned_actions: list(
    object<ConnectDryRunPlan["planned_actions"][number]>({
      category: str,
      description: str,
      reversible: bool,
    }),
  ),
  warnings: list(str),
  rollback_summary: str,
});

const lifecycleEvent = object<LifecycleEvent>({
  lifecycle,
  reason: nullable(str),
  timestamp_utc: time,
  instance_id: optional(str),
  sequence: optional(num),
});

const parser =
  <T>(check: Check) =>
  (value: unknown): T => {
    check(value, "");
    return value as T;
  };

const diagnosticPreview = object<DiagnosticBundlePreview>({
  filename: str,
  redacted_fields: list(str),
  json_preview: str,
});

export const parseSnapshot = parser<DashboardSnapshot>(snapshot);
export const parseCapabilities = parser<BackendCapabilities>(capabilities);
export const parseSettings = parser<AppSettings>(settings);
export const parseConnectPlan = parser<ConnectDryRunPlan>(plan);
export const parseLifecycleEvent = parser<LifecycleEvent>(lifecycleEvent);
export const parseDiagnosticEvent = parser<DiagnosticEvent>(event);
export const parseDiagnosticBundlePreview = parser<DiagnosticBundlePreview>(diagnosticPreview);
