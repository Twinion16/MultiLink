# TECH STACK — MultiLink

**Status:** Milestone 0 approved (G0); living document
**Last updated:** 2026-12-22
**Scope:** Languages, crates, platform APIs, build and test tooling, licensing.

Version numbers below were checked against crates.io and the Rust release channel on **2026-11-24**, unless a later verified status is noted. They are starting points, not a commitment to never upgrade. `Cargo.lock` pins the exact dependency graph for every build; the M1 implementation now uses Rust 1.100.0 per `rust-toolchain.toml`.

---

## 1. Selection principles

1. **One language for the data plane.** The protocol, client engine and server are Rust. This keeps packet parsing, cryptography and scheduling in one memory-safe codebase instead of duplicating logic across C, C# and TypeScript.
2. **No custom cryptography.** Use the Noise Protocol Framework through `snow`, with standard X25519, ChaCha20-Poly1305 and BLAKE2s.
3. **Official platform interfaces.** Wintun for the virtual adapter, IP Helper for discovery/routes, Windows named pipes for IPC, Linux TUN and nftables for the server.
4. **Small trusted computing base.** The privileged service owns only what needs privilege. The UI and CLI are unprivileged clients of a narrow IPC API.
5. **Boring, maintained dependencies.** Prefer crates with active maintenance, clear licenses and a history of security review. Avoid build scripts that download binaries at compile time.
6. **Testability without the network.** Protocol and scheduler logic must run under a deterministic simulator with a virtual clock. Windows APIs are isolated behind traits so most code is testable on Linux.
7. **License compatibility.** Own code is licensed as MIT OR Apache-2.0 (approved at G0). Dependencies must be compatible with that choice. GPL-only code is not linked.
8. **Local-first, VPS-ready.** The same server binary and configuration model run in WSL2, Docker and a VPS. Only endpoints, keys and firewall rules change.

---

## 2. Toolchain

| Component | Choice | Version / note |
|---|---|---|
| Language | Rust, edition 2024 | Stable **1.100.0** (2026-11-09 channel at time of check) |
| Windows target | `x86_64-pc-windows-msvc` | MSVC ABI; required for Wintun and Windows APIs |
| Linux target | `x86_64-unknown-linux-gnu`; optional `musl` | Server; `musl` for a portable static binary |
| C/C++ toolchain | Visual Studio 2022 Build Tools, MSVC v143 | **Installed/verified by G1 (2026-11-27):** Build Tools 17.14.45, MSVC 14.44.35207, cl 19.44.35230 |
| Windows SDK | Windows 11 SDK (10.0.26100 or newer) | **Installed/verified by G1:** 10.0.26100.0 |
| Frontend runtime | Node.js 26.3.0, npm 12.0.1 | Already installed; used only for the Tauri UI |
| Server dev environment | WSL2 Kali Linux, kernel 6.18.33.2 | `/dev/net/tun` and `ip tuntap` verified |
| Server deployment | Ubuntu 24.04 LTS or Debian 12 | Target VPS parity; same binary as WSL2 |
| Containers | Docker CLI 29.8.2 | Daemon currently stopped; optional for dev |
| Version control | Git 2.56.1 | Repository initialized 2026-11-27; initial commit `bcc910a` |

### 2.1 Rust components

```text
rustup default stable-x86_64-pc-windows-msvc
rustup component add rustfmt clippy llvm-tools-preview
```

`rust-toolchain.toml` pins Rust **1.100.0** with `rustfmt`, `clippy`, `llvm-tools-preview` and target `x86_64-pc-windows-msvc`, so a fresh checkout uses the same compiler/components. G1 installed it after checksum verification.

### 2.2 Why Rust

| Criterion | Rust | C/C++ | Go | C#/.NET | TypeScript |
|---|---|---|---|---|---|
| Memory safety in packet parsing | Strong | Manual | Strong | Strong | Strong |
| No GC pauses in data plane | Yes | Yes | GC, tunable | GC, tunable | GC |
| Windows API access | Excellent (`windows` crate) | Native | cgo / syscall | Native | Via native addons |
| Linux TUN/UDP server | Excellent | Excellent | Good | Good | Weak |
| Crypto ecosystem | `snow`, `boringtun`, `quinn` | OpenSSL/libsodium | Good | Good | Node crypto |
| Cross-platform single codebase | Yes | Yes | Yes | Yes | Server weak |
| Build complexity on Windows | Medium (MSVC) | Medium | Low | Low | Low |
| Compile time | Medium–high | Low | Low | Low | N/A |

Rust is selected for memory safety without a garbage collector and for a single protocol implementation shared by client and server. The main costs are the MSVC toolchain install and longer compile times; both are acceptable for a security-sensitive network daemon.

**Rejected as the primary language:** C/C++ (memory-safety risk in parsers and FFI), Go (GC and weaker Windows IP Helper ergonomics), C# (server portability and packet-path overhead), TypeScript (unsuitable for the data plane; used only in the UI).

---

## 3. Workspace layout

```text
MultiLink/
├─ Cargo.toml                     # workspace, resolver = "3"
├─ rust-toolchain.toml            # pinned stable + components
├─ crates/
│  ├─ multilink-core/             # config, errors, IDs, metrics, secret wrappers
│  ├─ multilink-proto/            # wire codec, Noise wrapper, replay, reorder, scheduler
│  ├─ multilink-sim/              # deterministic path/network simulator (dev-only)
│  ├─ multilink-discovery/        # Windows adapter/route enumeration + classification
│  ├─ multilink-client/           # client engine, path manager, Wintun, route/DNS
│  ├─ multilink-server/           # Linux UDP server, TUN, NAT integration
│  ├─ multilink-cli/              # discover/doctor/connect/status/logs
│  └─ multilinkd/                 # Windows service wrapper (M4+)
├─ apps/
│  └─ desktop/                    # Tauri 2 + frontend (M6)
├─ docs/
│  ├─ PROTOCOL.md
│  └─ diagrams/
├─ scripts/
│  ├─ dev-setup.ps1               # checks; prints install plan; never auto-elevates
│  ├─ server-setup.sh             # prints nftables/systemd changes; requires confirmation
│  └─ sim/                        # scenario definitions and result capture
├─ third_party/
│  └─ wintun/                     # unmodified signed DLL, LICENSE, SHA256SUMS
└─ tests/
   ├─ integration/                # client/server over real UDP
   └─ field/                      # recorded field plans and results
```

`multilink-proto` has no Windows or Linux dependency. It is `no_std`-friendly where practical and is the main target for property tests, fuzzing and simulation. Platform crates depend on it, never the reverse.

**Current M1 workspace (2026-12-22):** only `crates/multilink-core` (native Win32 discovery, classification, PnP evidence, config/overrides, doctor, interface probes, models) and `crates/multilink-cli` (`multilink` binary: `discover`, `doctor`, `probe`) exist in `Cargo.toml`. The multi-crate layout above is the planned M2+ target. Current M1 dependencies are `anyhow` 1.0.105, `clap` 4.6.10, `serde` 1.0.229, `serde_json` 1.0.154 and `windows-sys` 0.61.2 (exact versions resolved in `Cargo.lock`). A CI workflow (`.github/workflows/ci.yml`), `deny.toml`, `THIRD_PARTY_NOTICES.md` and `scripts/check-licenses.ps1` now exist; local fmt/clippy/test/license-script checks pass, while `cargo-deny` itself and GitHub Actions have not been executed locally.

---

## 4. Core dependencies

### 4.1 Runtime and protocol

| Crate | Version | License | Role | Notes |
|---|---:|---|---|---|
| `tokio` | 1.54.1 | MIT | Async runtime, UDP, timers, channels | `rt-multi-thread`, `net`, `time`, `sync`, `macros`, `signal` |
| `snow` | 0.10.0 | Apache-2.0 OR MIT | Noise handshake and transport | Supports `set_receiving_nonce` for out-of-order decrypt |
| `bytes` | 1.12.2 | MIT | Buffer management | `BytesMut` for packet framing |
| `socket2` | 0.6.5 | MIT OR Apache-2.0 | Socket options and binding | `IP_UNICAST_IF`, `IPV6_UNICAST_IF`, buffer sizes |
| `rand` | 0.10.4 | MIT OR Apache-2.0 | CSPRNG for keys/nonces/session IDs | OS-backed `ThreadRng`/`getrandom` |
| `zeroize` | 1.9.2 | Apache-2.0 OR MIT | Wipe secrets on drop | Keys, PSK, session material |
| `secrecy` | 0.10.3 | Apache-2.0 OR MIT | Secret wrapper types | Prevent accidental `Debug`/logging |
| `subtle` | 2.6.1 | BSD-3-Clause | Constant-time comparison | Key IDs, tags where needed |
| `thiserror` | 2.0.21 | MIT OR Apache-2.0 | Typed library errors | No panics on malformed input |
| `anyhow` | 1.0.105 | MIT OR Apache-2.0 | CLI/application errors | Not used in protocol core |
| `parking_lot` | 0.13.0 | MIT OR Apache-2.0 | Low-overhead locks | Only where async locks are unsuitable |

### 4.2 Windows client

| Crate | Version | License | Role |
|---|---:|---|---|
| `windows` | 0.62.2 | MIT OR Apache-2.0 | IP Helper, Winsock, DPAPI, registry, services, named pipes |
| `wintun-bindings` | 0.7.40 | MIT | Safe Wintun wrapper; dynamic DLL loading |
| `windows-service` | 0.8.1 | MIT OR Apache-2.0 | SCM service registration and control handler |
| `directories` | 6.0.0 | MIT OR Apache-2.0 | Config/data/log paths |
| `tracing` | 0.1.44 | MIT | Structured logging |
| `tracing-subscriber` | 0.3.23 | MIT | JSON/text formatting, env filter |
| `tracing-appender` | 0.2.x | MIT | Non-blocking rolling file logs |

Wintun is loaded explicitly with `wintun_bindings::load_from_path`. Release builds enable the `verify_binary_signature` feature **and** verify a pinned SHA-256 before loading. The DLL is never fetched at build time; it is committed under `third_party/wintun/` with its license and hash.

### 4.3 Linux server

| Crate | Version | License | Role |
|---|---:|---|---|
| `tokio` | 1.54.1 | MIT | UDP, TUN, timers, signals |
| `tun` | 0.8.15 | WTFPL | TUN device creation and async packet I/O |
| `socket2` | 0.6.5 | MIT OR Apache-2.0 | UDP socket tuning |
| `nix` | 0.32.0 | MIT | `if_nametoindex`, capabilities-adjacent syscalls |
| `prometheus` | 0.14.0 | Apache-2.0 | Metrics registry and text exposition |
| `axum` | 0.8.9 | MIT | Local-only metrics/status HTTP endpoint |
| `serde` | 1.0.229 | MIT OR Apache-2.0 | Config and status serialization |
| `serde_json` | 1.0.154 | MIT OR Apache-2.0 | JSON status output |
| `toml` | 1.2.2 | MIT OR Apache-2.0 | Human-readable config |
| `ipnet` | 2.12.2 | MIT OR Apache-2.0 | CIDR parsing and validation |
| `tracing` / `tracing-subscriber` | 0.1.44 / 0.3.23 | MIT | Journald/JSON logs |

The `tun` crate is WTFPL, a permissive license compatible with MIT/Apache-2.0. It is a small dependency but still subject to the license audit and a code review of its unsafe blocks.

### 4.4 CLI and configuration

| Crate | Version | License | Role |
|---|---:|---|---|
| `clap` | 4.6.9 | MIT OR Apache-2.0 | Argument parsing and help |
| `serde` | 1.0.229 | MIT OR Apache-2.0 | Config/status types |
| `toml` | 1.2.2 | MIT OR Apache-2.0 | Config format |
| `serde_json` | 1.0.154 | MIT OR Apache-2.0 | `--json` output |
| `tabled` | 0.22.0 | MIT | Human-readable tables (optional) |
| `humantime` | 2.4.0 | MIT OR Apache-2.0 | Human-readable durations |
| `schemars` | 1.2.3 | MIT | Generated config JSON Schema (optional) |

### 4.5 Desktop (M6)

| Component | Version | License | Role |
|---|---:|---|---|
| `tauri` | 2.12.7 | Apache-2.0 OR MIT | Desktop shell, IPC, bundling |
| WebView2 | Windows 11 inbox | Microsoft distribution terms | WebView runtime |
| Svelte | 5.x (proposed) | MIT | UI framework |
| Vite | current | MIT | Frontend build |
| TypeScript | current | Apache-2.0 | UI type safety |

Tauri is **proposed**, not final. The UI framework decision is open (Svelte vs React vs a pure-Rust immediate-mode UI). The desktop app is an unprivileged client of the service; it never creates adapters or changes routes itself.

### 4.6 Development and test-only dependencies

| Crate / tool | Version | License | Role |
|---|---:|---|---|
| `proptest` | 1.12.0 | MIT OR Apache-2.0 | Property-based tests |
| `criterion` | 0.8.2 | Apache-2.0 OR MIT | Microbenchmarks |
| `insta` | 1.49.0 | Apache-2.0 | Snapshot tests for CLI/JSON output |
| `tempfile` | 3.27.0 | MIT OR Apache-2.0 | Isolated config/log tests |
| `serial_test` | 4.0.1 | MIT | Tests that touch global Windows state |
| `tokio-test` | 0.4.6 | MIT | Async test helpers |
| `cargo-nextest` | 0.9.152 | Apache-2.0 OR MIT | Faster test runner |
| `cargo-deny` | 0.22.0 | MIT OR Apache-2.0 | License, advisory and source checks |
| `cargo-audit` | 0.23.0 | Apache-2.0 OR MIT | RustSec advisory scan |
| `cargo-fuzz` | 0.13.2 | MIT OR Apache-2.0 | Coverage-guided fuzzing (nightly) |
| `cargo-llvm-cov` | current | MIT OR Apache-2.0 | Coverage reports (optional) |

### 4.7 Research-only dependencies (not shipped in v1)

| Crate | Version | License | Why it is not a dependency |
|---|---:|---|---|
| `quinn` | 0.11.12 | MIT OR Apache-2.0 | QUIC stack; no MP-QUIC (RFC 10069) support yet |
| `boringtun` | 0.7.1 | BSD-3-Clause | WireGuard userspace; single-path, not a multipath tunnel |
| `rustls` | 0.23.46 | Apache-2.0 OR ISC OR MIT | Not needed for the tunnel; possible future local HTTPS metrics |

These crates were evaluated as references or future options. They are not linked into the v1 binaries.

---

## 5. Cryptography

| Primitive | Choice | Source |
|---|---|---|
| Handshake pattern | `Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s` | Noise spec; `snow` |
| Key exchange | X25519 | `snow` / `x25519-dalek` |
| AEAD | ChaCha20-Poly1305 | `snow` |
| Hash | BLAKE2s | `snow` |
| PSK | 32 random bytes, required in v1 | `rand` CSPRNG |
| RNG | OS CSPRNG | `rand` 0.10 / `getrandom` |
| Secret wiping | `zeroize` on drop | `zeroize` |
| Constant-time compare | `subtle` | `subtle` |

Rules:

- No custom cryptographic constructions.
- No AES-GCM in v1; ChaCha20-Poly1305 avoids dependence on AES-NI and is constant-time in software.
- No RSA, no SHA-1, no MD5, no ECB.
- No "encryption optional" mode. A handshake or AEAD failure drops the packet; there is no plaintext fallback.
- Session keys live only in memory and are zeroized. Keys and PSKs never appear in `Debug` output, logs, crash reports or diagnostic bundles.
- The server static private key never leaves the server. The client static private key is protected with DPAPI on Windows.
- A future protocol version may add rekeying. v1 re-establishes the session before the Noise nonce counter approaches its limit.

The full handshake and packet formats are in [docs/PROTOCOL.md](docs/PROTOCOL.md).

---

## 6. Windows integration stack

### 6.1 APIs

| Task | API | Notes |
|---|---|---|
| Enumerate adapters | `GetAdaptersAddresses` | Friendly name, description, ifType, oper status, addresses, gateways, DNS, metric, MTU |
| Link state and counters | `GetIfEntry2` | Media connect state, link speed, in/out bytes and packets |
| Route table | `GetIpForwardTable2` | Default routes, metrics, next hops |
| Route changes | `CreateIpForwardEntry2`, `DeleteIpForwardEntry2` | Prefer APIs over parsing `route.exe` |
| Interface/route notifications | `NotifyIpInterfaceChange`, `NotifyRouteChange2` | M1 may poll first; notifications in M4 |
| Route lookup | `GetBestInterfaceEx` | Verify which interface Windows would choose |
| Per-path binding | `IP_UNICAST_IF` (IPv4), `IPV6_UNICAST_IF` (IPv6) | IPv4 input is **network byte order**; IPv6 input is **host byte order** |
| Don't fragment | `IP_DONTFRAGMENT`, `IPV6_DONTFRAG` | PMTU probes |
| UDP ICMP behavior | `SIO_UDP_CONNRESET = FALSE` | Prevent port-unreachable from killing the socket |
| DNS | `SetInterfaceDnsSettings` | Windows 10 build 19041+; Win11 supported |
| Key protection | DPAPI `CryptProtectData` / `CryptUnprotectData` | Machine scope for the service; ACL-protected file |
| Service | Service Control Manager via `windows-service` | LocalSystem; recovery actions; clean stop |
| IPC | Named pipe via Tokio + Windows security descriptor | ACL restricted to Administrators and Network Configuration Operators |

### 6.2 Wintun

- Official signed `wintun.dll` **0.14.1**, amd64.
- SHA-256: `E5DA8447DC2C320EDC0FC52FA01885C103DE8C118481F683643CACC3220DAFCE`.
- Authenticode status verified: **Valid**, signer `CN=WireGuard LLC`.
- Loaded from a protected application directory, not from the current working directory.
- Adapter has a stable GUID and a human-readable name (`MultiLink`).
- Layer 3 only; no Ethernet bridging.
- Ring capacity is a power of two within Wintun's documented bounds; the exact value is benchmarked in M4.
- `WintunCloseAdapter` removes an adapter created by `WintunCreateAdapter`; crash cleanup still has to be verified on Windows 11 build 26200.

### 6.3 Privilege split

| Component | Privilege | Responsibilities |
|---|---|---|
| `multilink discover` | Standard user | Read-only adapter/route/DNS enumeration, reachability probes |
| `multilinkd` service | LocalSystem | Wintun, routes, DNS, firewall, tunnel, secrets |
| `multilink` CLI | Standard user | Talks to the service over a restricted named pipe |
| Desktop UI | Standard user | Same IPC; no direct network configuration |
| Installer | Administrator | Service registration, DLL placement, uninstall cleanup |

No component runs as administrator for ordinary use except the service. The CLI prints a dry-run of privileged changes and requires an explicit confirmation flag before asking the service to apply them.

---

## 7. Linux server stack

| Layer | Choice | Notes |
|---|---|---|
| OS | Ubuntu 24.04 LTS or Debian 12 | Kernel 5.15+; tested on WSL2 kernel 6.18 |
| Packet device | TUN (`/dev/net/tun`) | `multilink0`, `10.77.0.1/24`, MTU 1400 |
| UDP | Tokio `UdpSocket` | One socket on `0.0.0.0:51820` for v1 |
| NAT | nftables | Masquerade, forwarding, MSS clamping; configured by script |
| Service manager | systemd | Hardened unit; restart on failure |
| Metrics | Prometheus text on `127.0.0.1:9100` | Local-only by default |
| Logs | journald + JSON option | No payloads or secrets |
| Config | TOML, validated | Same file locally and on VPS |

The server does **not** require a custom kernel, MPTCP, OpenWrt, or a kernel module. It uses standard TUN and netfilter facilities. The daemon does not silently rewrite firewall rules; `scripts/server-setup.sh` prints the exact nftables commands and asks for confirmation.

### 7.1 systemd hardening (planned)

```ini
NoNewPrivileges=yes
PrivateTmp=yes
ProtectSystem=strict
ProtectHome=yes
ProtectKernelTunables=yes
ProtectKernelModules=yes
ProtectControlGroups=yes
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX
RestrictNamespaces=yes
LockPersonality=yes
MemoryDenyWriteExecute=yes
CapabilityBoundingSet=CAP_NET_ADMIN CAP_NET_BIND_SERVICE
AmbientCapabilities=CAP_NET_ADMIN CAP_NET_BIND_SERVICE
```

The exact capability set is verified in M3. If TUN creation requires more, the unit is adjusted and documented rather than running the whole daemon as unrestricted root.

---

## 8. Build, test and release tooling

### 8.1 Local commands

```text
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo nextest run --workspace
cargo test --workspace --doc
cargo deny check
cargo audit
cargo bench -p multilink-proto
cargo +nightly fuzz run packet_parser
```

Windows-specific tests that touch privileged functionality (Wintun, routes, DNS) require an elevated manual test harness and are not run in ordinary CI. The M1 discovery/diagnostic/probe tests run as a standard user with `cargo test --workspace` (2026-12-22: 46 passing).

**Current M1 state (2026-12-22):** `.github/workflows/ci.yml`, `deny.toml`, `THIRD_PARTY_NOTICES.md` and `scripts/check-licenses.ps1` are present; the workflow runs Windows fmt/clippy/test and a dependency-policy job with `cargo deny check`. Local `cargo fmt --all -- --check`, strict `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` and `scripts/check-licenses.ps1` pass. `cargo-deny`, `nextest`, fuzzing, benchmarks and GitHub Actions execution are still pending/not run in this environment.

### 8.2 CI matrix

| Job | Runner | Contents |
|---|---|---|
| `fmt` | Ubuntu | `cargo fmt --check` |
| `clippy` | Ubuntu + Windows | `clippy -D warnings` |
| `test-linux` | Ubuntu | Unit, property, integration (loopback) |
| `test-windows` | Windows | Non-privileged unit tests; build only for Wintun code |
| `deny` | Ubuntu | Licenses, advisories, banned crates, sources |
| `audit` | Ubuntu | RustSec advisory database |
| `fuzz-smoke` | Ubuntu nightly | Short fuzz runs on PRs; longer nightly |
| `coverage` | Ubuntu | `cargo llvm-cov` report (non-blocking initially) |

Privileged Windows tests (Wintun, routes, DNS) are **manual** and recorded with evidence in `tests/field/`. CI cannot create adapters or change routes.

### 8.3 Reproducibility and supply chain

- `Cargo.lock` is committed.
- `rust-toolchain.toml` pins the compiler channel and components.
- `deny.toml` allows only reviewed licenses and denies unknown registries/git sources.
- No dependency may download a binary at build time. Wintun is vendored.
- Release binaries are built with `--locked` and accompanied by `SHA256SUMS`.
- The Wintun DLL is verified against its pinned hash and Authenticode signature before loading.
- Code signing for MultiLink's own binaries is **pending budget**; unsigned development builds are clearly labeled.

### 8.4 Packaging (M7)

| Artifact | Format | Notes |
|---|---|---|
| Windows installer | Tauri bundler (NSIS/MSI) or WiX | Must install service, DLL, CLI and UI; uninstall must remove service and adapter |
| Portable CLI | ZIP | For diagnostics; still requires admin for Wintun |
| Linux server | `.deb` + static tarball + container image | systemd unit and example config included |
| Checksums | `SHA256SUMS` | Published with every release |

The installer choice is deferred to M7. The important requirement is a reliable uninstall that removes the service, adapter, routes, DNS settings and firewall rules.

---

## 9. Licensing

### 9.1 Project license

**MIT OR Apache-2.0** for MultiLink's own code. This is a permissive dual license compatible with the Rust ecosystem and with the Wintun prebuilt-binary license. It was **approved at G0 on 2026-11-24**. The `LICENSE-MIT` and `LICENSE-APACHE` files were added on 2026-11-27 and record **MultiLink contributors** as the provisional copyright holder; confirm the final legal holder before public release (see ADR-0030 in [DECISIONS.md](DECISIONS.md)).

### 9.2 Third-party licenses

| Component | License | Obligation / risk |
|---|---|---|
| Wintun prebuilt DLL 0.14.1 | WireGuard LLC prebuilt-binary license | Bundle unmodified; include license; use only through the permitted API; no reverse engineering; no standalone redistribution |
| Wintun source | GPL-2.0 | **Not used.** We do not link or modify Wintun source |
| `wintun-bindings` | MIT | Include copyright notice |
| `snow` | Apache-2.0 OR MIT | Include notice; patent grant under Apache option |
| `tokio`, `bytes`, `tracing`, `axum` | MIT | Include notice |
| `socket2`, `serde`, `toml`, `clap`, `windows`, `tauri` | MIT OR Apache-2.0 | Include notice |
| `x25519-dalek`, `subtle` | BSD-3-Clause | Include notice |
| `tun` | WTFPL | Permissive; include notice; legal review of unusual wording |
| `prometheus` | Apache-2.0 | Include notice |
| `quinn` (future) | MIT OR Apache-2.0 | Not shipped in v1 |
| `boringtun` (reference) | BSD-3-Clause | Not shipped in v1 |
| OpenMPTCProuter (reference) | GPL-3.0 | **Not linked.** GPLv3 would conflict with the selected permissive license |
| Plexo (reference) | MIT | Reference only; no code copied |
| glorytun / mud / MLVPN (reference) | BSD-2-Clause | Reference only; no code copied |
| ZeroTier (reference) | MPL-2.0 + nonfree source-available portions | **Not used.** License and architecture do not fit |

`THIRD_PARTY_NOTICES.md` is maintained and checked locally by `scripts/check-licenses.ps1` (31 resolved packages, 29 third-party, all on the allowlist). `deny.toml` and CI's dependency-policy job enforce the same allowlist/source policy with `cargo-deny`; the workflow and `cargo-deny` binary have not yet been executed locally (2026-12-22). When the Wintun DLL is vendored in M4, its separate license text and hash must be added to the notices/license audit.

### 9.3 Legal notes

- MultiLink is not an anonymity network. The server operator can see decrypted traffic, like a VPN exit.
- Users are responsible for carrier terms of service, tethering restrictions and local law.
- Cryptography may be subject to export-control rules in some jurisdictions. This document is not legal advice.
- The name "MultiLink" may conflict with existing products; a trademark search is recommended before a public release.

---

## 10. Alternatives considered

| Decision | Chosen | Rejected | Why |
|---|---|---|---|
| Language | Rust | C/C++, Go, C#, TypeScript | Safety, one codebase, no GC, strong Windows/Linux support |
| Async runtime | Tokio | async-std, smol, mio-only | Maturity, ecosystem, Windows named pipes, UDP/TUN |
| Virtual adapter | Wintun | TAP-Windows6, WinDivert, WFP callout, NDIS LWF | L3, signed official DLL, no custom kernel driver, permissive prebuilt license |
| Crypto | Noise via `snow` | WireGuard-only, TLS, custom | Standard, audited primitives, out-of-order nonce support |
| Server packet device | TUN | TAP, raw sockets, eBPF/XDP | Simple L3, standard NAT, no custom kernel |
| NAT | nftables | iptables-legacy, nftables via libnftnl | Modern default, atomic rulesets, clear rollback |
| Config | TOML | JSON, YAML, binary | Human-readable, typed, comments |
| IPC | Named pipe | localhost TCP, shared memory | OS ACLs, no listening port, simple framing |
| UI | Tauri 2 (proposed) | Electron, Qt, egui, Flutter | Small bundle, web UI, Rust backend, Windows WebView2 |
| Test harness | Deterministic simulator + real UDP | Live network only | Reproducibility, no flaky wall-clock tests |
| License | MIT OR Apache-2.0 (approved at G0) | GPL-3.0, MPL-2.0, BSL | Permissive, compatible with dependencies and Wintun terms |

---

## 11. Open technology decisions

1. **Desktop UI framework:** Tauri 2 + Svelte 5 (recommended) vs Tauri + React vs a pure-Rust UI. Decide at M6.
2. **Installer:** Tauri bundler vs WiX vs Inno Setup. Must handle service, DLL and uninstall cleanup.
3. **Wintun I/O model:** blocking threads vs `wintun-bindings` async feature. Benchmark in M4.
4. **UDP batching:** Tokio `UdpSocket` first; consider `recvmmsg`/`WSARecvMsg` if CPU-bound.
5. **Metrics:** `prometheus` crate + axum vs `metrics` facade. Decide in M3.
6. **Server multi-tenancy:** single client per server in v1 vs multiple clients. Decide before M5.
7. **Flow affinity:** required for acceptable TCP performance on asymmetric paths? Measure in M3/M5.
8. **FEC:** post-v1; evaluate a reviewed crate rather than writing a codec.
9. **Code signing:** budget and certificate authority pending.
10. **Minimum supported Rust version:** pin stable for v1; publish an MSRV policy after M7.

---

## 12. References

Checked 2026-11-24:

- Rust release channel: <https://static.rust-lang.org/dist/channel-rust-stable.toml>
- crates.io API (versions and licenses): <https://crates.io/api/v1/crates/>
- Wintun: <https://www.wintun.net/>
- Wintun prebuilt license: included in `third_party/wintun/LICENSE.txt`
- `wintun-bindings`: <https://github.com/tun2proxy/wintun-bindings>
- Noise Protocol Framework: <https://noiseprotocol.org/noise.html>
- `snow`: <https://github.com/mcginty/snow>
- Tokio: <https://tokio.rs/>
- Tauri: <https://tauri.app/>
- `tun` crate: <https://github.com/rust-vmm/tun> (see crates.io metadata for the exact fork used)
- nftables: <https://wiki.nftables.org/>
- Microsoft IP Helper: <https://learn.microsoft.com/en-us/windows/win32/api/iphlpapi/>
- Microsoft Winsock options: <https://learn.microsoft.com/en-us/windows/win32/winsock/socket-options>

Version numbers and licenses can change. `Cargo.lock` and `cargo-deny` are the authoritative record for a given build.
