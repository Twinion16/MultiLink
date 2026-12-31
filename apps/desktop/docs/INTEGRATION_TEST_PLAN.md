# MultiLink Desktop Frontend Integration Test Plan

- **Owner:** Antigravity (`apps/desktop/**`, `docs/UI_BACKEND_CONTRACT.md`)
- **Covers:** All five desktop screens (`OverviewScreen`, `ConnectionsScreen`, `AnalyticsScreen`, `SettingsScreen`, `DiagnosticsScreen`) + shell lifecycle/IPC transport
- **Latest Status:** M6 PR 1–3 wired (`multilink-core`, `multilink-control`, local preferences, live analytics collector, redacted bundle export); L1, L2, and L3 Stage A automated & `--simulation` verified; L3 Stage B blocked on G3/G4 & physical multi-WAN devices
- **Last updated:** 2026-12-31

---

## 1. Test Layers & Environments

1. **L1 — Contract & Adapter Unit Tests (`apps/desktop/tests/unit/`, Vitest):**
   - Validate serialization/deserialization against golden JSON fixtures produced from OpenCode's Rust DTOs (`multilink-core`, `multilink-engine` / `multilinkd` IPC bridge).
   - Verify pre-integration invariants in isolation: safe `u64` (`session_id` string, `luid` string), unit conversions, directional RX/TX mapping, `null` handling (`format.ts`), validation rejection, secret redaction, and `TauriIpcAdapter` event listener dispatch (`multilink://snapshot`, `multilink://lifecycle`, `multilink://log`).
2. **L2 — End-to-End UI Integration with Mocked Tauri IPC (`apps/desktop/tests/e2e/`, Playwright):**
   - Use Tauri WebView IPC mocking (`@tauri-apps/api/mocks` `mockIPC` or deterministic `window.__TAURI_INTERNALS__` harness) to drive the **real production Vite bundle** across all 5 screens without requiring privileged Windows Wintun changes or physical phones.
   - Retain existing `DemoBackendAdapter` and browser-preview `BACKEND UNAVAILABLE` tests so non-Tauri regression coverage never shrinks.
3. **L3 — Live Tauri Desktop Runtime Smoke (Windows 11 desktop window):**
   - **Stage A (Unprivileged M1/M3):** Run real Tauri app against OpenCode's wired M1 `multilink-core` + local M3 loopback/WSL2 server. Verify CSP (`ipc:` / `http://ipc.localhost`), real `local` labeling (`LOCAL (SHARED UPLINK)`), read-only `discover`/`doctor`/`probes`, and zero fabricated live throughput.
   - **Stage B (Privileged M4/M5, ONLY after G3/G4 approval):** Verify real Wintun dry-run confirmation (`ml_plan_connect` → `ml_connect { confirmed: true }`), DNS/IPv6 leak settings, disconnect rollback, multi-adapter bonding (`>= 4` paths), and failover/reconnect events.

---

## 2. Cross-Screen Pre-Integration Gate Checks (Mandatory)

| Gate ID | Requirement | Test Verification |
|---|---|---|
| **GATE-U64** | Safe `u64` representation | Inject `session_id: "ffffffffffffffff"` (`2^64 - 1`) and `adapter_luid` string; assert exact UI rendering with zero float rounding and clean selector matching in `ml_set_path_preference`. |
| **GATE-UNIT** | Exact units across IPC | Assert `srtt_ms`, `min_rtt_ms`, `queue_delay_ms`, `rtt_ms`, `reorder_timeout_ms` render as `ms`; `ProbeResult.latency_us` stays microseconds over IPC and renders `latency_us / 1000` `ms`; `loss_pct` renders as `%`; speeds render in `bps -> Kbps/Mbps`. |
| **GATE-DIR** | Upload/download directionality | Feed asymmetric path `{ download_bps: 42_000_000, upload_bps: 6_500_000 }` and aggregate `{ download_bps: 85_000_000, upload_bps: 14_000_000 }`; assert Overview, Connections, and Analytics display ingress vs egress without swapping or aliasing. |
| **GATE-NULL** | Missing telemetry is `null` | Feed disconnected/unmeasured snapshots with `null` throughput, RTT, loss, and bytes; assert `"—"` renders everywhere (`format.ts`), never `"0 Mbps"`, `"0.0 ms"`, or `"0.00%"`, and `PerPathMetricChart` / `AggregateBandwidthChart` break lines cleanly on `null` samples. |
| **GATE-EVT** | Lifecycle & log subscriptions | Emit `multilink://lifecycle` (`handshaking` → `connected` → `degraded` → `reconnecting` → `disconnected`) and `multilink://log`; verify immediate header badge/Overview update and Diagnostics log append without polling `ml_get_snapshot`. |
| **GATE-SEC** | IPv6 & DNS policy parity + redaction | Verify `AppSettings` `dns_mode` (`tunnel \| system \| block`) and `ipv6_policy` (`off \| tunnel \| system`) match backend policy warnings; confirm private keys, PSKs, session AEAD keys, MACs, and raw PnP instance IDs never appear in DOM state or `ml_export_diagnostics_preview`. |
| **GATE-HONEST** | Truthful mode banners | Verify `App.tsx` banner strictly reflects `snapshot.evidence_source`: `demo` → `DEMO DATA`, `unavailable` → `BACKEND UNAVAILABLE`, `local` → `LOCAL (SHARED UPLINK)`, `field` → `LIVE FIELD`, `simulated` → `SIMULATED`. |

---

## 3. Five-Screen Integration Test Matrix

### Screen A — Overview (`OverviewScreen.tsx` + Shell Header & Dialogs)

| Case ID | Scenario | Actions / Mocked Backend Input | Expected Assertions |
|---|---|---|---|
| **OV-01** | Live `local` / `field` connected metrics | Deliver `DashboardSnapshot` with `evidence_source: "local"` (or `"field"`), 4 active paths, asymmetric aggregate `download_bps` / `upload_bps`, `total_rx_bytes` / `total_tx_bytes`. | Banner displays accurate live/local source (never `DEMO DATA` or `BACKEND UNAVAILABLE`); `combined-download-speed`, `combined-upload-speed`, and `active-network-count` match backend totals; `PathContributionBar` renders proportional segments and legend for all active paths (no fixed 2–3 path limit). |
| **OV-02** | Server & crypto posture fidelity | Supply `server` metadata, hex `session_id` (`u64` > `2^53 - 1`), `effective_inner_mtu`, `configured_inner_mtu`, `overhead_note`, and `freshness.stale: true`. | Exact `session_id` string renders cleanly; server badge reflects `online`/`standby`/`error`/`restarting`; `Noise IKpsk2` + `PSK Status` + MTU pair + `(stale)` indicator render accurately. |
| **OV-03** | Path Summary directional & null telemetry | Supply mix of `ready` path (asymmetric DL/UL), `degraded` path, `standby` path (`null` speeds/RTT/loss), and `excluded` loopback adapter. | `excluded` path hidden from active pool; asymmetric DL/UL speeds match respective columns; `standby` `null` cells show `"—"`. |
| **OV-04** | Connect dry-run confirmation & error paths | Click `Connect` → verify `ml_plan_connect` call; click `Cancel` → assert `ml_connect` NOT invoked; click `Connect` → `Confirm & Start` → assert `ml_connect({ confirmed: true })`. Also simulate `BACKEND_NOT_CONNECTED`, `PRIVILEGE_REQUIRED`, and `HANDSHAKE_FAILED` errors. | Confirmation modal lists `selected_paths` (including LUID once `CM-010` lands), `planned_actions` (Wintun/routes/DNS/IPv6), warnings, and `rollback_summary`; IPC errors show `role="alert"` banner with `[CODE]`, message, `action_hint`, and dismiss button. |
| **OV-05** | Disconnect & real-time push events | Emit `multilink://lifecycle` (`degraded` → `reconnecting`) and click `Disconnect` → `ml_disconnect`. Also test Recent Events filter (`all`, `warn`, `error`) fed by `multilink://log`. | Header/Overview lifecycle badge updates immediately on event receipt; disconnected state zeroes active path count and displays `"—"` for `null` throughput; event severity filters match log levels accurately. |

### Screen B — Connections (`ConnectionsScreen.tsx`)

| Case ID | Scenario | Actions / Mocked Backend Input | Expected Assertions |
|---|---|---|---|
| **CN-01** | Dynamic `N`-adapter card rendering (`0`, `4`, `8+` paths) | Deliver snapshots spanning `0` paths, `4` paths, and `8` paths (`usb_tether`, `wifi`, `ethernet`, `bluetooth`, `virtual`, `tunnel`, `loopback`). | All adapters render without arbitrary 2/3-card truncation; cards show friendly name, class badge, `network_identity`, `observed_endpoint`, `ifIndex`, priority, DL/UL/link cap, SRTT/min-RTT/loss, and data-cap progress bar (`>= 85%` warning tone). |
| **CN-02** | Category filters & search | Cycle `All`, `Active`, `USB Tether`, `Wi-Fi`, `Ethernet`, `System / Excluded`; type search terms matching alias, description, and `network_identity`. | Filtered grid displays matching cards cleanly and shows empty-filter panel when zero match. |
| **CN-03** | Per-path preference mutations (`ml_set_path_preference`) | Toggle `Use path` switch, `Backup` checkbox, and `Priority` selector (`P1`–`P8`) on a physical adapter; verify system classes (`loopback`, `virtual`, `tunnel`) remain disabled. Simulate backend `VALIDATION_ERROR`. | Calls `ml_set_path_preference` using the finalized `CM-001` signature and adapter selector (`adapter_luid`); UI updates from returned `DashboardSnapshot`; errors trigger alert banner without corrupting state. |
| **CN-04** | Manual class override & discovery refresh | Click `Class` on an adapter card, pick new `AdapterClass`, click `Apply`; verify `ml_discover_adapters` receives updated `adapter_overrides`; simulate duplicate-subnet warning (`discovery.warnings`). | Card updates class badge (`manual` confidence on refresh), duplicate subnet `role="alert"` banner renders `192.168.42.0/24` warning verbatim, and `Refresh Discovery` disables while in-flight. |
| **CN-05** | Unavailable / empty discovery states | Switch to `unavailable` or return `paths: []`. | Shows honest unavailable/empty message; `Refresh Discovery` button disabled when `capabilities.features.discovery === false`. |

### Screen C — Analytics (`AnalyticsScreen.tsx` + `TelemetryCharts.tsx`)

| Case ID | Scenario | Actions / Mocked Backend Input | Expected Assertions |
|---|---|---|---|
| **AN-01** | Time-window queries & retention (`1m` / `5m` / `15m`) | Click `1m`, `5m`, `15m` tabs (`60`, `300`, `900`); trigger `refreshSnapshot` / snapshot push afterward. | Invokes `ml_get_snapshot` with selected window parameter; `Window: Xm` header and sample timeline match; selected window persists across snapshot refreshes (`CM-012`). |
| **AN-02** | Multi-path SVG charts & directional legend | Hover across `AggregateBandwidthChart` slices; inspect `PerPathMetricChart` for throughput, SRTT latency (`_ms`), and loss (`%`) across `>= 4` paths. | Hover header updates `Download`, `Upload`, and `t = Xs` accurately; legend values match latest non-null sample; loss chart displays `Degraded threshold (20%)` line cleanly. |
| **AN-03** | Null gaps in time series & availability timeline | Supply time-series samples containing `null` latency/loss/throughput intervals (e.g., while one path is `dead`/`suspect`) alongside `AvailabilityTimeline` states (`ready`, `degraded`, `suspect`, `dead`, `backup`, `standby`). | Null samples break SVG polyline segments instead of dropping to `0`; availability percentage and colored slot grid reflect actual sample history. |
| **AN-04** | Usage table, overhead & reorder statistics | Supply per-path RX/TX bytes, `protocol_overhead_ppm`, `wire_overhead_ppm`, `ReorderStats` counters (`data_delivered`, `timeout_skips`, `gaps_skipped`, `late_packets`, `peak_buffered_packets`). | Byte totals and rate cells format `null` as `"—"`; overhead percentages divide `ppm / 10_000` accurately; reorder counters match backend DTO (`CM-003`) + any `CM-009` latency/scheduler additions. |
| **AN-05** | Unavailable telemetry guard | Set `connection.lifecycle = "unavailable"`. | Displays clean unavailable message without rendering empty/zeroed fake charts. |

### Screen D — Settings (`SettingsScreen.tsx`)

| Case ID | Scenario | Actions / Mocked Backend Input | Expected Assertions |
|---|---|---|---|
| **ST-01** | Load, dirty detection & discard | Load `ml_get_settings`; edit policy/MTU/server fields; observe `Unsaved changes` badge; click `Discard`. | Inputs reflect backend config cleanly; `Discard` restores exact persisted `AppSettings` and clears validation errors. |
| **ST-02** | Boundary validation & save (`ml_update_settings`) | Test invalid MTU (`575`, `1401`), reorder timeout (`-1`, `65`), redundant copies (`1`, `9`, visible only when policy=`redundant`), invalid UDP port (`0`, `65536`); then save valid values. Also simulate backend `CONFIG_ERROR`. | Invalid edits display `role="alert"` and do NOT emit `ml_update_settings`; valid edit persists via `ml_update_settings`, shows `Saved` badge, and refreshes snapshot; backend rejection surfaces alert without showing `Saved`. |
| **ST-03** | Security policy alignment (`dns_mode`, `ipv6_policy`, PSK lock) | Toggle `dns_mode` (`tunnel \| system \| block`) and `ipv6_policy` (`off \| tunnel \| system`) once `CM-008` aligns; inspect PSK provisioning button when `capabilities.features.secret_storage === false`. | Selecting leaky modes (`system` DNS or unblocked IPv6) shows explicit warning copy; PSK button remains disabled/honest and raw PSK input never exists in unprivileged UI IPC payloads. |
| **ST-04** | Per-interface priority, data cap & `adapter_overrides` CRUD | Change adapter priority (`Priority 1..8`) and data cap (`GB` / empty -> `null`) triggers `ml_set_path_preference`; add/remove `SELECTOR=CLASS` rules in `adapter_overrides` and save; verify read-only lock when `!canSave`. | Blank data cap sends `null` (removes cap); overrides map cleanly to `multilink-core` `adapter_overrides`; `Save Changes` disabled when backend capabilities do not permit writes. |

### Screen E — Diagnostics (`DiagnosticsScreen.tsx`)

| Case ID | Scenario | Actions / Mocked Backend Input | Expected Assertions |
|---|---|---|---|
| **DG-01** | Live action buttons & capability gating | Test both enabled (`discovery`/`doctor`/`probes`/`diagnostic_export` = `true`) and partial capability states (`false`); click `Run Discovery`, `Run Doctor`, `Run Interface Probes`. | Buttons disable strictly from `capabilities.features.*` and show active pending state; discovery table lists all adapters, `ifIndex`/`luid`, classification confidence (`manual` vs heuristic), and PnP `kind=detail` chips. |
| **DG-02** | Doctor checks & microsecond probe formatting | Feed `DoctorReport` containing `ok`, `warn`, `fail` checks (including dev-toolchain vs runtime WAN checks per `CM-011`) and `ProbeReport` with mixed IPv4/IPv6 successes (`latency_us: 18420`) and timeouts (`latency_us: null`, `error`). | `DoctorStatusBadge` and recommendations render faithfully; successful `latency_us` formats as `(latency_us / 1000).toFixed(1) + " ms"` (`18.4 ms`); failures render red error text without pretending `0 ms`. |
| **DG-03** | Path health telemetry & structured log viewer | Push live `multilink://log` entries across `info`, `warn`, `error` components; toggle log filters (`all`, `warn`, `error`); inspect Scheduler Path Health cards (`srtt_ms`, `queue_delay_ms`, `PathStateBadge`). | Logs stay redacted (`redacted: true`), honor severity filters, and reflect M3/M4 component names (`CM-009`). |
| **DG-04** | Redacted diagnostic bundle preview & export (`ml_export_diagnostics_preview`) | Click `Export Redacted Bundle`; inspect `redacted_fields`, JSON preview, Copy button, and Download action; scan JSON for secret patterns. | Modal renders exact backend preview; `psk_material`, private keys, raw MACs, and raw PnP serials are absent from `json_preview` (`SECURITY.md` §12.2). |
| **DG-05** | Capability & verification matrix honesty | Inspect capability panel under `unavailable`, `local` (M3), and `field` (M5) backends. | Status badges truthfully match `BackendCapabilities.features`, `evidence_source`, and ADR-0040 zeroization boundary notes (`CM-012`), never overclaiming M4/G3 completion early. |

---

## 4. Verification & Exit Criteria for Integration PRs

Before committing frontend backend-wiring changes on `agent/antigravity-ui`:
1. Update [`docs/UI_BACKEND_CONTRACT.md`](../../../docs/UI_BACKEND_CONTRACT.md) and close every relevant item in [`CONTRACT_MISMATCHES.md`](./CONTRACT_MISMATCHES.md).
   - **L3 Stage A (`multilink-core` + `--simulation`):** Real compiled `multilink-desktop.exe` verified in `tests/smoke/host.spec.ts` (service stopped: `LOCAL (READ-ONLY)`, local preferences persistence to temp `%APPDATA%`, redacted diagnostics preview, `NOT_IMPLEMENTED` on daemon settings, `SERVICE_UNAVAILABLE` on connect) and live against `multilinkd simulate` with throwaway keys in `%TEMP%` (`SIMULATED` banner, `Status`, `Plan` dry-run dialog).
   - **L3 Stage B (Privileged M4/M5, NOT RUN — blocked on G3/G4):** Real Wintun adapter creation, system routes/DNS/IPv6 filters, two-phone USB tether throughput, and VPS handshake remain untested without Gate G3/G4 approval.
2. Execute full desktop verification (`npm run verify`, `npm run build:host -- -- --locked`, `npm run test:host`, `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked`, `check-licenses.ps1`).
3. Execute live Tauri desktop smoke against OpenCode's wired Rust runtime (`npm run tauri dev` / built binary) and verify all L3 checks with explicit evidence labeling (`local` vs `field`).
