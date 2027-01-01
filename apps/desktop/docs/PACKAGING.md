# MultiLink Desktop Windows Packaging Preparation

- **Scope:** Desktop UI / Tauri 2 bundle readiness on `feat/m6-settings-diagnostics` (`apps/desktop/**`, synced with `origin/main` `6962447`)
- **Last checked:** 2027-01-01 (Windows 11 Pro build `10.0.26200`, `x86_64`)

---

## 1. What Is Prepared in This Repository

- **Bundle metadata & Windows targets ([`src-tauri/tauri.conf.json`](../src-tauri/tauri.conf.json)):**
  - `identifier`: `org.multilink.desktop`, `productName`: `MultiLink`, `version`: `0.1.0`
  - `bundle.targets`: `["nsis", "msi"]`
  - `bundle.publisher`: `"MultiLink contributors"` (provisional per `DECISIONS.md` ADR-0030)
  - `bundle.license`: `"MIT OR Apache-2.0"`, `bundle.category`: `"Utility"`
  - `bundle.windows.webviewInstallMode`: `{ "type": "downloadBootstrapper", "silent": true }`
  - WebView2 CSP: allows `'self'`, `ipc:`, and `http://ipc.localhost`
- **Multi-resolution Windows icon assets (`src-tauri/icons/`):**
  - Regenerated from [`src-tauri/icons/icon.svg`](../src-tauri/icons/icon.svg) via `tauri icon`:
    - `32x32.png`
    - `128x128.png`
    - `128x128@2x.png`
    - `icon.ico` (multi-size Windows icon)
- **Read-only prerequisite verifier ([`scripts/check-packaging.ps1`](../scripts/check-packaging.ps1)):**
  - Audits host toolchain, SDK, WebView2 runtime, desktop icons, NSIS/WiX caches, and backend/release blockers without modifying system state or downloading binaries.

---

## 2. Verified Present vs. Missing Windows Prerequisites

### Verified Present on Reference Machine
- **OS:** Windows 11 Pro `10.0.26200` x86_64
- **Microsoft Edge WebView2 Runtime:** `159.0.4402.78`
- **MSVC Build Tools:** Visual Studio Build Tools 2022 (`MSVC` detected by `tauri info`)
- **Rust toolchain:** `rustc 1.100.0` / `cargo 1.100.0` (`x86_64-pc-windows-msvc`, pinned in `rust-toolchain.toml`)
- **Windows SDK 10.0.26100.0 `signtool.exe`:** present under Windows Kits 10 `x64`
- **Node.js / Tauri CLI:** `node 26.3.0`, `@tauri-apps/api 2.13.0`, `@tauri-apps/cli 2.13.1`
- **Desktop production bundle (`dist/`):** builds cleanly via `npm run build` (`tsc -b && vite build`)

### Missing / Deferred Prerequisites (Do Not Auto-Install Unapproved)
1. **Deferred daemon settings IPC & Gate G3 Windows service packaging (`CM-013` / `M4` / `G3` blocker):**
   - `apps/desktop/src-tauri` now links `multilink-core` and `multilink-control` with a committed `apps/desktop/src-tauri/Cargo.lock` (all 12 `ml_*` commands are wired in `src-tauri/src/lib.rs`, with no `BACKEND_NOT_CONNECTED` stub commands; `ml_set_path_preference` and daemon/tunnel `ml_update_settings` patches explicitly return `NOT_IMPLEMENTED` until `CM-013` adds pipe config commands).
   - Final production installers must NOT ship or claim system-wide multi-WAN bonding while privileged `multilinkd` service installation, Wintun loading, and routing/DNS/firewall actions remain gated on **G3**.
2. **NSIS (`makensis`) and WiX Toolset (`candle` / `light` / `wix`):**
   - Neither is on `PATH` and `%LOCALAPPDATA%\tauri` does not currently exist cleanly on this machine.
   - Note: `tauri build` on Windows normally downloads Tauri's WiX/NSIS build tools on demand into `%LOCALAPPDATA%\tauri` unless system packages are preinstalled; pause before triggering unapproved downloads on offline/sandboxed machines.
3. **`VBSCRIPT` Windows optional capability (MSI only):**
   - Checking `Get-WindowsCapability -Online -Name 'VBSCRIPT*'` requires administrator elevation (`The requested operation requires elevation`).
   - Required by Tauri v2 only if building `.msi` via WiX (`targets` includes `"msi"`); NSIS (`.exe`) does not require `VBSCRIPT`.
4. **Code-signing certificate & legal publisher (`G5` release gate):**
   - No Authenticode code-signing thumbprint (`bundle.windows.certificateThumbprint`) or timestamp URL (`timestampUrl`) is configured yet.
   - Final copyright holder (`"MultiLink contributors"`, ADR-0030) and signing workflow require explicit **G5** approval before distribution (`AGENTS.md` §6).
5. **Wintun DLL & privileged Windows service packaging (`M4` / `G3` gate):**
   - Production installers will later need approved **G3** packaging rules for signed `wintun.dll` (pinned SHA-256) and `multilinkd` Windows service setup; the desktop UI binary itself remains unprivileged.

---

## 3. Verification Commands

```powershell
Set-Location C:\Users\Laptop\Projects\MultiLink-UI\apps\desktop
powershell -NoProfile -File .\scripts\check-packaging.ps1
npx --no-install tauri info
```

> **Note:** Do not run full installer packaging (`npm run tauri build`) for distribution while daemon settings IPC (`CM-013`), NSIS/WiX build tooling, code-signing (**G5**), and Windows service/Wintun deployment (**G3**) remain pending.
