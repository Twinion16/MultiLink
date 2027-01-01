# MultiLink Desktop Frontend Integration Test Plan

- **Owner:** Antigravity (`apps/desktop/**`, `docs/UI_BACKEND_CONTRACT.md`)
- **Covers:** All five desktop screens (`OverviewScreen`, `ConnectionsScreen`, `AnalyticsScreen`, `SettingsScreen`, `DiagnosticsScreen`) + shell lifecycle/IPC transport
- **Latest Status:** M6 PR 1–3 (`feat/m6-settings-diagnostics`, PR #39 draft synced with `origin/main` `6962447`). L1 (Vitest), L2 (Playwright mocked IPC/simulation), CSP/host smoke (`bundle.spec.ts`, `host.spec.ts`), and `--simulation` (`multilinkd simulate`) verified; **L3 Stage B real-world bonding remains BLOCKED on Gates G3/G4**.
- **Last updated:** 2027-01-01

---

## 1. Verification Categories

Every test row is classified into one explicit category so unsupported, mocked, simulated, and gated cases stay distinct:
- **Supported:** Exercised against real `multilink-core`, `multilinkd simulate`, local `preferences.json`, or `redact.rs` in the compiled Tauri executable (`host.spec.ts` / `cargo test --locked`).
- **Unavailable (v1 Pipe):** Features intentionally unsupported by `multilink-control` v1 (`Status`, `Plan`, `Connect`, `Disconnect` only; `CM-013`/`CM-014`) where the test asserts controls remain disabled and mutations refuse with `NOT_IMPLEMENTED`.
- **Mocked:** Deterministic frontend/Rust tests using fake transports, `@tauri-apps/api/mocks`, or `openWithFakeBackend` (including future IPC extensions or fake `Connected` tunnel metrics).
- **Simulated:** Executed live against `multilinkd simulate` with `--simulation` flag in `%TEMP%`.
- **Blocked (G3/G4):** Real Wintun adapter creation, system routes/DNS/IPv6 firewall rules, two-phone field bonding, and <2 minute user setup test — **cannot run** until Gates G3 and G4 are approved.

---

## 2. Five-Screen Integration Test Matrix

### Screen A — Overview (`OverviewScreen.tsx` + Shell Header & Dialogs)

| Case ID | Category | Scenario | Expected Assertions & Test Reference |
|---|---|---|---|
| **OV-01** | Mocked | Connected `local` / `field` aggregate download/upload metrics & dynamic `N` paths | Top banner reflects `evidence_source`; `combined-download-speed`, `combined-upload-speed`, `active-network-count`, and `PathContributionBar` match metrics (`desktop.spec.ts`, `control.rs`). |
| **OV-02** | Mocked + Supported | Server & crypto posture fidelity (`null` unprovided v1 pipe fields stay `—`) | `host.spec.ts` verifies `—` for unavailable service fields; `desktop.spec.ts` verifies safe hex `session_id` (`u64` > `2^53 - 1`), `Noise IKpsk2`, `PSK Status`, and MTU rendering. |
| **OV-03** | Mocked | Directional DL/UL, null telemetry, excluded adapters, and stale-data warning | `excluded` path hidden; `null` renders `"—"`; silent backend triggers header `Last known`, `OverviewScreen` stale `StateNotice`, and clears live speeds (`connection-safety.spec.ts`). |
| **OV-04** | Supported + Simulated + Mocked | Connect dry-run confirmation, cancel, single-use `plan_id`, and pipe refusals | Cancel never calls `ml_connect`; `Verify` checks `plan_id` match; `multilinkd simulate` verifies live `InvalidConfig` refusal & RFC 5737 `Plan` modal (`connection-safety.spec.ts`, `readonly.rs`, `host.spec.ts`). |
| **OV-05** | Mocked | Push `multilink://lifecycle`, `multilink://log` filtering, and Disconnect during connecting | Immediate lifecycle badge update; severity filters work; `Cancel Connect` during `Connecting` results in `Disconnected` (`connection-safety.spec.ts`, `desktop.spec.ts`). |

### Screen B — Connections (`ConnectionsScreen.tsx`)

| Case ID | Category | Scenario | Expected Assertions & Test Reference |
|---|---|---|---|
| **CN-01** | Supported + Mocked | Dynamic `N`-adapter card rendering (`0`, `4`, `8+` paths) | `readonly.rs` tests 12 adapters (above 8); `host.spec.ts` verifies real Windows adapter cards; `desktop.spec.ts` verifies multi-class cards & empty state. |
| **CN-02** | Supported + Mocked | Category filters & search (`All`, `Active`, `USB Tether`, `Wi-Fi`, `Ethernet`, `System / Excluded`) | `accessibility.spec.ts` & `desktop.spec.ts` verify `aria-pressed`, status count, and search filter. |
| **CN-03** | Unavailable (v1 Pipe) + Mocked | Per-path mutations disabled under `local_preferences_only` or read-only service | When `local_preferences_only === true` (even with `tunnel_control: true`), `Use path`, `Backup`, and `Priority` stay disabled with `client.toml` explanation and zero `ml_set_path_preference` calls (`desktop.spec.ts`). Direct IPC call refuses `NOT_IMPLEMENTED` (`host.spec.ts`). Mocked writable backend continues verifying `ml_set_path_preference` (`desktop.spec.ts`). |
| **CN-04** | Supported + Mocked | Manual class override & discovery refresh (`ml_discover_adapters`) | Card updates manual confidence; duplicate subnet warning renders `role="alert"` (`desktop.spec.ts`, `readonly.rs`). |
| **CN-05** | Mocked | Empty / discovery unavailable state | Shows honest unavailable or empty-adapters notice (`desktop.spec.ts`). |

### Screen C — Analytics (`AnalyticsScreen.tsx` + `TelemetryCharts.tsx`)

| Case ID | Category | Scenario | Expected Assertions & Test Reference |
|---|---|---|---|
| **AN-01** | Supported + Mocked | Window retention (`1m` / `5m` / `15m`) & empty startup state | Startup `analytics.samples` is empty (`[]`); selected `analytics_window_seconds` persists across poll ticks, `connect_with`, and `disconnect_with` (`readonly.rs`, `control.rs`, `desktop.spec.ts`). |
| **AN-02** | Mocked | Multi-path SVG charts, cursor accessibility, and directional legend | Arrow keys step values; `offset_s` collision-free keys prevent React duplicate key warnings; loss threshold renders cleanly (`accessibility.spec.ts`, `TelemetryCharts.tsx`). |
| **AN-03** | Supported + Mocked | Null gaps, counter resets, and temporary path unplug (`interface: None`) | Null intervals break SVG lines cleanly (`telemetry.test.ts`, `desktop.spec.ts`); counter resets produce `None` without spikes and temporary path unplug keeps LUID continuity (`control.rs`). |
| **AN-04** | Unavailable (v1 Pipe) + Mocked | Per-path RX (`null` over v1 pipe) & `ReorderStats` (`null` over v1 pipe) | Per-path `rx_bytes`/`download_bps` and reorder panel display `—` when unprovided (`control.rs`, `AnalyticsScreen.tsx`), `Per-Network Throughput` explicitly labels `Upload (egress) only — per-path RX unavailable`, `PathContributionBar` computes upload-only share accurately, and Usage `Current Rate` shows `<rate> (UL)` instead of `—`; mocked fixture verifies reorder counters (`desktop.spec.ts`). |
| **AN-05** | Mocked | Unavailable telemetry guard | `connection.lifecycle === "unavailable"` shows `UnavailableStatePanel` (`AnalyticsScreen.tsx`). |

### Screen D — Settings (`SettingsScreen.tsx`)

| Case ID | Category | Scenario | Expected Assertions & Test Reference |
|---|---|---|---|
| **ST-01** | Supported | Load, dirty tracking, Discard, and local UI preference persistence (`dark`/`light`/`system`) | `prefs.rs`, `readonly.rs`, `host.spec.ts`, `settings.test.ts`, and `data-settings.spec.ts` verify atomic `preferences.json` persistence, `"system"` theme resolution, and disabled `minimize_to_tray` ("Not available yet"). |
| **ST-02** | Unavailable (v1 Pipe) + Mocked | Boundary validation & daemon config refusal (`NOT_IMPLEMENTED`) | Invalid local intervals refused client & server side (`settings.test.ts`, `ipc.rs`); under `local_preferences_only === true`, server/MTU/policy/IPv6/override inputs stay disabled and direct mixed patch returns `NOT_IMPLEMENTED` (`host.spec.ts`, `readonly.rs`). Mocked writable backend verifies boundary alerts (`data-settings.spec.ts`). |
| **ST-03** | Unavailable (v1 Pipe) | PSK provisioning & cryptographic key isolation | PSK provisioning button disabled (`M4 DPAPI`); raw PSKs/private keys absent from IPC types (`ipc.rs`, `SettingsScreen.tsx`). |

### Screen E — Diagnostics (`DiagnosticsScreen.tsx` + Redacted Export Modal)

| Case ID | Category | Scenario | Expected Assertions & Test Reference |
|---|---|---|---|
| **DG-01** | Supported + Mocked | On-demand `Discovery`, `Doctor`, and explicit-only `Probes` + capability gating | `readonly.rs` & `host.spec.ts` verify probes never auto-run on snapshot and real `multilink-core` outputs populate UI safely. |
| **DG-02** | Supported + Mocked | Structured severity-filtered redacted logs & error banners | Logs filter cleanly by `all`/`warn`/`error` (`DiagnosticsScreen.tsx`). |
| **DG-03** | Supported | Diagnostic bundle export preview, redaction coverage & clipboard Copy feedback | `redact.rs` & `host.spec.ts` verify scrubbing of keys, PSKs, tokens, auth headers, URL creds, MACs, IPs, LUIDs, `{GUID}`s, PnP identifiers/parent-chain details, SSIDs, usernames, personal names, secret paths, Unicode & malformed JSON; `desktop.spec.ts` verifies Copy confirmation & error fallback. |

### Privileged Stage B (Real Windows Bonding)

| Case ID | Category | Scenario | Expected Assertions & Status |
|---|---|---|---|
| **L3-B1** | **Blocked (G3/G4)** | Real `multilinkd` Wintun adapter creation, `/1`+`/32` routes, DNS/IPv6 filters, two-phone bonding, <2 min new-user setup | **NOT RUN** — blocked until **Gate G3** (signed Wintun & service install) and **Gate G4** (VPS + two physical USB-tethered phones) approvals. |

---

## 3. Release & Hardening Verification Suite

Run from `apps/desktop`:
```powershell
npm ci
npm run verify
npm run build:host -- -- --locked
npm run test:host
pwsh -NoProfile -File .\scripts\check-licenses.ps1
pwsh -NoProfile -File .\scripts\check-packaging.ps1
```
And from `apps/desktop/src-tauri`:
```powershell
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```
(Hosted CI also executes `cargo deny --locked check` and `bundle.spec.ts` proving `DEMO DATA` is excluded from production bundles.)
