# MultiLink UI ↔ Backend Contract Mismatch Tracker

- **Owner:** Antigravity (`apps/desktop/**`, `docs/UI_BACKEND_CONTRACT.md`)
- **Latest Desktop Integration:** M6 PR #37 (`ace1af2`) & PR #38 (`7392ed1`) merged into `main`; PR #39 (`feat/m6-settings-diagnostics`) merged `origin/main` (`6962447`, including PR #40)
- **Upstream Backend Reference Observed:** `origin/main` (`6962447`) — `multilink-core`, `multilink-control`, `multilinkd`, `multilink-windows`
- **Status:** M6 desktop wired to `multilink-core` + `multilink-control` + local preferences/redaction; open rows below require OpenCode backend decisions or G3/G4 hardware tests
- **Last updated:** 2027-01-01

---

## Purpose & Operating Constraints

This register independently tracks every known discrepancy, unit risk, event gap, and policy mismatch between the desktop contract ([`docs/UI_BACKEND_CONTRACT.md`](../../../docs/UI_BACKEND_CONTRACT.md), [`apps/desktop/src/contracts/backend.ts`](../src/contracts/backend.ts), [`apps/desktop/src/adapters/tauri-ipc.ts`](../src/adapters/tauri-ipc.ts)) and OpenCode's Rust crates/docs.

While waiting for OpenCode's stable IPC v1 contract:
1. `fc7f91c` and `fca859a` on `agent/antigravity-ui` remain untouched in application code.
2. OpenCode-owned Rust files (`crates/**`, root `Cargo.toml`, root `Cargo.lock`) are never modified from this worktree.
3. `DEMO DATA` and `BACKEND UNAVAILABLE` states remain honest.
4. No UI redesign or speculative backend binding is started prematurely.

---

## Pre-Integration Mandatory Readiness Checklist

Every item below MUST be verified against OpenCode's delivered IPC v1 DTOs before switching any screen or adapter test to live backend mode:

- [ ] **`u64` identifiers represented safely across JSON/IPC:**
  - `session_id` (`u64` in `multilink_proto::codec::ResponsePayload` and `multilink_sim::report::HandshakeReport`) MUST cross IPC as a string (`string | null`, e.g., zero-padded hex) rather than JSON `number` (`Number.MAX_SAFE_INTEGER = 2^53 - 1`).
  - `AdapterInfo.luid` (`NET_LUID`, `u64`) stays `string` (already serialized as `String` in `crates/multilink-core/src/model.rs`).
  - Audit all remaining `u64` fields (`AdapterCounters`, `ReorderStats`, `SchedulerStats`, byte caps, microsecond timestamps) for overflow past `2^53 - 1` or string serialization rules.
- [ ] **Units verified end-to-end:**
  - Rust protocol/scheduler/sim microsecond timings (`min_rtt_us`, `srtt_us`, `queue_delay_us`, `ReorderConfig.timeout_us`, `Ping`/`Pong` timestamps) and `loss_ppm: u32` MUST be converted unambiguously in the backend IPC DTOs to UI milliseconds (`*_ms`) and `loss_pct` (`loss_ppm / 10_000`).
  - Exception preserved: `ProbeResult.latency_us` stays in microseconds to match `multilink_core::model::ProbeResult` (formatted as `ms` in `DiagnosticsScreen.tsx`).
  - Standardize `data_limit_gb` vs `data_limit_bytes` binary (`1024^3`) vs decimal (`10^9`) conversion explicitly with OpenCode (`SettingsScreen.tsx` / `DemoBackendAdapter` currently assume `1024 ** 3`).
- [ ] **Upload / download directions verified:**
  - `PathSnapshot.delivery_rate_bps` in `multilink-proto` reflects client-outbound TX confirmed by server `PONG.rx_bytes`. The backend IPC mapper MUST source client-received per-path RX throughput for `BondedPathView.download_bps` and outbound TX throughput for `BondedPathView.upload_bps`, rather than aliasing `delivery_rate_bps` into both fields.
  - Same directional check required for `AggregateMetrics.{download_bps, upload_bps, total_rx_bytes, total_tx_bytes}` and `TimeSeriesSample.{aggregate_download_bps, aggregate_upload_bps}`.
- [ ] **Missing telemetry is `null`, never fabricated:**
  - Unmeasured scalar throughput/RTT/loss/bytes fields emit `null` (rendered as `"—"` by `src/lib/format.ts`).
  - `TimeSeriesSample` (`aggregate_download_bps`, `aggregate_upload_bps`, `per_path[k].throughput_bps`) MUST allow `null` when a window has no sample instead of requiring `0`.
  - Top truth banner in `src/App.tsx` MUST branch on `snapshot.evidence_source` rather than `adapterMode === "demo"` so connected `local`/`field`/`simulated` sessions never falsely display `BACKEND UNAVAILABLE`.
- [ ] **Lifecycle and log push events subscribed:**
  - Subscribe to `multilink://lifecycle` and `multilink://log` in `TauriIpcAdapter` (not only `multilink://snapshot`), add typed payload interfaces in `backend.ts`, and wire bounded ring-buffer/lifecycle handling in `AppStateContext.tsx`.
- [ ] **IPv6 and DNS settings match actual backend policy:**
  - Add `dns_mode` (`"tunnel" | "system" | "block"`, default `"tunnel"`, per `SECURITY.md` §11.1) to `AppSettings`.
  - Align `AppSettings.ipv6_policy` values (`"block_v1" | "allow_with_warning"`) with `SECURITY.md` §11.2 (`"off" | "tunnel" | "system"`, default `"off"` in v1).

---

## Unresolved Contract Mismatch Register

| ID | Severity | Area | Frontend / Contract State | Backend / Spec State | Planned Resolution Once IPC v1 Arrives | Status |
|---|---|---|---|---|---|---|
| **CM-001** | High | Tauri v2 IPC arg casing & wrapping | All 12 `ml_*` commands take `void` or one `request`/`patch` struct with `snake_case` fields (`ipc.rs`). | Enforced at runtime by Tauri + unit tests on both sides. | None remaining. | Resolved (`PR #37`, `PR #38`, PR 3) |
| **CM-002** | High | Tauri event listeners & emissions | `TauriIpcAdapter` subscribes to `multilink://snapshot`, `multilink://lifecycle`, `multilink://log` with unmount cleanup; `src-tauri` emits all 3 from 1 Hz poller & commands. | Push events emit `LifecycleEvent` and redacted `DiagnosticEvent`. | Verified in fake-pipe & host tests. | Resolved (PR #38) |
| **CM-003** | High | `ReorderStats` field drift & serde | `backend.ts` `ReorderStats` supports `ReorderStats` fields; real `multilink-control` currently omits reorder stats (`null`). | `multilink_control::Status` exposes counters/paths only without `ReorderStats`. | OpenCode decision if `ControlStatus` should surface `ReorderStats`. | Open (Backend `null` over pipe) |
| **CM-004** | High | Truth banner logic (`App.tsx`) | Banner branches on `snapshot?.evidence_source` (`local` read-only / shared-uplink, `simulated`, `field`, `demo`, `unavailable`). | Verified against `multilink-desktop.exe` (both default & `--simulation`). | Complete. | Resolved (`PR #37`, `PR #38`) |
| **CM-005** | Medium | Unit conversions (`*_us`, `loss_ppm`) | `control.rs` converts `rtt_us / 1000.0` (`ms`) and `loss_ppm / 10_000.0` (`%`), suppressing placeholder zeros before `interface.is_some() && health.is_some()`. | Protocol/service exposes microseconds & ppm; LUID crosses as string. | Complete except `data_limit_gb` write (`CM-013`). | Resolved for live telemetry (PR #38) |
| **CM-006** | Medium | Directional RX/TX throughput separation | `control.rs` computes aggregate DL/UL and per-path TX rates from 2 counter samples (`>= 50ms`, reset-safe) and keeps per-path `rx_bytes` & `download_bps` strictly `null`. | `multilink_control::Path` reports `sent_bytes` only (`crates/multilink-client/src/status.rs` omits per-path received counters). | Requires backend extension to `multilink_control::Path` to track received bytes/bytes-acked per path. | **Backend Decision Needed (CM-014)** |
| **CM-007** | Medium | Nullability in analytics time series | `ServiceTracker` starts with zero samples, preserves `analytics_window_seconds` across `ml_connect`/`ml_disconnect`, retains adapter LUID continuity across brief unplugs (`interface: None`), tracks `reconnect_attempts`, and collects timestamped samples with `null` gap samples on disconnect/outage. | Charts split across `null` gaps, key sub-second samples collision-free, and never interpolate zeros. | Complete for available counters. | Resolved (PR #39) |
| **CM-008** | Medium | Security, DNS/IPv6 leak policy & config schema parity | `AppSettings` exposes `ipv6_policy` as `"block_v1" \| "allow_with_warning"` (locked unavailable via `local_preferences_only`) and omits `dns_mode`/`privacy_mode`; `DiagnosticBundlePreview` focuses on host/service JSON redaction. | `SECURITY.md` §11.1–11.2 / §12 cover `dns_mode` (`tunnel \| system \| block`), `ipv6_policy` (`off \| tunnel \| system`), build commit hash, and Wintun SHA-256 verification inside `multilinkd` / `client.toml`. | Align schema if OpenCode exposes runtime config over `multilink-control` (`CM-013`). | Open (Subsumed by CM-013 until editable) |
| **CM-009** | Medium | Missing `FR-028` / `ARCHITECTURE.md` §11 observability & M4 log components | `BondedPathView` / `AggregateMetrics` leave jitter, `effective_rate_bps`, `heartbeat_misses`, reorder latency stats, and scheduler counters `null`. | `ControlStatus` does not yet expose scheduler/reorder latency telemetry. | Add fields when OpenCode exposes telemetry counters over pipe (`CM-014`). | Open (`null` over pipe) |
| **CM-010** | Medium | Replug-resilient adapter identity & control codes | `ConnectDryRunPlan.selected_paths` includes `if_index`; `AppSettings` lacks `client_label`. | `multilink_control::Plan` returns network names & action strings without per-path LUID. | Add `luid` to `ControlPlan` network items if needed across replugs. | Open (Waiting on pipe v2) |
| **CM-011** | Low | M1 CLI `probe` override & `doctor` scope parity | `DiagnosticsScreen` separates dev-toolchain vs runtime WAN doctor checks (`DEV_TOOLCHAIN_CHECK_IDS`); `ml_run_probes` uses cached discovery overrides. | Works cleanly with `multilink-core` read-only discovery/doctor/probes. | Optional explicit `overrides` field on `ProbeRequest` if desired later. | Resolved in UI (Optional backend parity) |
| **CM-012** | Info | Capability, analytics window & security status | `analytics_window_seconds` persists across poll/connect/disconnect ticks; `Capabilities` & `Diagnostics` report `local_preferences`, `diagnostic_export`, `live_analytics` dynamically; `theme` (`dark`/`light`/`system`) resolves dynamically; `ConnectionsScreen` keeps path edits locked under `local_preferences_only`. | Matches ADR-0040/0042/0043 posture & service state. | Update commit/service build metadata if `ControlStatus` exposes them. | Resolved (PR #39) |
| **CM-013** | High | **No service pipe commands to read/edit server, key, MTU, policy, or path settings** | `ml_get_settings`/`ml_update_settings` return `local_preferences_only: true` (persisting only UI prefs in `%APPDATA%`); daemon/server/key/MTU/policy/override fields & `ConnectionsScreen` per-path controls (`Use path`, `Backup`, `Priority`) are disabled; `ml_set_path_preference` & daemon patches fail with `NOT_IMPLEMENTED`. | `multilink-control` exposes `Status`, `Plan`, `Connect`, `Disconnect` only (`client.toml` & DPAPI files live outside pipe). | **Decision needed from OpenCode:** decide whether Settings editing will use a new `multilink-control` config/key IPC extension (and what validation/privilege boundary) or stay CLI/`client.toml`-only in v1. | **Open — Backend Decision Needed** |
| **CM-014** | Medium | **Missing `session_id`, server `rtt_ms`, overhead ppm & per-path RX on pipe** | Overview `session_id`, per-path `download_bps`/`rx_bytes`, `server.rtt_ms`, `protocol_overhead_ppm`, and `wire_overhead_ppm` emit `null` (`—`). | `ControlStatus` / `ControlTunnel` / `ControlPath` omit these fields in `multilink-control`. | **Decision needed from OpenCode:** extend `ControlStatus`/`ControlTunnel`/`ControlPath` with non-secret hex `session_id`, server RTT, overhead ratios, and per-path RX counters if UI should display them during live sessions. | **Open — Backend Decision Needed** |
| **CM-015** | Low | **Loopback server `127.0.0.1` rejected at `Plan` in `multilinkd simulate`** | Clicking `Connect` against `multilinkd simulate` configured with `127.0.0.1:51820` surfaces `[VALIDATION_ERROR] the network cannot be set up: InvalidConfig`. | `multilink-client` (`Settings::load`) accepts `127.0.0.1`, so `multilinkd check` & `Status` succeed, whereas `multilink-windows::plan::Config::validate()` rejects `!unicast(127.0.0.1)` during `Plan`. | **Decision needed from OpenCode:** decide whether `multilinkd simulate` should permit a loopback server target for local UI/simulation testing or document `127.0.0.1` as unsupported by `Plan`. | **Open — Backend Decision Needed** |

---

## Resolution Workflow & Proposed Backend Extensions (When OpenCode Extends IPC)

1. Capture OpenCode's exact Rust command signatures, serialized JSON DTO schemas, and event payloads.
2. Resolve `CM-003`, `CM-008`–`CM-010`, and `CM-013`–`CM-015` in [`docs/UI_BACKEND_CONTRACT.md`](../../../docs/UI_BACKEND_CONTRACT.md) and [`apps/desktop/src/contracts/backend.ts`](../src/contracts/backend.ts).
3. Update [`apps/desktop/src/adapters/tauri-ipc.ts`](../src/adapters/tauri-ipc.ts), [`apps/desktop/src/context/AppStateContext.tsx`](../src/context/AppStateContext.tsx), and affected screen components without changing layout scope.
4. Mark each resolved `CM-*` row verified with commit/test evidence per [`INTEGRATION_TEST_PLAN.md`](./INTEGRATION_TEST_PLAN.md).

### Suggested Backend DTO & Protocol Proposal for `CM-013` / `CM-014` (OpenCode Review Required)

Because `crates/multilink-control/src/messages.rs` currently defines only `Status`, `Plan`, `Connect`, and `Disconnect` (and `Path` omits RX counters), the frontend refuses `ml_update_settings` (non-preference fields) and `ml_set_path_preference` with `NOT_IMPLEMENTED`. Recommended protocol extension in `multilink-control`:

```rust
// Suggested additions to multilink_control::messages (keeping raw keys/PSKs out of IPC):
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum RequestV2 {
    Status {},
    Plan {},
    Connect { plan_id: String, confirmed: bool },
    Disconnect {},
    GetConfigSummary {}, // returns non-secret config + path_preferences + psk_configured bool
    SetPathPreference {
        selector: String,          // adapter LUID or alias
        enabled: Option<bool>,
        priority: Option<u8>,      // 1..=255
        backup: Option<bool>,
        data_limit_gb: Option<Option<u32>>,
    },
    UpdateTunnelSettings {       // server endpoint/MTU/policy/IPv6/DNS only; PSK/private key stay CLI/DPAPI-only
        bonding_mode: Option<String>,
        policy: Option<String>,
        configured_inner_mtu: Option<u16>,
        ipv6_policy: Option<String>,
        dns_mode: Option<String>,
    },
}
```

- **Security rule for any backend settings extension:** `GetConfigSummary` and `UpdateTunnelSettings` MUST NEVER transport raw private keys, raw 32-byte PSKs, or tokens across the UI pipe (only `psk_configured: bool` and `server_key_fingerprint: Option<String>`), and mutations while a session is active should either require disconnect or invalidate stale `plan_id` values in `multilinkd::Service`.
- **Directionality & observability addition (`CM-014`):** Adding `received_bytes: u64` (client ingress confirmed per path, if tracked) and non-secret hex `session_id: Option<String>` to `ControlPath` / `ControlTunnel` lets `control.rs` calculate true per-path `download_bps` instead of `null`.
