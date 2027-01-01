# MultiLink Desktop (`apps/desktop`)

Windows 11 multi-WAN internet bonding desktop application built with **Tauri 2**, **React**, **TypeScript**, **Vite**, **Tailwind CSS v4**, **shadcn/ui** primitives (Radix UI + CVA), and **Lucide React**.

> **Honesty notice:** Release builds strip **DEMO DATA** completely (`import.meta.env.DEV` only). On Windows, the Tauri host performs real read-only adapter discovery, doctor checks, and manual interface-bound TCP probes via `multilink-core`, and communicates over named pipes (`multilink-control`) when `multilinkd` is running. No Wintun driver loading, route/DNS/firewall mutation, or field multi-WAN throughput is active without Gate G3/G4 approval.

## Directory Structure

- `src/contracts/` — Typed TypeScript backend contract & runtime validators matching `multilink-core` and `multilink-control`.
- `src/adapters/` — `BackendAdapter` interface, `TauriIpcAdapter`, and dev-only `DemoBackendAdapter`.
- `src/components/ui/` — Accessible shadcn/ui primitives (Button, Badge, Card, Dialog, Switch, Select, Tabs, Tooltip, Input).
- `src/components/charts/` — Responsive SVG visualizations + keyboard-accessible slider cursors separating missing (`null`) telemetry gaps.
- `src/screens/` — Five primary views: `OverviewScreen`, `ConnectionsScreen`, `AnalyticsScreen`, `SettingsScreen`, `DiagnosticsScreen`.
- `src-tauri/` — Least-privilege Tauri 2 host (`readonly.rs`, `control.rs`, `prefs.rs`, `redact.rs`, `ipc.rs`, `model.rs`).
- `tests/` — Vitest unit/contract tests (`tests/unit/`), Playwright E2E suite (`tests/e2e/`), CSP bundle smoke (`tests/smoke/bundle.spec.ts`), and real compiled-executable smoke tests (`tests/smoke/host.spec.ts`).

## Running Modes

- **Default Tauri host (`SERVICE_PIPE`):** Connects to `\\.\pipe\MultiLink.Service` expecting `Owner::Service` (administrators/service). When the service is stopped, displays **`LOCAL (READ-ONLY)`** with real Windows adapters discovered safely and all tunnel controls disabled.
- **Explicit simulation (`--simulation`):** Run `multilinkd simulate <config>` and launch `multilink-desktop.exe --simulation`. Connects strictly to `\\.\pipe\MultiLink.Simulation` (`Owner::Me`), shows a prominent **`SIMULATED`** banner, and never silently switches between service and simulation pipes.
- **Dev browser preview (`npm run dev`):** Defaults to **DEMO DATA** only when running outside Tauri during development.

## Desktop Preferences & Read-Only Daemon Settings

- `Settings` persists **only desktop UI preferences** (`theme`, `refresh_interval_ms` in `500..=30000`, `minimize_to_tray`, `auto_refresh_discovery`) to `%APPDATA%\org.multilink.desktop\preferences.json`. `auto_refresh_discovery` controls background adapter polling (it still loads once when no list exists, and manual refresh always works). `minimize_to_tray` is kept in saved files for compatibility, but no tray exists yet so its switch is disabled and marked **Not available yet**.
- `multilink-control` provides only `Status`, `Plan`, `Connect`, and `Disconnect`. Server endpoint, Noise keys/PSK, scheduling policy, MTU, IPv6 policy, adapter overrides, and per-path limits/priorities cannot be read or written from the UI and are locked as **Unavailable** (rendered as `null` / `"—"` / disabled with a plain-language notice) until OpenCode adds settings IPC commands (`CONTRACT_MISMATCHES.md` `CM-013`).

## Redacted Diagnostics & Privacy

- `Export Redacted Bundle` (`ml_export_diagnostics_preview`) previews sanitized JSON inside a modal before copying/saving, scrubbing keys, PSKs, tokens (including quoted assignments), MAC addresses, IPv4/IPv6 addresses even inside longer text (lists, arrows, URLs, ports), raw PnP serials, and Windows user paths (`C:\Users\<name>`, including spaces and escaped forms) without crashing on multi-byte text.
- Verified labeled screenshots live under `docs/screenshots/` (`DEMO DATA`, local/unavailable, and `[REDACTED_*]` fixtures only — never raw MACs, public IPs, personal names, or keys).

## Usability Notes

- **Every Connect requires confirmation:** Clicking **Connect** always calls `ml_plan_connect` first and presents planned changes; retrying after a failure always fetches a fresh plan (`plan_id` is single-use).
- **Cancel while connecting:** Clicking **Cancel Connect** during `WaitingForNetwork` (`discovering`) or `Connecting` sends `Disconnect` cleanly.
- **Keyboard & contrast:** All navigation buttons, filters, switches, dialogs, and chart sliders (`ArrowLeft`/`ArrowRight`/`Home`/`End`) work with keyboard navigation across dark and light themes at 320 px through 1280 px+.
- **Missing metrics stay `—`:** Before two counter samples (`>= 50 ms`) arrive or on per-path downloads (not yet exposed by `multilink-control`), throughput displays `—` (`TX ... (RX —)`) instead of fabricated zeros.

## Verification Commands

```powershell
Set-Location C:\Users\Laptop\Projects\MultiLink\apps\desktop
npm ci
npm run verify
npm run build:host -- -- --locked
npm run test:host
pwsh -NoProfile -File .\scripts\check-licenses.ps1
```
