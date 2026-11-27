# M1 — Windows Network Discovery CLI

**Status:** First implementation complete (2026-11-27)  
**Safety:** Read-only. No Wintun, no adapter creation, no route/DNS/firewall/proxy changes.

## Commands

```powershell
# Human-readable discovery
cargo run -p multilink-cli -- discover

# Machine-readable discovery
cargo run -p multilink-cli -- discover --json

# Environment/prerequisite checks
cargo run -p multilink-cli -- doctor
cargo run -p multilink-cli -- doctor --json
```

## What `discover` reports

- Adapters: name, description, ifIndex, LUID placeholder, MAC, status, type, IPv4/IPv6 addresses + prefixes, gateways, DNS, interface metrics, MTU, link speed, counters.
- Classification with evidence: Wi-Fi, Ethernet, USB tether, Bluetooth, virtual, loopback, tunnel, other.
- Routes and default routes (IPv4/IPv6).
- Warnings (e.g., duplicate USB tether subnet, tunnel present).

## What `doctor` checks

- `rustc`, `cargo`, `rustfmt`, `clippy`, `git`, `vswhere`.
- Adapter/default route presence.
- Tunnel/VPN adapter warning.
- USB tether count warning (M1 characterization needs two phones).

## Implementation note

M1 currently uses read-only PowerShell cmdlets (`Get-NetAdapter`, `Get-NetIPConfiguration`, `Get-NetIPInterface`, `Get-NetRoute`, `Get-NetAdapterStatistics`) for reliable field coverage on Windows 11. A follow-up should replace/augment this with `GetAdaptersAddresses` + `GetIfEntry2` for direct Win32 evidence as planned in `IMPLEMENTATION_PLAN.md`.

## Tests

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Current automated tests cover classification, JSON parsing helpers, link-speed parsing, doctor report serialization, and a Windows discovery smoke test.