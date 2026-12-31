# MultiLink UI ↔ Backend Contract

- **Status:** Draft v1 (Antigravity-owned frontend contract)
- **Owner:** Antigravity (`docs/UI_BACKEND_CONTRACT.md`, `apps/desktop/**`)
- **Backend counterpart:** OpenCode (`crates/**`, `multilinkd` service / Tauri Rust host bridge)
- **Branch:** `agent/antigravity-ui` (`C:\Users\Laptop\Projects\MultiLink-UI`)
- **Last updated:** 2026-12-29

---

## 1. Purpose and Ownership Boundaries

This document defines the typed data contract, Tauri 2 IPC commands/events, truthfulness rules, and integration instructions shared between the MultiLink desktop application (`apps/desktop`) and the Rust backend (`crates/multilink-core`, `crates/multilink-proto`, future `multilink-client` / `multilinkd`).

- **Antigravity owns:** `apps/desktop/**`, `docs/UI_BACKEND_CONTRACT.md`, UI-specific tests and desktop UX docs.
- **OpenCode owns:** `crates/**`, root `Cargo.toml`, root `Cargo.lock`, Rust protocol/networking/service/IPC implementations, and backend CI/license policy.
- **Coordination rule:** Neither agent modifies the other agent's files. Any change to field names, units, command signatures, or semantics must be agreed through updates to this contract.

---

## 2. Core Truthfulness & Safety Invariants

Every implementation of this contract MUST obey these invariants:

1. **No fake live metrics:** Simulated, demo, cached, or stale metrics MUST never be labeled as live real-world measurements. Every snapshot carries:
   - `evidence_source`: `'demo' | 'simulated' | 'local' | 'field' | 'unavailable'`
   - `freshness`: `{ captured_at_utc, age_ms, stale, stale_reason }`
2. **Explicit nullability over fabricated zeros:** When a metric is unmeasured or unsupported by the active backend (e.g., upload speed before session start, link speed missing from Win32 `GetIfEntry2`), the backend MUST emit `null`, never `0`.
3. **Dynamic path set:** `adapters`, `paths`, and `analytics.series` MUST NOT impose hardcoded 2- or 3-path caps. Protocol v1 `MAX_PATHS = 8` is surfaced dynamically via `capabilities.max_paths_supported` (`number | null`), so UI rendering scales automatically as protocol limits evolve.
4. **Honest lifecycle & unavailable features:** Operations without a live backend (e.g., writing DPAPI secrets or creating Wintun routes before M4/G3) MUST either return `error.code = "NOT_IMPLEMENTED"` / `"BACKEND_NOT_CONNECTED"` or advertise `capabilities.<feature> = false` so the UI disables or marks them explicitly unavailable.
5. **Privileged operation dry-run:** Connect/disconnect operations that alter Wintun adapters, routes, DNS, or IPv6 leak rules MUST support a pre-flight `ml_plan_connect` dry-run summary so the UI can obtain explicit user confirmation (FR-049, FR-064).
6. **Zero secret exposure:** Private keys, PSKs, session AEAD keys, raw PnP serial/instance IDs, and unredacted packet payloads MUST NEVER cross the IPC boundary into UI state, logs, or exported diagnostic bundles. Only public-key fingerprints/prefixes (`key_id`), redacted config flags (`psk_configured: boolean`), and safe evidence labels (`pnp_bus`, `pnp_service`, `pnp_parent_chain`, `manual_override`) may be emitted.

---

## 3. Mirror of Existing Rust Types (`multilink-core` & `multilink-proto`)

The TypeScript interfaces in `apps/desktop/src/contracts/backend.ts` mirror OpenCode's existing `serde` schemas verbatim where possible so M1/M2 structs serialize directly without translation layers:

### 3.1 Adapter & Discovery Types (`crates/multilink-core/src/model.rs`)

- `AdapterClass`: `'wifi' | 'ethernet' | 'usb_tether' | 'bluetooth' | 'virtual' | 'loopback' | 'tunnel' | 'other'`
- `InterfaceStatus`: `'up' | 'down' | 'dormant' | 'testing' | 'unknown'`
- `Evidence`: `{ kind: string; detail: string }` (`kind` includes `pnp_bus`, `pnp_service`, `pnp_parent_chain`, `manual_override`, `if_type`, `description`, `media`, etc.)
- `Classification`: `{ class: AdapterClass; confidence: string; evidence: Evidence[] }`
- `IpAddressInfo`: `{ address: string; prefix_length: number }`
- `AdapterCounters`: `{ rx_bytes: number | null; tx_bytes: number | null; rx_unicast_packets: number | null; tx_unicast_packets: number | null }`
- `AdapterInfo`:
  - `name`, `description`, `if_index`, `ipv6_if_index`, `luid`, `mac`
  - `status`, `adapter_type`, `classification`
  - `ipv4_addresses`, `ipv6_addresses`, `gateways`, `dns_servers`
  - `ipv4_metric`, `ipv6_metric`, `mtu`
  - `link_speed_bps`, `receive_link_speed_bps`, `transmit_link_speed_bps`
  - `counters`, `notes`
- `RouteInfo`, `DefaultRouteInfo`, `DiscoverySnapshot`
- `DoctorStatus`: `'ok' | 'warn' | 'fail'`
- `DoctorCheck`: `{ id, status, summary, detail, recommendation }`
- `DoctorReport`: `{ timestamp_utc, ok, checks }`
- `AddressFamily`: `'ipv4' | 'ipv6'`
- `ProbeTarget`, `ProbeResult`, `ProbeSummary`, `ProbeReport`

### 3.2 Protocol & Path Health Types (`crates/multilink-proto/src/scheduler.rs`, `reorder.rs`, `transport.rs`)

- `SchedulingPolicy`: `'balanced' | 'throughput' | 'latency' | 'failover' | 'redundant'`
- `HealthState`: `'ready' | 'degraded' | 'suspect' | 'dead'` (plus UI state `'standby' | 'excluded'` when an adapter is not enrolled in the active tunnel)
- `ReorderStats`: `{ data_received, data_delivered, bytes_delivered, duplicate_packets, late_packets, oversized_dropped, gaps_skipped, sequences_skipped, timeout_skips, overflow_skips, controls_recorded, controls_advanced, controls_evicted, peak_buffered_packets, peak_buffered_bytes, final_buffered_packets, final_buffered_bytes }`
- `TransportStats`: `{ sent, received, codec_errors, wrong_session, wrong_outer_type, replay_duplicates, replay_too_old, sequence_out_of_range, aead_failures, type_mismatches, send_exhausted }`

---

## 4. Desktop Contract Extensions (`apps/desktop/src/contracts/backend.ts`)

### 4.1 `BackendCapabilities`

Returned by `ml_get_capabilities` on startup so the UI knows accurately what the running backend supports:

```ts
export interface BackendCapabilities {
  adapter_id: string;                 // e.g. "demo-scenarios" | "tauri-ipc-stub" | "multilinkd-ipc"
  backend_version: string | null;     // crate/service version when connected
  protocol_version: number;           // 1
  evidence_source: EvidenceSource;    // 'demo' | 'simulated' | 'local' | 'field' | 'unavailable'
  max_paths_supported: number | null; // e.g. 8 for v1 wire protocol, or null if unknown
  features: {
    discovery: boolean;               // M1 read-only discovery available
    doctor: boolean;                  // M1 doctor checks available
    probes: boolean;                  // M1 interface-bound TCP probes available
    tunnel_control: boolean;          // M3/M4 real connect/disconnect available
    wintun_routing: boolean;          // M4/G3 Wintun + route/DNS changes enabled
    secret_storage: boolean;          // M4 DPAPI secret writes available
    live_analytics: boolean;          // M3+ real telemetry stream available
    diagnostic_export: boolean;       // Redacted bundle export available
  };
  unavailable_reason: string | null;
}
```

### 4.2 `DashboardSnapshot` (Unified Live/Demo State Snapshot)

Returned by `ml_get_snapshot` and optionally pushed via `multilink://snapshot` event:

- `evidence_source`: `'demo' | 'simulated' | 'local' | 'field' | 'unavailable'`
- `freshness`:
  - `captured_at_utc: string`
  - `age_ms: number | null`
  - `stale: boolean`
  - `note: string | null`
  - `instance_id: string` (new value each time the backend starts)
  - `sequence: number` (increases with every snapshot and lifecycle event of one instance)
- `connection`:
  - `lifecycle: ConnectionLifecycleState` (`'disconnected' | 'discovering' | 'handshaking' | 'connected' | 'degraded' | 'reconnecting' | 'disconnecting' | 'error' | 'unavailable'`)
  - `bonding_mode: 'automatic' | 'manual'`
  - `policy: SchedulingPolicy`
  - `session_id: string | null` (non-secret hex/id)
  - `connected_since_utc: string | null`
  - `uptime_seconds: number | null`
  - `reconnect_attempts: number`
  - `last_error: ContractError | null`
- `server`:
  - `endpoint: string | null` (e.g., `127.0.0.1:51820` or VPS `host:port`)
  - `label: string | null`
  - `status: 'unreachable' | 'standby' | 'handshaking' | 'online' | 'restarting' | 'error' | 'unknown'`
  - `rtt_ms: number | null`
  - `handshake_protocol: string` (`"Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s"`)
  - `server_key_fingerprint: string | null` (pinned public key SHA-256 prefix, never private material)
  - `psk_configured: boolean`
  - `replay_window_bits: number` (`4096`, see ADR-0048)
  - `effective_inner_mtu: number | null`
  - `configured_inner_mtu: number`
- `aggregate`:
  - `download_bps: number | null` (measured ingress payload bps over `sample_window_ms`)
  - `upload_bps: number | null` (measured egress payload bps over `sample_window_ms`)
  - `combined_bps: number | null`
  - `sample_window_ms: number`
  - `active_paths: number`
  - `standby_paths: number`
  - `total_adapters: number`
  - `total_rx_bytes: number | null`
  - `total_tx_bytes: number | null`
  - `protocol_overhead_ppm: number | null`
  - `wire_overhead_ppm: number | null`
  - `overhead_note: string | null` (surfaces ADR-0036 NFR-003 caveat transparently)
  - `reorder: ReorderStats | null`
  - `transport: TransportStats | null`
- `paths`: `BondedPathView[]` (dynamic array; joins `AdapterInfo` with active tunnel path state, throughput, latency, loss, priority, data consumption, and data-cap tracking):
  - `path_id: number | null` (`0..=7` when registered in session)
  - `adapter_if_index: number`
  - `adapter_luid: string`
  - `name: string` (friendly alias)
  - `description: string`
  - `adapter_class: AdapterClass`
  - `network_identity: string | null` (masked/observed SSID, carrier/USB device, CIDR, or observed server endpoint)
  - `interface_status: InterfaceStatus`
  - `bonding_state: 'ready' | 'degraded' | 'suspect' | 'dead' | 'backup' | 'standby' | 'excluded'`
  - `enabled: boolean`
  - `backup: boolean`
  - `priority: number` (`1..N`, lower number = higher preference)
  - `weight_share_pct: number | null` (0..100 effective WDRR share)
  - `download_bps: number | null`
  - `upload_bps: number | null`
  - `link_speed_bps: number | null`
  - `srtt_ms: number | null`
  - `min_rtt_ms: number | null`
  - `queue_delay_ms: number | null`
  - `loss_pct: number | null` (`loss_ppm / 10_000`)
  - `rx_bytes: number | null`
  - `tx_bytes: number | null`
  - `inflight_bytes: number | null`
  - `inflight_cap_bytes: number | null`
  - `data_limit_bytes: number | null`
  - `observed_endpoint: string | null` (from `PATH_ACK`)
  - `warnings: string[]` (e.g., duplicate subnet/gateway/shared observed public IP)
  - `evidence: Evidence[]`
- `discovery`: `DiscoverySnapshot | null`
- `doctor`: `DoctorReport | null`
- `probes`: `ProbeReport | null`
- `analytics`: `AnalyticsSeries` (time-windowed history points for aggregate bandwidth, per-path throughput, latency, packet loss, availability spans, and usage totals)
- `events`: `DiagnosticEvent[]` (structured events/logs with `id`, `timestamp_utc`, `severity`, `component`, `message`, `redacted: true`)

### 4.3 `ConnectDryRunPlan` (FR-049 / FR-064)

Returned by `ml_plan_connect`:

```ts
export interface ConnectDryRunPlan {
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
    category: 'session' | 'wintun' | 'route' | 'dns' | 'ipv6' | 'firewall';
    description: string;
    reversible: boolean;
  }>;
  warnings: string[];
  rollback_summary: string;
}
```

Connection rules the backend must enforce itself:

- `plan_id` is unguessable, single-use and names exactly the plan that was returned. `ml_connect` refuses an unknown, used or outdated ID with `VALIDATION_ERROR`. A plan is outdated once settings, paths or adapters it was built from change.
- `ml_disconnect` is valid at any time, including while `ml_connect` is running. It aborts that attempt.

What the UI does with these fields:

- Older data is ignored: same `instance_id` and a lower `sequence`. A new `instance_id` is always accepted. If either side has no `sequence`, the UI compares `captured_at_utc`.
- While a session is active or changing state, no snapshot for five refresh intervals (at least 10 s) marks the data stale and hides rates. Push a snapshot at least once per refresh interval in those states.
- Connect is offered only in `disconnected`. Losing contact does not count as disconnected.

### 4.4 `AppSettings`

Managed by `ml_get_settings` and `ml_update_settings`:

- `bonding_mode`: `'automatic' | 'manual'`
- `policy`: `SchedulingPolicy`
- `redundant_copies`: number (`2..=8`)
- `reorder_timeout_ms`: number (`0..=64`)
- `configured_inner_mtu`: number (`576..=1400`)
- `fallback_inner_mtu`: number (`576..=1400`, default `1280`)
- `ipv6_policy`: `'block_v1' | 'allow_with_warning'`
- `server`:
  - `host: string`
  - `port: number`
  - `server_public_key: string` (pinned base64/hex public key, never private key)
  - `psk_configured: boolean` (read-only indicator; actual PSK set via privileged secret CLI/DPAPI in M4)
- `adapter_overrides`: `Record<string, AdapterClass>` (matches `multilink-core::Config.adapter_overrides`)
- `path_preferences`: `Record<string, { enabled: boolean; priority: number; backup: boolean; data_limit_gb: number | null }>` (keyed by LUID or selector)
- `preferences`:
  - `theme`: `'dark' | 'light' | 'system'`
  - `refresh_interval_ms`: number
  - `minimize_to_tray`: boolean
  - `auto_refresh_discovery`: boolean

`ml_update_settings` takes an `AppSettingsPatch`, not a whole `AppSettings`:

- Only changed fields are sent, including inside `server` and `preferences`. The backend keeps every omitted field, so a save cannot undo a change made elsewhere.
- In `adapter_overrides`, a class sets one override and `null` removes it. Unlisted adapters keep theirs.
- `path_preferences` and `server.psk_configured` are not part of the patch and are refused. Path preferences change only through `ml_set_path_preference`.
- Limits: `host` is non-empty without spaces or `/`; `port` is `1..=65535`; `server_public_key` is 32 bytes as padded base64 or 64 hex digits.
- The reply is the complete stored `AppSettings`.

### 4.5 Error Contract

All IPC command rejections or failure payloads MUST conform to `ContractError`:

```ts
export type ContractErrorCode =
  | 'BACKEND_NOT_CONNECTED'
  | 'SERVICE_UNAVAILABLE'
  | 'NOT_IMPLEMENTED'
  | 'PRIVILEGE_REQUIRED'
  | 'VALIDATION_ERROR'
  | 'DISCOVERY_FAILED'
  | 'PROBE_FAILED'
  | 'HANDSHAKE_FAILED'
  | 'CONFIG_ERROR'
  | 'INTERNAL_ERROR';

export interface ContractError {
  code: ContractErrorCode;
  message: string;
  action_hint: string | null;
  retryable: boolean;
}
```

---

## 5. Tauri 2 IPC Surface (`apps/desktop/src-tauri`)

### 5.1 Invoke Commands

A command with input takes exactly one argument, named `request` or `patch`. Field names inside it are `snake_case`, and unknown fields are refused. The wrapper is required even when every field is optional (`{ request: {} }`): Tauri turns a missing *optional* top-level argument into `None` without an error, so loose arguments would hide a wrong name.

[`apps/desktop/tests/contract/ipc-requests.json`](../apps/desktop/tests/contract/ipc-requests.json) holds one example per command. The frontend tests, the Rust tests and the test on the built executable all use it. The Rust argument types are in `apps/desktop/src-tauri/src/ipc.rs`. An argument that has the right type but breaks a rule is refused with `VALIDATION_ERROR`; one that does not fit the type is refused by Tauri with plain text.

The frontend also checks what it receives. A snapshot with a missing field, a wrong type or an unknown enum value is shown as `unavailable` with the name of that field. An invalid event is dropped.

| Tauri Command | Input | Output | Status / Milestone |
|---|---|---|---|
| `ml_get_capabilities` | `void` | `BackendCapabilities` | Wired (PR 1: reports `discovery`/`doctor`/`probes` true, tunnel false) |
| `ml_get_snapshot` | `{ request: { window_seconds?: number } }` (`1..=3600`) | `DashboardSnapshot` | Partial (PR 1: real `multilink-core` adapters + cached doctor/probes, tunnel `unavailable`) |
| `ml_discover_adapters` | `{ request: { overrides?: Record<string, AdapterClass> } }` | `DiscoverySnapshot` | Wired (PR 1: `multilink-core` off-UI thread) |
| `ml_run_doctor` | `{ request: { overrides?: Record<string, AdapterClass> } }` | `DoctorReport` | Wired (PR 1: `multilink-core` off-UI thread) |
| `ml_run_probes` | `{ request: { interface?: string; timeout_ms?: number; ipv4_target?: string; ipv6_target?: string } }` (targets are `address:port`; timeout `1..=60000`) | `ProbeReport` | Wired (PR 1: user-triggered only, `multilink-core` off-UI thread) |
| `ml_plan_connect` | `void` | `ConnectDryRunPlan` | Pending PR 2 (`multilink-control` pipe) |
| `ml_connect` | `{ request: { plan_id: string; confirmed: true } }` | `DashboardSnapshot` | Pending PR 2 (`multilink-control` pipe) |
| `ml_disconnect` | `void` | `DashboardSnapshot` | Pending PR 2 (`multilink-control` pipe) |
| `ml_get_settings` | `void` | `AppSettings` | Pending PR 3 |
| `ml_update_settings` | `{ patch: AppSettingsPatch }` (§4.4) | `AppSettings` | Pending PR 3 (UI preferences only) |
| `ml_set_path_preference` | `{ patch: { selector: string; enabled?: boolean; priority?: number; backup?: boolean; data_limit_gb?: number \| null } }` (omitted keeps the cap, `null` removes it, `1..=8388607`) | `DashboardSnapshot` | Blocked on backend (not in pipe protocol) |
| `ml_export_diagnostics_preview` | `void` | `{ filename: string; redacted_fields: string[]; json_preview: string }` | Pending PR 3 |

### 5.2 Events (Backend → UI)

- `multilink://snapshot` — periodic `DashboardSnapshot` updates while connected or discovering.
- `multilink://lifecycle` — immediate `{ lifecycle, reason, timestamp_utc, instance_id, sequence }` transition events.
- `multilink://log` — appended `DiagnosticEvent` (already redacted).

---

## 6. How OpenCode Integrates the Rust Backend

When OpenCode reaches M3/M4/M6 and is ready to wire the real Rust backend into `apps/desktop/src-tauri`:

1. **Keep workspace isolation or coordinate dependencies cleanly:**
   - Currently `apps/desktop/src-tauri/Cargo.toml` defines a standalone `[workspace]` table so it does **not** touch root `Cargo.toml` or `Cargo.lock` during UI-only development.
   - When OpenCode integrates `multilink-core` / `multilink-proto` / `multilinkd` IPC, either:
     - add `multilink-core = { path = "../../../crates/multilink-core", version = "0.1.0" }` inside `src-tauri/Cargo.toml` (or integrate `apps/desktop/src-tauri` into root `Cargo.toml` after updating `THIRD_PARTY_NOTICES.md` and `scripts/check-licenses.ps1`), and
     - replace the stub handlers in `apps/desktop/src-tauri/src/lib.rs` with real calls to `multilink_core::discover_with_options`, `doctor_with_options`, `probe_adapters_with_options`, and named-pipe IPC requests to `multilinkd`.
2. **Capabilities & security:**
   - Keep `apps/desktop/src-tauri/capabilities/default.json` limited to `core:event:allow-listen`, `core:event:allow-unlisten` and one `allow-ml-…` entry per command. A new command must be added in three places: `generate_handler!` in `lib.rs`, `COMMANDS` in `build.rs` and this file. If one is missing, Tauri refuses the call. Never enable unrestricted filesystem/shell plugins.
   - Keep the UI unprivileged. Privileged Wintun/route/DNS actions run only inside `multilinkd` after explicit user confirmation (`ml_plan_connect` → `ml_connect { request: { plan_id, confirmed: true } }`).
3. **Truthfulness:**
   - Populate `evidence_source` accurately (`"local"` for WSL2/loopback tests, `"field"` for live VPS/multi-WAN tests, `"simulated"` for `multilink-sim` playback).
   - Never expose private keys, PSKs, or raw packet bytes in `DashboardSnapshot`, `AppSettings`, or `DiagnosticEvent`.
4. **Frontend adapter switch:**
   - `apps/desktop/src/adapters/tauri-ipc.ts` is already written against `@tauri-apps/api/core` (`invoke`) and `@tauri-apps/api/event` (`listen`).
   - Inside a real Tauri runtime where `ml_get_capabilities` succeeds, the frontend adapter registry (`apps/desktop/src/adapters/registry.ts`) automatically detects Tauri IPC; if Tauri is absent (browser preview / Playwright) or if `ml_get_capabilities` returns `BACKEND_NOT_CONNECTED`, the UI clearly shows the **Unavailable** state. **DEMO DATA** mode exists only in development builds.
