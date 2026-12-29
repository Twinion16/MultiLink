# MultiLink Desktop (`apps/desktop`)

Windows 11 multi-WAN internet bonding desktop UI shell built with **Tauri 2**, **React**, **TypeScript**, **Vite**, **Tailwind CSS v4**, **shadcn/ui** primitives (Radix UI + CVA), and **Lucide React**.

> **Honesty notice:** This frontend shell runs against a replaceable `BackendAdapter` abstraction defined in [`docs/UI_BACKEND_CONTRACT.md`](../../docs/UI_BACKEND_CONTRACT.md). In browser preview and until OpenCode wires `multilink-core` and the M3/M4 `multilinkd` service IPC into `src-tauri`, live hardware control is **unavailable** and simulated scenarios are explicitly labeled **DEMO DATA**.

## Directory Structure

- `src/contracts/` — Typed TypeScript backend contract matching `multilink-core`, `multilink-proto`, and M3/M4 IPC specs.
- `src/adapters/` — Replaceable adapter interface (`BackendAdapter`), `DemoBackendAdapter` (scenario-driven simulated data), `TauriIpcAdapter` (real `@tauri-apps/api` bridge), and adapter registry.
- `src/components/ui/` — Reusable shadcn/ui-style accessible primitives (Button, Badge, Card, Dialog, Switch, Select, Tabs, Tooltip, Input).
- `src/components/charts/` — Custom responsive SVG visualizations (bandwidth, per-network throughput, latency, packet loss, availability timeline) + keyboard-accessible data tables.
- `src/screens/` — The five required views: `OverviewScreen`, `ConnectionsScreen`, `AnalyticsScreen`, `SettingsScreen`, `DiagnosticsScreen`.
- `src-tauri/` — Least-privilege Tauri 2 desktop shell scaffold ready for OpenCode backend wiring.
- `tests/unit/` — Vitest contract, formatting, and adapter unit tests.
- `tests/e2e/` — Playwright end-to-end tests covering navigation, keyboard accessibility, themes, connect/disconnect confirmation, unavailable backend mode, overrides, and redacted diagnostic export.

## Commands

```powershell
Set-Location C:\Users\Laptop\Projects\MultiLink-UI\apps\desktop
npm install
npm run dev          # Vite frontend dev server on http://127.0.0.1:1420
npm run typecheck    # TypeScript check
npm run test         # Vitest unit/contract tests
npm run build        # Production frontend build -> dist/
npm run test:e2e     # Playwright end-to-end suite
powershell -NoProfile -File .\scripts\verify-desktop.ps1
```

## Connecting the Rust Backend (OpenCode Integration Guide)

See [`docs/UI_BACKEND_CONTRACT.md`](../../docs/UI_BACKEND_CONTRACT.md) §6 for exact Tauri commands, events, capability permissions, and truthfulness/redaction rules.
