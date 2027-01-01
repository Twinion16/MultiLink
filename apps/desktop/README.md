# MultiLink Desktop (`apps/desktop`)

Windows 11 multi-WAN internet bonding desktop application built with **Tauri 2**, **React**, **TypeScript**, **Vite**, **Tailwind CSS v4**, **shadcn/ui** primitives (Radix UI + CVA), and **Lucide React**.

> **Honesty notice:** MultiLink is **NOT field-validated**. Release builds exclude **DEMO DATA** completely (`import.meta.env.DEV` only). On Windows, the Tauri host performs read-only adapter discovery, doctor checks, and on-demand interface-bound TCP probes via `multilink-core`, and communicates over named pipes (`multilink-control`) when `multilinkd` is running. No Wintun driver loading, route/DNS/firewall changes, Windows service installation, VPS deploy, or physical two-phone bonding runs without **Gate G3 / G4** approval.

## How to Start & Running Modes

1. **Production / Compiled Desktop Binary (Real Service Pipe, Default):**
   - Build host binary (or run Tauri dev): `npm run build:host -- -- --locked` → `src-tauri/target/debug/multilink-desktop.exe`.
   - Connects strictly to `\\.\pipe\MultiLink.Service` verifying `Owner::Service` (administrators / Windows service). Never silently falls back to simulation.
   - When `multilinkd` is not running, the banner displays **`LOCAL (READ-ONLY)`** with real Windows adapters discovered safely and all tunnel controls disabled.
2. **Explicit Simulation Mode (`--simulation`):**
   - Start `multilinkd simulate <config.toml>` in a separate terminal (creates an in-memory adapter; changes nothing in Windows).
   - Launch explicitly with the `--simulation` flag: `multilink-desktop.exe --simulation`.
   - Connects strictly to `\\.\pipe\MultiLink.Simulation` verifying `Owner::Me(current_user)` and displays a persistent **`SIMULATED`** banner.
3. **Browser UI Development Preview (`npm run dev`):**
   - Outside a Tauri runtime during development, defaults to `DemoBackendAdapter` (**`DEMO DATA`** banner). Stripped from production builds (`import.meta.env.DEV`).

## Connection States

The UI maps `multilink_control::State` 1:1 without inventing active connectivity:

| UI Badge | Pipe `State` | Meaning |
|---|---|---|
| `Disconnected` | `disconnected` | No tunnel running; session speed, RTT, and counters are `null` (`—`). `Connect` requests a fresh dry-run plan when service is reachable. |
| `Discovering` | `waiting_for_network` | Service waiting for eligible physical networks before handshake. `Cancel Connect` sends `Disconnect`. |
| `Handshaking` | `connecting` | Noise `IKpsk2` handshake/path setup in progress. Throughput stays `—` until confirmed `Connected`. `Cancel Connect` sends `Disconnect`. |
| `Connected` | `connected` | Authenticated session active; live uplink stats stream at `refresh_interval_ms` (or simulated under `--simulation`). |
| `Reconnecting` | `reconnecting` | Recovering after path/link interruption; displays observed `reconnect_attempts`. |
| `Disconnecting` | `disconnecting` | Tearing down session / rolling back changes. |
| `Error` | `last_error` / refused | Tunnel error surfaced with code and actionable hint; `Reset Session` invokes `Disconnect`. |
| `Backend Unavailable` | pipe unreachable / stale | Pipe lost or non-Tauri runtime. If a session may still be active, `Disconnect` stays available and stale speeds are hidden (`Last known` / `Telemetry stale` warning). |

## Five Screens & Unavailable Data

- **Overview (`OverviewScreen`):** Connection lifecycle state, aggregate Download / Upload / combined throughput (`null` -> `—` when unmeasured), active vs standby WAN count, proportional path share, server/crypto posture (`session_id`, `rtt_ms`, and `overhead_ppm` stay `—` until exposed by `multilink-control`, `CM-014`), stale-data warnings, path summary table, and severity-filtered recent events.
- **Connections (`ConnectionsScreen`):** Dynamic `N`-adapter cards (USB tether, Wi-Fi, Ethernet, Bluetooth, excluded virtual/loopback/tunnel), classifications, identities, duplicate-subnet warnings, search/category filters, and manual class overrides. When `local_preferences_only === true` (`multilink-control` v1 pipe) or service is stopped, `Use path`, `Backup`, and `Priority` stay disabled with a plain explanation (`client.toml`, `CM-013`).
- **Analytics (`AnalyticsScreen`):** Runtime-only session history (`[]` at startup; never seeded with demo speeds), `1m`/`5m`/`15m` windows, contiguous SVG polylines with explicit breaks on `null` gaps, reset-safe delta throughput, availability spans, and byte usage. Per-path `rx_bytes` and `download_bps` remain `—` (`CM-006`/`CM-014`), and `minimize_to_tray` / `reorder` stats remain honest when unavailable.
- **Settings (`SettingsScreen`):** Clearly separates (1) **Local UI preferences** (`theme` `dark`/`light`/`system`, `refresh_interval_ms` `500..=30000`, `auto_refresh_discovery` polling toggle; `minimize_to_tray` disabled & labeled `Not available yet`) persisted atomically in `%APPDATA%\org.multilink.desktop\preferences.json`, from (2) **Daemon & server config**, (3) **Cryptographic keys/PSKs** (DPAPI disabled until M4), and (4) **Per-path priorities/caps** (locked & refused with `NOT_IMPLEMENTED` via pipe, `CM-013`).
- **Diagnostics (`DiagnosticsScreen`):** On-demand `Discovery`, `Doctor` checks, and explicit-only interface-bound `TCP Probes` (`IP_UNICAST_IF` / `IPV6_UNICAST_IF`), structured severity-filtered redacted logs, live runtime capability flags, security posture summary, and `Export Redacted Bundle` (`ml_export_diagnostics_preview`) with preview, category list, clipboard Copy feedback, and JSON Download.

## Diagnostic Redaction & Security Posture

`ml_export_diagnostics_preview` scrubs sensitive fields before display or download:
- Cryptographic material: private keys, PSKs, `server_public_key`, tokens, `Authorization` headers (`Bearer`/`Basic`), `X-Api-Key`, URL userinfo and sensitive query/fragment parameters (`?token=`, `?access_token=`, `#refresh_token=`), 32-byte hex/base64 literals, `\secrets\` and `\keys\` paths.
- Network & device identifiers: MAC addresses, IPv4/IPv6/IPv4-mapped IPv6 literals, raw adapter `luid`/`adapter_luid`/braced `{GUID}` identifiers, PnP instance IDs (`PCI\...`, `USB\...`, `BTH\...`, `pnp_parent_chain` details), and `ssid`/`bssid` values (while keeping safe diagnostic labels like `pnp_bus`, `pnp_service`, semver, and probe latency readable).
- Personal identifiers & host paths: `username`, `personal_name`, `display_name`, `hostname`, `C:\Users\<name>` / `/home/<name>` (including spaces, escaped backslashes, escaped-quote JSON errors, compound `key=val` assignments, Unicode, and malformed JSON strings).

## Pre-Bonding Requirements, Limitations & Safe Troubleshooting

- **Before real multi-WAN bonding is possible:** OpenCode/owners must decide `CM-013`–`CM-015` (daemon config/telemetry IPC & loopback simulation policy), approve **Gate G3** (signed Wintun, `multilinkd` service installation, route/DNS/IPv6 policy), and approve **Gate G4** (Linux VPS + physical two-phone field validation).
- **Safe unprivileged troubleshooting:**
  1. Check the top banner (`LOCAL (READ-ONLY)` vs `SIMULATED` vs `BACKEND UNAVAILABLE`).
  2. Open **Diagnostics** → run **Discovery** and **Doctor** (read-only) to verify physical WAN interfaces and duplicate subnet warnings.
  3. Only click **Run Interface Probes** when testing interface-bound outbound TCP connectivity manually.
  4. Use **Export Redacted Bundle** to inspect what secrets/IDs were scrubbed before sharing diagnostics.

## Usability Notes

- **Every Connect requires confirmation:** Clicking **Connect** calls `ml_plan_connect`, displays selected paths, planned actions, mode badge (`Simulation Only` vs `Privileged Windows Service Plan`), warnings, and rollback summary; retrying after refusal always fetches a new single-use `plan_id`.
- **Cancel while connecting:** Clicking **Cancel Connect** during `Discovering` (`WaitingForNetwork`), `Handshaking` (`Connecting`), or `Reconnecting` sends `Disconnect`.
- **Keyboard & responsive support:** Full keyboard navigation, focus rings, screen-reader announcements, and dark/light/system themes across 320 px to 1280 px+.

## Verification Commands

```powershell
Set-Location C:\Users\Laptop\Projects\MultiLink\apps\desktop
npm ci
npm run verify
npm run build:host -- -- --locked
npm run test:host
pwsh -NoProfile -File .\scripts\check-licenses.ps1
pwsh -NoProfile -File .\scripts\check-packaging.ps1
```
