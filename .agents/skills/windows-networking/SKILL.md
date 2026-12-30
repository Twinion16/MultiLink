---
name: windows-networking
description: Windows-specific MultiLink work (Win32 discovery/probes, Wintun, interface binding, routes/DNS/firewall, service/IPC) and G3 safety boundaries. Use when touching Windows APIs, adapter handling, Wintun integration, or Windows tests.
---

# Windows Networking (MultiLink)

Use for Windows-specific implementation, diagnosis and planning. **Current environment:** Windows 11 Pro 10.0.26200, x64, standard user (`IsAdmin=False`), Rust 1.100.0 MSVC. Read `PROJECT_STATE.md` for verified facts.

## Non-negotiable safety boundary (G3)

Do **not**, without an approved exact plan + explicit user consent, and never silently:

- download/install/load Wintun into the system or create/open an adapter;
- change routes (including `/1` or host routes), DNS, firewall rules, interface metrics, IPv6 settings, Wi-Fi/Ethernet config;
- install/start a Windows service, persistent startup task, driver or proxy;
- bind non-loopback sockets for a development server or expose a port;
- upload private discovery data or secrets.

You **may** write code/abstractions/mocks/isolated unprivileged tests and dry-run command templates; privileged execution is manual and consented at M4/G3.

The manual G3 test is `docs/G3_TEST_PLAN.md` with the program `multilink-g3` (ADR-0056). Never run it with `network-writer` outside of the approved virtual machine, never weaken its gate, and never write an approval file for the owners. After a change to its steps, copy the output of `cargo run -p multilink-g3 -- plan` into the plan.

## Existing M1 implementation facts

- `multilink-core` uses native Win32 APIs: `GetAdaptersAddresses`, `GetIfEntry2`, `GetIpForwardTable2`, PnP registry/device evidence, Winsock probes via `IP_UNICAST_IF`/`IPV6_UNICAST_IF`.
- `GAA_FLAG_INCLUDE_ALL_INTERFACES` exposes NDIS filter pseudo-interfaces; skip entries with `MIB_IF_ROW2.InterfaceAndOperStatusFlags` bit `0x02` or discovery over-reports adapters.
- `IP_UNICAST_IF`: IPv4 input is **network byte order**; `IPV6_UNICAST_IF`: IPv6 input is **host byte order**. Test both.
- Probes use literal IP targets only (no DNS resolution); external TCP timeouts can be transient (record honestly, retry).
- Read-only config/CLI overrides are in-memory for one invocation; no config file writes yet.
- Raw discovery/probe JSON includes MACs/private addresses; keep it under `%TEMP%`, extract redacted summaries and delete. Never commit raw snapshots.

## Future Windows integration rules (M4, behind G3)

- **Wintun:** pinned Wintun 0.14.1 official signed DLL (temp copy inspected in M0; not installed/vendored). Verify Authenticode + pinned SHA-256 before loading; vendor unmodified DLL with WireGuard LLC license text in notices; load from a protected path, never user-writable. Keep adapter GUID stable; close handle/remove adapter on disconnect; test crash/sleep/reboot recovery.
- **Packet I/O:** separate adapter/ring abstraction from portable engine. No packet corruption; clean shutdown; close rings/adapters before process exit; handle MTU/effective inner MTU (1400 default, 576 floor; outer IPv4 1280 → 1202, IPv6 1280 → 1182).
- **Paths:** create one UDP socket per path bound to the physical interface (not default route); do not assume a fixed number of devices/paths; disable `SIO_UDP_CONNRESET` on long-lived sockets; detect path loss/rebind; do not alter Wi-Fi/Ethernet settings.
- **Routes:** use `/1` routes (`0.0.0.0/1`, `128.0.0.0/1`) + `/32` server host routes, preserve the original default route, set owned metrics, journal state, reconcile on crash/startup, rollback cleanly. Never modify/delete routes not owned by MultiLink.
- **DNS/IPv6:** apply DNS only through owned adapter/settings with journal/rollback; IPv6 leak policy is proposed IPv4-first + explicit block; test with packet capture at M4/G3; never claim "no leaks" without capture evidence.
- **Service/IPC (M4):** `crates/multilinkd` (service) and `crates/multilink-control` (messages and pipe), ADR-0055. LocalSystem service, named-pipe IPC (not localhost TCP) for administrators and the installing user (by SID) with strict input validation; try changes with `multilinkd simulate CONFIG` and `multilink --simulation status`; never run a build with the feature `network-writer`; unprivileged CLI/UI cannot retrieve raw keys or run privileged commands without validation; crash-safe reconciliation.
- **Wintun/Win32 code isolation:** keep Windows-only code under `#[cfg(windows)]` or Windows modules; portable crates must still compile/test on non-Windows. Use minimal `windows-sys` features; avoid unsafe outside narrow wrappers and document invariants.

## Unprivileged testing/abstractions

- You may build mocks/dry-run planners/journal structures and test them without admin.
- Loopback TCP/UDP tests (including interface-bound loopback probes) are allowed unprivileged; clean up listeners/temp files.
- Do not create adapters or change system state in CI or automated tests.
- Before any manual privileged test: print exact commands/APIs, current state snapshot, expected changes, privileges, risks, rollback, verification; obtain explicit approval; record result and rollback in `PROJECT_STATE.md`.
