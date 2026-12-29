# MultiLink UI ↔ Backend Contract Mismatch Tracker

- **Owner:** Antigravity (`apps/desktop/**`, `docs/UI_BACKEND_CONTRACT.md`)
- **Upstream Desktop Baseline Preserved:** `agent/antigravity-ui` (`fc7f91c`, `fca859a` in `C:\Users\Laptop\Projects\MultiLink-UI`)
- **Upstream Backend Reference Observed:** `agent/opencode-core` (`3fe3ff7` + uncommitted WIP `crates/multilink-engine/` in `C:\Users\Laptop\Projects\MultiLink`)
- **Status:** Held pending OpenCode's stable IPC v1 DTOs and command/event definitions
- **Last updated:** 2026-12-29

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
| **CM-001** | High | Tauri v2 IPC arg casing & wrapping | `UI_BACKEND_CONTRACT.md` §5.1 documents `{ window_seconds?: number }` for `ml_get_snapshot`, while `tauri-ipc.ts` sends `{ windowSeconds }`. Meanwhile `ml_run_probes` (`{ ...request }`) and `ml_set_path_preference` (`{ ...patch }`) send flat `snake_case` keys (`timeout_ms`, `ipv4_target`, `ipv6_target`, `data_limit_gb`), whereas `ml_discover_adapters` / `ml_run_doctor` wrap `{ overrides }`. | Tauri v2 `#[tauri::command]` expects `camelCase` JS keys by default unless `#[tauri::command(rename_all = "snake_case")]` or a single struct parameter (e.g., `request`, `patch`) is declared in Rust. | Lock exact parameter names/wrappers against OpenCode's Rust `#[tauri::command]` signatures; update `tauri-ipc.ts` and `UI_BACKEND_CONTRACT.md` §5.1 identically. | Open (Waiting for IPC v1) |
| **CM-002** | High | Missing Tauri event listeners & payload types | `UI_BACKEND_CONTRACT.md` §5.2 specifies `multilink://snapshot`, `multilink://lifecycle`, and `multilink://log`. However, `tauri-ipc.ts` only subscribes to `multilink://snapshot`, `types.ts` lacks event callbacks for lifecycle/log, and `backend.ts` has no TS interface for `multilink://lifecycle` (`{ lifecycle, reason, timestamp_utc }`). | Backend emits asynchronous lifecycle state transitions and redacted structured log lines separately from periodic snapshots. | Add `LifecycleEvent` type to `backend.ts`, extend `BackendAdapter` in `types.ts`, subscribe to all 3 events in `TauriIpcAdapter`, and update `AppStateContext.tsx`. | Open (Waiting for IPC v1) |
| **CM-003** | High | `ReorderStats` field drift & missing `serde` derives | `backend.ts` `ReorderStats` includes `final_buffered_packets` and `final_buffered_bytes`. | `crates/multilink-proto/src/reorder.rs` `ReorderStats` ends at `peak_buffered_packets` and `peak_buffered_bytes` (`final_buffered_*` only exist on `multilink_sim::ReorderReport`). Also `SchedulingPolicy`, `HealthState`, `PathSnapshot`, `SchedulerStats`, `ReorderStats`, and `TransportStats` in `multilink-proto` do not derive `serde`. | Confirm whether OpenCode's IPC DTO computes live queue depth into `final_buffered_*` or omits those fields from `ReorderStats`; update `backend.ts` + `UI_BACKEND_CONTRACT.md` to match the final DTO. | Open (Waiting for IPC v1) |
| **CM-004** | High | Truth banner logic (`App.tsx`) | `apps/desktop/src/App.tsx` checks `adapterMode === "demo"` vs `"tauri-ipc"` to pick `DEMO DATA` vs `BACKEND UNAVAILABLE` banner copy. | Real M3 (`local`), M5 (`field`), and replay (`simulated`) backends will run over `adapterMode === "tauri-ipc"` with non-`unavailable` `evidence_source`. | Switch banner rendering in `App.tsx` to `snapshot?.evidence_source` (`demo`, `simulated`, `local`, `field`, `unavailable`) after verifying live IPC state transitions. | Open (Hold edit until integration) |
| **CM-005** | Medium | Unit conversions, `u64` safety & GB base | `backend.ts` uses `*_ms`, `loss_pct`, hex string `session_id`, and `SettingsScreen.tsx` divides/multiplies `data_limit_bytes` by `1024 ** 3`. | `multilink-proto` uses `*_us`, `loss_ppm: u32`, and `u64` `session_id`. `multilink-core` uses `u64` byte/packet counters and `Option<u64>` link speeds. | Document unit/scale conversions in `UI_BACKEND_CONTRACT.md`; verify `session_id` hex string formatting; align `data_limit_bytes` vs decimal/binary GB helper with OpenCode. | Open (Waiting for IPC v1) |
| **CM-006** | Medium | Directional RX/TX throughput separation | `BondedPathView` and `AggregateMetrics` distinguish `download_bps` (ingress) and `upload_bps` (egress). | `PathSnapshot.delivery_rate_bps` tracks outbound TX rate confirmed by `PONG.rx_bytes`; interval rate/loss feedback logic currently exists only in `crates/multilink-sim/src/engine.rs`. | Require OpenCode M3 engine DTO to supply measured client-RX `download_bps` separately from TX `upload_bps`, emitting `null` when either direction is unmeasured. | Open (Waiting for IPC v1) |
| **CM-007** | Medium | Nullability in analytics time series | `TimeSeriesSample` types `aggregate_download_bps`, `aggregate_upload_bps`, and `per_path[k].throughput_bps` as `number`, even though `latency_ms` and `loss_pct` allow `null`. | Missing/unmeasured sample slots must emit `null` rather than synthetic zeros (`multilink-ui` rule). | Widen throughput fields in `TimeSeriesSample` to `number | null` and teach `AggregateBandwidthChart` (already done in `PerPathMetricChart`) to split polylines cleanly over `null` intervals. | Open (Waiting for IPC v1) |
| **CM-008** | Medium | Security, DNS/IPv6 leak policy & config schema parity | `AppSettings` has `ipv6_policy: "block_v1" \| "allow_with_warning"`, lacks `dns_mode`, lacks `privacy_mode`, and `DiagnosticBundlePreview` lacks Wintun hash/signature status and build hash. | `SECURITY.md` §11.1 specifies `dns_mode` (`tunnel` default, `system`, `block`); §11.2 defines IPv6 modes `'off' \| 'tunnel' \| 'system'`; §12.1–12.2 cover `privacy_mode`, build commit hash, and Wintun SHA-256/signature verification; `REQUIREMENTS.md` FR-070 plans TOML config + DPAPI secrets (vs M1 read-only JSON). | Align `AppSettings` (`dns_mode`, `ipv6_policy`, `privacy_mode`), Settings UI warning copy, `ConnectDryRunPlan`, and `DiagnosticBundlePreview` with OpenCode's v1 service config schema. | Open (Waiting for IPC v1) |
| **CM-009** | Medium | Missing `FR-028` / `ARCHITECTURE.md` §11 observability & M4 log components | `BondedPathView` / `AggregateMetrics` omit jitter, `effective_rate_bps`, `heartbeat_misses`, reorder latency stats (`p50`/`p95`/`max`), and scheduler queue drops/peaks (`SchedulerStats`). `DiagnosticEvent.component` excludes `"transport"`, `"wintun"`, `"route"`, `"dns"`. | `REQUIREMENTS.md` FR-028 and `ARCHITECTURE.md` §11 specify per-path jitter, effective weight, heartbeat misses, reorder latency, and queue drop counters; M4 adds Wintun/route/DNS subsystems. | Add optional/nullable fields (`jitter_ms`, `effective_rate_bps`, `heartbeat_misses`, `reorder_latency_ms`, `scheduler`) and expand `DiagnosticEvent.component` once OpenCode finalizes DTOs. | Open (Waiting for IPC v1) |
| **CM-010** | Medium | Replug-resilient adapter identity & control codes | `ConnectDryRunPlan.selected_paths` includes `if_index` without `luid`, while `AppSettings.path_preferences` keys by `adapter_luid`. `AppSettings` lacks `client_label` (`InitPayload`). | `docs/M1_PHONE_TEST_PLAN.md` notes `if_index` and LUID can change across USB tether replugs. `codec.rs` defines `PathAckStatus`, `SessionCloseReason`, `ErrorCode`, and 0–64 B `client_label`. | Include `luid` (and stable fallback matchers if exposed) in `ConnectDryRunPlan`, expose `client_label` in `AppSettings`, and map wire close/error enums cleanly into UI diagnostics. | Open (Waiting for IPC v1) |
| **CM-011** | Low | M1 CLI `probe` override & `doctor` scope parity | `ml_run_probes` omits `overrides`, and `DiagnosticsScreen` renders all `DoctorCheck` rows identically. | `probe_adapters_with_options` accepts `&DiscoveryOptions`. `doctor.rs` mixes dev-toolchain checks (`rustc`, `cargo`, `rustfmt`, `clippy`, `git`, `vswhere`) with runtime WAN checks (`adapters`, `native_discovery`, `probe_transport`, `default_route_v4`, `default_route_v6`, `tunnel_adapters`, `usb_tether`, `discovery_warning`). | Add optional `overrides` to `ProbeRequest`/`ml_run_probes` if backend command accepts them, and tag/group dev-toolchain checks separately in `DiagnosticsScreen`. | Open (Waiting for IPC v1) |
| **CM-012** | Info | Window preservation & ADR-0040 secret zeroization text | `refreshSnapshot` in `AppStateContext.tsx` calls `getSnapshot()` without `analyticsWindowSeconds`. `DiagnosticsScreen.tsx` capability matrix hardcodes static M1/M2 badges. | `agent/opencode-core` `3fe3ff7` (ADR-0040) added partial secret zeroization (`zeroize` 1.9.2 on `PrivateKey`/`Psk`) while documenting `snow` 0.10.3 internal state remains non-zeroized. | Pass `analyticsWindowSeconds` consistently in `AppStateContext.tsx`, and surface accurate capability/zeroization boundary status from `BackendCapabilities` in `DiagnosticsScreen.tsx`. | Open (Hold edit until integration) |

---

## Resolution Workflow (When OpenCode Publishes IPC v1)

1. Capture OpenCode's exact Rust command signatures, serialized JSON DTO schemas, and event payloads.
2. Resolve `CM-001` through `CM-012` in [`docs/UI_BACKEND_CONTRACT.md`](../../../docs/UI_BACKEND_CONTRACT.md) and [`apps/desktop/src/contracts/backend.ts`](../src/contracts/backend.ts).
3. Update [`apps/desktop/src/adapters/tauri-ipc.ts`](../src/adapters/tauri-ipc.ts), [`apps/desktop/src/context/AppStateContext.tsx`](../src/context/AppStateContext.tsx), and affected screen components without changing layout scope.
4. Mark each resolved `CM-*` row verified with commit/test evidence per [`INTEGRATION_TEST_PLAN.md`](./INTEGRATION_TEST_PLAN.md).
