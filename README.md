# MultiLink

**System-wide multipath internet bonding for Windows 11.**

[![CI](https://github.com/Twinion16/MultiLink/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Twinion16/MultiLink/actions/workflows/ci.yml)
[![M2 Protocol Fuzzing](https://github.com/Twinion16/MultiLink/actions/workflows/m2-fuzz.yml/badge.svg?branch=main)](https://github.com/Twinion16/MultiLink/actions/workflows/m2-fuzz.yml)
[![M4 packet layer](https://github.com/Twinion16/MultiLink/actions/workflows/m4-windows.yml/badge.svg?branch=main)](https://github.com/Twinion16/MultiLink/actions/workflows/m4-windows.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)
[![Rust 1.100.0](https://img.shields.io/badge/rust-1.100.0-orange.svg)](rust-toolchain.toml)

MultiLink is an open-source engineering project building system-wide internet bonding for Windows 11. It is designed to combine multiple independent internet connections — Wi-Fi, Ethernet, and USB-tethered phones — into one virtual network interface so ordinary applications use their combined capacity without modification. The architecture uses a Wintun Layer-3 adapter on Windows, an encrypted UDP multipath tunnel built on Noise `IKpsk2`, and a Linux TUN/NAT aggregation server.

> [!IMPORTANT]
> **Development status: engineering prototype, not field-validated and not ready for general use.**
> The protocol core, simulator, Linux aggregation server, Windows client engine, service simulation and desktop UI are implemented and covered by tests. However, **no privileged Windows networking change has run on a real machine, no public server has been deployed, and no two-phone field test has been performed**. Wintun adapter creation, route/DNS/firewall changes and installation as a Windows service are gated behind **G3**; VPS deployment, public UDP exposure and field testing are gated behind **G4**; installers, signing and public releases are gated behind **G5**. All performance results so far are **simulated** or **local**, never **field** measurements.

---

## Contents

- [How MultiLink works](#how-multilink-works)
- [Architecture](#architecture)
- [Project status](#project-status)
- [What exists today](#what-exists-today)
- [Quick start](#quick-start)
- [Verification and evidence](#verification-and-evidence)
- [Not implemented yet and known limits](#not-implemented-yet-and-known-limits)
- [Repository layout](#repository-layout)
- [Documentation](#documentation)
- [Contributing](#contributing)
- [Security](#security)
- [License](#license)

## How MultiLink works

Windows normally selects one default route per flow. Connecting two phones by USB tethering adds adapters, but it does not add their bandwidth to the same connection: NIC teaming is intended for ports on the same Layer-2 network, and MPTCP is not part of the native Windows TCP/IP stack.

MultiLink takes a userspace Layer-3 tunnel approach:

1. A **Wintun virtual adapter** gives Windows one interface for the tunnel traffic (`10.77.0.2/24` in the planned v1 layout). *Gated behind G3; not yet run on real Windows.*
2. The **client engine** encrypts each IPv4 packet, assigns it a session sequence number, and schedules it across the available UDP paths.
3. Each **path** is a UDP socket bound to a specific physical adapter, so its traffic leaves through the intended internet connection.
4. A **Linux aggregation server** authenticates packets, reassembles them in order, and forwards traffic through a TUN interface (`multilink0`, `10.77.0.1/24`) with NAT.
5. Return traffic is encrypted and scheduled back across the same session's paths.

Packets are scheduled per packet, not per connection, so a single TCP flow can use capacity from several links and survive a path failure without dropping the session. The tunnel data plane itself is unreliable: MultiLink does not retransmit lost packets, leaving loss recovery to TCP.

## Architecture

```mermaid
flowchart LR
  subgraph W["Windows 11 laptop"]
    APP["Applications"] --> WINTUN["Wintun adapter<br/>10.77.0.2/24<br/>G3-gated, never run"]
    WINTUN --> CLIENT["multilink-client + multilink-engine<br/>session · scheduler · reorder · crypto"]
    CLIENT --> P0["Path 0<br/>interface-bound UDP"]
    CLIENT --> P1["Path 1<br/>interface-bound UDP"]
    CLIENT --> PN["Path N<br/>dynamic path set"]
    UI["Desktop UI / multilink CLI"] <--> IPC["Local named-pipe IPC<br/>multilink-control"]
    IPC <--> DAEMON["multilinkd<br/>simulate works today; service G3-gated"]
    DAEMON --> CLIENT
  end

  P0 --> NET["Internet"]
  P1 --> NET
  PN --> NET
  NET --> SERVER["multilink-server on Linux<br/>UDP 51820 · TUN/NAT<br/>tested locally only"]
  SERVER --> NET2["Internet"]

  classDef gated fill:#f6f6f6,stroke:#999,stroke-dasharray:4 3;
  class WINTUN,DAEMON gated;
```

Dashed components are gated behind **G3** and have not run on real Windows. The Linux server has been verified only in local loopback, WSL2 and network-namespace environments, not on a public VPS. The path set is configurable and has no product-level device cap; the draft v1 wire format currently provides 8 path IDs per session (`MAX_PATHS = 8`), which is a protocol constraint slated for review.

See [ARCHITECTURE.md](ARCHITECTURE.md) for components, data flow and process model, and [docs/PROTOCOL.md](docs/PROTOCOL.md) for the wire protocol.

## Project status

MultiLink is developed against explicit approval gates:

| Gate | Scope | Status |
|---|---|---|
| **G0** | Architecture, protocol direction, license and milestone plan | **Approved** 2026-11-24 |
| **G1** | Rust toolchain and MSVC Build Tools / Windows SDK | **Complete** 2026-11-27 |
| **G2** | Read-only network discovery and reachability probes | **Complete** 2026-11-24 |
| **G3** | Wintun adapter, routes, DNS, firewall filters, Windows service | **Pending** — code written behind off-by-default features; simulated/compiled only |
| **G4** | VPS spend, public UDP exposure, physical two-phone field test | **Pending** — no public server, no field test |
| **G5** | Release artifacts, code signing, public distribution | **Pending** — M7 not started |

| Milestone | Current state |
|---|---|
| **M0** Research and architecture | Approved at G0. |
| **M1** Discovery CLI | Implementation complete and locally verified (read-only discovery, `doctor`, interface-bound probes, PnP evidence, overrides). Two-phone USB-tether characterization is still pending. |
| **M2** Protocol core and simulator | Wire codec, Noise `IKpsk2` handshake, replay protection, bounded reorder, WDRR scheduler, deterministic simulator, property tests, Noise test vector and fuzz smoke tests in CI. Partial secret zeroization; full independent MultiLink wire interoperability and complete `snow` state wiping remain open. |
| **M3** Real networking | Linux TUN/NAT server and portable client/server session engine implemented and verified **local** (real UDP loopback, WSL2 Windows↔Linux integration, Linux network namespaces with emulated links). No real VPS yet. |
| **M4** Windows integration | Wintun wrapper, protected journal, plan/apply/rollback, routes/DNS/filter code, service and G3 test harness are written, compiled and simulated; **never run on real Windows** (needs G3). |
| **M5** Deployment and field validation | Failover shortcuts, path-address validation, delay-jump handling, systemd deployment files, server guide and G4 test plan exist; results are **simulated** or **local**. No real server or phone test yet (needs G4). |
| **M6** Desktop application | Tauri 2 + React UI wired to read-only discovery/probes and the local control pipe, with explicit simulation mode, local preferences, runtime analytics and redacted diagnostics export. Real privileged connect waits on G3/G4; M6 is **not formally closed**. |
| **M7** Hardening, installer and release | Not started (needs G5). |

Current status, fixed bugs and known limits are tracked in [PROGRESS.md](PROGRESS.md); verified environment and historical evidence are in [PROJECT_STATE.md](PROJECT_STATE.md).

## What exists today

### Protocol and simulation

- **`multilink-proto`** (`crates/multilink-proto`) — protocol v1 wire codec; Noise `IKpsk2_25519_ChaChaPoly_BLAKE2s` handshake via `snow` 0.10.3 with mandatory 32-byte PSK; AEAD session transport; 4096-bit replay window committed only after successful decryption; bounded reorder buffer (5 ms default gap timeout, 64 ms maximum, 200 ms maximum hold, 4096 packets / 32 MB limits); WDRR scheduler with `balanced`, `throughput`, `latency`, `failover` and `redundant` policies; partial zeroization for MultiLink's own secret types. Includes deterministic unit tests, property tests (fixed seed `0x4D756C74694C696E`, 64 cases by default), Criterion benchmarks and an independent published Noise cipher-suite vector test.
- **`multilink-sim`** (`crates/multilink-sim`) — seeded virtual-clock simulator with virtual delay, loss, bandwidth, reordering and outages. Twelve scenarios (`SIM-001`–`SIM-012`) pass all 92 checks with the default seed. Every report is explicitly labeled **simulated**.
- **`multilink-engine`** (`crates/multilink-engine`) — portable client/server session state machines: handshake orchestration, multi-path registration (`PATH_HELLO`/`PATH_ACK`/`PATH_CLOSE`), heartbeats and PONG feedback, path liveness and failover, path-address validation, reconnect, rate limits, redundant copies, and nonblocking real-UDP wrappers (`UdpClient`/`UdpServer`). Verified with real UDP loopback tests and local integration tests.
- **`fuzz`** (`fuzz/`) — six `cargo-fuzz` targets (`fuzz_packet_codec`, `fuzz_handshake`, `fuzz_transport`, `fuzz_replay`, `fuzz_reorder`, `fuzz_scheduler`) run for 30 seconds each in CI.

### Server, client and Windows integration

- **`multilink-server`** (`crates/multilink-server`) — Linux aggregation server with TUN interface, nftables NAT rules, UDP 51820, TOML configuration, client allowlist, limits, JSON status file, key/PSK generation and structured redacted logs. systemd units and an install/update/rollback script live in `deploy/linux/`. Verified **local** with real UDP loopback tests, WSL2 client↔server tests, and ten network-namespace tests (including real systemd and nftables) on Linux CI. Full operator guide: [docs/LINUX_SERVER_GUIDE.md](docs/LINUX_SERVER_GUIDE.md).
- **`multilink-client`** (`crates/multilink-client`) — Windows client configuration, machine-scoped DPAPI-encrypted secret files with restrictive ACLs (`client.key.dpapi`, `psk.dpapi`), adapter discovery, interface-bound sockets and reconnect behavior. Tested with a fake device and loopback UDP, plus opt-in local Windows↔Kali WSL2 integration tests (`crates/multilink-client/tests/windows_linux_wsl.rs`) that exercise real kernel TUN delivery, two separately bound UDP sockets, replay rejection, failover/recovery and restart reconnection.
- **`multilink-windows`** (`crates/multilink-windows`) — Windows integration layer: Wintun FFI wrapper, protected journal, connection plan/apply/rollback, routes, DNS and temporary leak-blocking filters, plus a simulated device for tests. Features `wintun` and `network-writer` are **off by default**; code that changes Windows settings is compiled and Clippy-checked in CI but **never executed**.
- **`multilink-g3`** (`crates/multilink-g3`) — manual G3 virtual-machine test harness and 15-step test plan ([docs/G3_TEST_PLAN.md](docs/G3_TEST_PLAN.md)). The harness refuses to run outside an approved test VM unless an approval file (naming both owners, the VM ID, the binary SHA-256 and allowed steps, at most 24 hours old) is present; it has never been run.
- **`multilink-control`**, **`multilinkd`** and service CLI commands — local named-pipe control protocol (length-prefixed JSON v1 with version mismatch checks) and pipe-owner ACL checks, with requests `Status`, `Plan`, `Connect` and `Disconnect`. `multilinkd simulate <config>` runs the real client/engine over real UDP without creating an adapter or changing anything in Windows. `multilink status`, `connect` and `disconnect` control either the installed service or, with `--simulation`, the simulator. The real Windows service entry point is compiled only with the off-by-default `network-writer` feature and has never been installed or run.
- **`multilink-core`** and **`multilink-cli`** — read-only Windows adapter/route/DNS discovery (`GetAdaptersAddresses`, `GetIfEntry2`, `GetIpForwardTable2`), evidence-bearing adapter classification (PnP bus/service/parent evidence plus manual overrides), `doctor` prerequisite checks, and interface-bound IPv4/IPv6 TCP probes (`IP_UNICAST_IF` / `IPV6_UNICAST_IF`, literal IP targets only). These commands run as a standard user and change no system state.

### Desktop application and fuzzing

- **`apps/desktop`** — Tauri 2 + React 19 + TypeScript + Vite + Tailwind CSS v4 desktop application with five screens: Overview, Connections, Analytics, Settings and Diagnostics. In production it reads local Windows adapters safely and shows `LOCAL (READ-ONLY)` when no MultiLink service is running; `--simulation` attaches explicitly to `multilinkd simulate` with a persistent `SIMULATED` banner; the browser dev preview uses synthetic `DEMO DATA` that is stripped from release builds. Local UI preferences are stored in `%APPDATA%\org.multilink.desktop\preferences.json`; diagnostics export is redacted and previewed before download. Real tunnel control, daemon config/secret IPC and several live metrics remain unavailable pending G3/G4 and contract work (`CM-013`–`CM-015`); see [apps/desktop/README.md](apps/desktop/README.md) and [docs/UI_BACKEND_CONTRACT.md](docs/UI_BACKEND_CONTRACT.md).
- **Fuzzing** — the `M2 Protocol Fuzzing` workflow builds and runs six protocol fuzz targets on Ubuntu with pinned nightly Rust and `cargo-fuzz`. This is short smoke coverage, not a long soak or exhaustive audit.

## Quick start

### Prerequisites

- **Windows 11 x64** with Visual Studio Build Tools (C++ workload) and the Windows SDK for the workspace builds.
- **Rust 1.100.0** — pinned in `rust-toolchain.toml`; `rustfmt` and `clippy` components are used by CI.
- **Node.js 24+ / npm** for the desktop application.
- **Linux** (for the server and its ignored integration tests) with Rust 1.100.0; the deployment guide assumes Debian 13 with systemd 250+, nftables and a public IPv4 address.

No administrator rights are needed for the default build, tests, read-only CLI commands or desktop UI.

### Build and test the workspace

```powershell
git clone https://github.com/Twinion16/MultiLink.git
cd MultiLink

cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pwsh -NoProfile -File scripts/check-licenses.ps1
cargo run -q -p multilink-sim -- run-all
```

The simulator command prints a **simulated** summary and exits non-zero if any scenario check fails. Use `--json` for machine-readable reports, and `cargo bench -p multilink-proto --bench proto_bench` for the Criterion microbenchmarks.

### Read-only Windows discovery and probes

```powershell
cargo run -p multilink-cli -- discover --json
cargo run -p multilink-cli -- doctor --json
cargo run -p multilink-cli -- probe --interface WiFi --timeout-ms 3000 --json
```

`discover --json` output contains local adapter details including MAC and private addresses; do not commit raw output. `probe` performs outbound TCP connections to the selected literal-IP targets (default `1.1.1.1:443` and `[2606:4700:4700::1111]:443`). See [docs/M1_DISCOVERY.md](docs/M1_DISCOVERY.md) for command details, exit codes and overrides.

### Desktop application

```powershell
cd apps/desktop
npm ci
npx playwright install chromium
npm run verify
npm run build:host -- -- --locked
npm run test:host
```

- **Installed-service mode (default):** the desktop host reads local adapters through `multilink-core` and connects to the local named pipe when `multilinkd` is available. Without a running service it displays `LOCAL (READ-ONLY)` and keeps tunnel controls disabled.
- **Explicit simulation mode:** run `cargo run -p multilinkd -- simulate <config.toml>` in one terminal, then launch the built `multilink-desktop.exe --simulation`. The server connection uses real UDP, but no adapter or Windows network setting is created; the UI shows a persistent `SIMULATED` banner.
- **Browser development preview:** `npm run dev` uses synthetic `DEMO DATA` and is available only during development.

Creating client secrets and checking a configuration on Windows:

```powershell
cargo run -p multilinkd -- new-key client.key.dpapi
# Reads the server's PSK from standard input and stores it encrypted with DPAPI:
cargo run -p multilinkd -- import-psk psk.dpapi
cargo run -p multilinkd -- check client.toml
cargo run -p multilinkd -- simulate client.toml
```

Start from [crates/multilink-client/client.example.toml](crates/multilink-client/client.example.toml). The simulated daemon still sends real UDP packets to the configured server; it only omits the Wintun adapter and all Windows network changes.

### Linux server

```sh
cargo build --release --locked -p multilink-server

./target/release/multilink-server new-key server.key    # prints the server public key
./target/release/multilink-server new-psk psk.key
cp crates/multilink-server/server.example.toml server.toml
# Edit server.toml: private_key_file, psk_file, listen address, and each [[client]] key/address.
./target/release/multilink-server check server.toml
```

Before running the server, create the NAT/forwarding rules with `scripts/linux/server-network.sh` or install the systemd units with `deploy/linux/install.sh`. `multilink-server run server.toml` requires Linux and `CAP_NET_ADMIN`. The deployment guide ([docs/LINUX_SERVER_GUIDE.md](docs/LINUX_SERVER_GUIDE.md)) is intended for a later, approved deployment and has **not** been used on a real server.

**Do not expose a server on a public address before G4 approval.** There is no public server deployment yet, and the field test plan ([docs/G4_TEST_PLAN.md](docs/G4_TEST_PLAN.md)) lists the review and decision items required first.

The Linux integration tests run in isolated network namespaces and need root. CI runs them on `ubuntu-latest`; if you run them locally, do so only on a Linux machine or disposable VM:

```sh
sudo modprobe -a tun sch_netem nf_tables
MULTILINK_TEST_SYSTEMD=1 cargo test --release -p multilink-server --test netns -- --ignored --nocapture
```

### WSL2 Windows↔Linux integration test (opt-in)

On a Windows machine with a local Kali/Debian WSL2 distribution and a Linux `multilink-server` binary available (for example built by the manual `linux-server-binary.yml` workflow), the local cross-platform test is opt-in:

```powershell
cargo test -p multilink-client --test windows_linux_wsl -- --ignored --nocapture --test-threads=1
```

It is ignored by default and has no effect on CI. See the test file for the environment variables it expects.

## Verification and evidence

MultiLink labels every result with one of three evidence levels, and documentation never presents one as another:

| Label | Meaning |
|---|---|
| **simulated** | Virtual clock and modeled links in `multilink-sim`; no real sockets or hosts. |
| **local** | Real code on one machine: loopback UDP, Linux network namespaces, or a single-PC WSL2 virtual switch. Not independent internet paths. |
| **field** | Real separate networks and devices. **No field result exists yet.** |

At `main` commit `18da222` (2027-01-02), the three workflows triggered on `main` all pass:

- **CI**
  - Windows: formatting, strict Clippy and **633 workspace tests** (5 ignored opt-in/manual studies, including the WSL2 integration tests).
  - Linux: Clippy, workspace tests (excluding the Windows-only `multilink-core`/`multilink-cli`), and **10 network-namespace tunnel tests** covering TUN/NAT, emulated links, failover, restart recovery and systemd install/update/rollback; log redaction is covered by separate service tests.
  - License and dependency policy: license/notices audit for Windows and Linux targets plus `cargo-deny`.
  - Desktop UI: typecheck, **74 Vitest unit tests**, production build, **60 Playwright Chromium end-to-end tests**, and **2 CSP bundle smoke tests**; Tauri host: formatting, Clippy, **32 Rust tests** and a smoke test of the built executable; desktop license and dependency policy.
- **M2 Protocol Fuzzing**: all six fuzz targets run for 30 seconds each on Ubuntu.
- **M4 packet layer**: portable tests on Linux and a compile/Clippy-only check of the `wintun` and `network-writer` features on Windows x64 (never executed).

Additional **local** and **simulated** evidence:

- **Simulator:** 12/12 scenarios and 92/92 checks pass for the default seed; all reports carry `simulated=true` and the label **simulated**. Known accounting and tuning caveats are recorded in [TEST_STRATEGY.md](TEST_STRATEGY.md).
- **Linux server in local network namespaces** ([docs/M3_LOCAL_TEST_REPORT.md](docs/M3_LOCAL_TEST_REPORT.md)): the real server creates its TUN device and forwards with NAT; one TCP connection across two emulated links (50 Mbps and 20 Mbps) delivered 50.6–60.1 Mbps upload and 48.1–57.9 Mbps download, above the 45.6 Mbps TCP payload ceiling of the faster link alone. These are emulated links on one laptop (**local**, not an internet measurement).
- **Failover and delay-jump studies** ([PROGRESS.md](PROGRESS.md), [TEST_STRATEGY.md](TEST_STRATEGY.md)): emulated cut sweeps, path failure/recovery and delay-jump scenarios. They are **local** or **simulated**, never field.
- **Windows↔Kali WSL2 integration** (opt-in test): real Windows client code using DPAPI secrets and Win32 interface-bound sockets connected to a Linux server with a real `/dev/net/tun` interface, returned 6/6 kernel ICMP replies, split traffic 5/5 across two separately bound UDP sockets, detected replayed packets, survived blackholing one socket (failing over to the other and later recovering it), and reconnected across normal and abrupt server restarts. Both sockets share one Hyper-V virtual switch on one PC, so this is **local**, not independent uplinks.
- **Independent Noise vector:** a published `IKpsk2/ChaChaPoly/BLAKE2s` test vector passes. Full independent MultiLink wire interoperability has not been tested.

See [TEST_STRATEGY.md](TEST_STRATEGY.md) and [PROGRESS.md](PROGRESS.md) for commands, dates, commits and caveats behind each result.

## Not implemented yet and known limits

- **G3 — Windows privilege boundary.** Wintun loading, adapter creation, routes, DNS, firewall filters and Windows service installation have never run on a real machine. The code exists only behind the off-by-default `wintun` and `network-writer` features. Open review items W1–W4 and the G3 harness/plan must be checked by someone other than the author before G3 approval; the harness has never been executed.
- **G4 — no field validation.** There is no deployed VPS, no public UDP listener, no real internet aggregation throughput or failover measurement, and no two-phone USB-tether characterization. Simultaneous phone tethering and duplicate-subnet behavior are unverified. A first-arriving copied `PATH_HELLO` can occupy a new path candidate for about 5 seconds (finding B4b); the address-validation change needs independent review before any public exposure. Several decisions in [docs/G4_TEST_PLAN.md](docs/G4_TEST_PLAN.md), including ADR-0058, are still proposed for owner approval.
- **G5 — no release.** There is no installer, code-signing setup, public release, support policy or independent security audit. The security contact in [SECURITY.md](SECURITY.md) is a placeholder.
- **Protocol scope.** Draft v1 carries IPv4 packets; the proposed IPv6 block/carry policy is not implemented or tested, so an IPv4-only tunnel would leave IPv6 outside it until the Windows leak policy is implemented and verified. `MAX_PATHS = 8` is a v1 wire-format constraint, not a product cap; backend, configuration and UI must not add fixed device limits. There is no TCP fallback and no tunnel-level retransmission. A packet larger than a smaller path's MTU is dropped without an ICMP "fragmentation needed" message (path MTU discovery relies on the server's TCP MSS adjustment).
- **Crypto and secrets.** MultiLink's own key, PSK and configuration types wipe on drop, but opaque `snow` 0.10.3 handshake and transport state is not wiped; there is no `mlock` or crash-dump protection. Client secrets are DPAPI-encrypted and ACL-restricted on Windows; Linux server key files use `0600` permissions. No security audit has occurred.
- **Desktop contract gaps.** The desktop app supports read-only local discovery/probes, explicit simulation and local preferences. Daemon configuration/secret commands, per-path receive metrics and several settings remain unavailable (`CM-013`–`CM-015`; see [apps/desktop/docs/CONTRACT_MISMATCHES.md](apps/desktop/docs/CONTRACT_MISMATCHES.md)). Real connection control waits on G3/G4.
- **Known behavior limits.** With 20% loss on both links, the sender slows to roughly 3 of 20 Mbps in simulation. Delay jumps of 1 second or more are not improved by the RTT-jump handling. Fuzzing is short CI smoke coverage, not a long soak. Property tests are bounded and sampled, not exhaustive proofs.
- **Platform scope.** The client, discovery CLI and desktop host target Windows 11 x64; the aggregation server targets Linux. macOS is not supported.

## Repository layout

```text
crates/
  multilink-proto/     Wire codec, Noise handshake, transport, replay, reorder, WDRR scheduler
  multilink-sim/       Deterministic virtual-clock simulator and scenarios
  multilink-engine/    Portable client/server session state machines + UDP wrappers
  multilink-core/      Windows discovery, doctor checks, probes, shared config/types
  multilink-cli/       CLI binary "multilink"
  multilink-client/    Windows client config, DPAPI secrets, adapter-bound sockets
  multilink-server/    Linux TUN/NAT aggregation server and deployment example config
  multilink-windows/   G3-gated Wintun, journal, plan/apply/rollback, routes, DNS, filters
  multilink-g3/        Manual G3 VM test harness (never run)
  multilink-control/   Local named-pipe IPC messages and owner/ACL checks
  multilinkd/          Background service + unprivileged simulate daemon
  fuzz/                cargo-fuzz targets for protocol parsers and state
apps/desktop/          Tauri 2 + React 19 + TypeScript desktop application
  src-tauri/           Rust host: read-only Windows data, pipe client, redaction/preferences
deploy/linux/          systemd units and install/update/rollback script
docs/                  Protocol, guides, test plans and local reports
scripts/               License audit, Linux NAT/firewall helper
.github/workflows/     CI, protocol fuzzing, packet-layer compile checks, server binary build
```

## Documentation

| Topic | Documents |
|---|---|
| Project direction | [PROJECT_VISION.md](PROJECT_VISION.md), [REQUIREMENTS.md](REQUIREMENTS.md), [NETWORKING_RESEARCH.md](NETWORKING_RESEARCH.md), [MILESTONES.md](MILESTONES.md), [IMPLEMENTATION_PLAN.md](IMPLEMENTATION_PLAN.md) |
| Architecture and stack | [ARCHITECTURE.md](ARCHITECTURE.md), [TECH_STACK.md](TECH_STACK.md), [DECISIONS.md](DECISIONS.md), [docs/PROTOCOL.md](docs/PROTOCOL.md) |
| Status and evidence | [PROGRESS.md](PROGRESS.md), [PROJECT_STATE.md](PROJECT_STATE.md), [TEST_STRATEGY.md](TEST_STRATEGY.md), [HANDOVER.md](HANDOVER.md), [AGENTS.md](AGENTS.md) |
| Security | [SECURITY.md](SECURITY.md), [THREAT_MODEL.md](THREAT_MODEL.md) |
| Discovery (M1) | [docs/M1_DISCOVERY.md](docs/M1_DISCOVERY.md), [docs/M1_PHONE_TEST_PLAN.md](docs/M1_PHONE_TEST_PLAN.md) |
| Linux server | [docs/LINUX_SERVER_GUIDE.md](docs/LINUX_SERVER_GUIDE.md), [docs/M3_LOCAL_TEST_REPORT.md](docs/M3_LOCAL_TEST_REPORT.md), [deploy/linux/](deploy/linux), [crates/multilink-server/server.example.toml](crates/multilink-server/server.example.toml) |
| Windows client and G3 | [crates/multilink-client/client.example.toml](crates/multilink-client/client.example.toml), [docs/G3_TEST_PLAN.md](docs/G3_TEST_PLAN.md), [docs/APPROVAL_PLANS.md](docs/APPROVAL_PLANS.md) |
| Field validation (G4) | [docs/G4_TEST_PLAN.md](docs/G4_TEST_PLAN.md) |
| Desktop app | [apps/desktop/README.md](apps/desktop/README.md), [apps/desktop/docs/PACKAGING.md](apps/desktop/docs/PACKAGING.md), [apps/desktop/docs/CONTRACT_MISMATCHES.md](apps/desktop/docs/CONTRACT_MISMATCHES.md), [docs/UI_BACKEND_CONTRACT.md](docs/UI_BACKEND_CONTRACT.md), [screenshots](apps/desktop/docs/screenshots) |

## Contributing

Changes are made through pull requests against `main` with green CI. Update [PROGRESS.md](PROGRESS.md) with every pull request and keep the other living documents in sync when behavior, wire format, tests or decisions change. Every result must carry its evidence label (**simulated**, **local** or **field**), and privileged Windows, public-server or release work must stay behind the G3/G4/G5 approval process. Shared engineering rules and safety boundaries are in [AGENTS.md](AGENTS.md); resume notes are in [HANDOVER.md](HANDOVER.md).

## Security

Do not report security issues in public GitHub issues. See [SECURITY.md](SECURITY.md) for the reporting policy, key handling and privilege model. The repository has no public release and no configured private security contact yet; the placeholder address in `SECURITY.md` must be replaced before any release.

## License

MultiLink's own code is licensed under **MIT OR Apache-2.0** (see [LICENSE-MIT](LICENSE-MIT) and [LICENSE-APACHE](LICENSE-APACHE)), with **MultiLink contributors** recorded as the provisional copyright holder. Third-party dependencies are inventoried in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and checked by `scripts/check-licenses.ps1` in CI. The repository currently bundles no Wintun binary; any later signed Wintun distribution remains under its own prebuilt-binary terms (see [TECH_STACK.md](TECH_STACK.md) and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)).
