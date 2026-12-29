# REQUIREMENTS — MultiLink

**Status:** Milestone 0 approved (G0); living document
**Last updated:** 2026-12-29
**Normative language:** RFC 2119 (MUST, SHOULD, MAY)

---

## 1. Scope

MultiLink v1 is a Windows 11 client and a Linux aggregation server that bond multiple independent IP paths into one Layer-3 virtual interface for all system traffic.

In scope:
- Network discovery and path classification on Windows.
- Encrypted multipath UDP tunnel.
- Packet scheduling, reordering, replay protection, path health.
- Wintun virtual adapter, IPv4 routing, DNS handling.
- Linux server with TUN, NAT, session/path management, metrics.
- CLI diagnostics and a desktop UI.
- Tests, simulation, documentation and release packaging.

Out of scope for v1:
- Windows kernel driver development.
- macOS/Linux/Android clients.
- Layer-2 bridging.
- Anonymity guarantees.
- Carrier tethering restriction bypass.
- Multi-tenant billing/account system.
- Per-application split tunneling (candidate for post-v1).

## 2. Definitions

| Term | Meaning |
|---|---|
| **Path** | One independent network route from the client to the aggregation server, identified by a local interface and a UDP socket. |
| **Independent** | Two paths do not share the same upstream bottleneck or public IP. Independence is observed, not assumed. |
| **Session** | One authenticated client↔server tunnel instance, containing one or more paths. |
| **Bonding** | Per-packet distribution across paths with reassembly at the server (and the reverse direction). |
| **Simulated** | Produced by a test harness with artificial delay/loss/bandwidth. Not a real internet measurement. |
| **Verified** | Reproduced by an automated test or a recorded field test with evidence. |

## 3. Functional requirements

### 3.1 Discovery

- **FR-001** The client MUST enumerate all network adapters visible to Windows, including Wi-Fi, Ethernet, USB tethering/RNDIS/NCM, Bluetooth PAN, virtual adapters and disconnected adapters.
- **FR-002** For each adapter, the client MUST report: friendly name, description, interface index, LUID, MAC address, operational status, interface type, IPv4/IPv6 addresses, prefix lengths, default gateways, DNS servers, interface metrics, MTU, link speed, and byte/packet counters where available.
- **FR-003** The client MUST classify adapters into at least: `wifi`, `ethernet`, `usb_tether`, `bluetooth`, `virtual`, `loopback`, `unknown`.
- **FR-004** USB tethering classification MUST use device/bus evidence where possible (PnP bus type, driver/service name), not only the adapter description string. A manual override MUST be available.
  **M1 status (2026-12-22): implemented and locally verified.** The classifier reads read-only PnP identity evidence (`pnp_bus`, `pnp_service`, `pnp_parent_chain` via registry/CfgMgr32) in addition to description/`IfType`/media/physical-medium/hardware-interface evidence, and a read-only JSON config plus repeatable CLI `--override SELECTOR=CLASS` provides in-memory manual overrides with `manual` confidence/evidence and unmatched-selector warnings. Unit and CLI integration tests cover PnP service/bus classification, generic USB Ethernet non-tether classification and override precedence; live PnP evidence was observed on 16 adapters. Real two-phone USB-tether behavior remains pending field characterization; see [docs/M1_DISCOVERY.md](docs/M1_DISCOVERY.md) and [docs/M1_PHONE_TEST_PLAN.md](docs/M1_PHONE_TEST_PLAN.md).
- **FR-005** The client MUST distinguish "adapter is up" from "adapter has working internet". It MUST probe reachability per adapter without changing system configuration.
- **FR-006** The client MUST identify the default route and gateway per adapter and MUST warn when two candidate paths share the same gateway, subnet, or observed public IP.
- **FR-007** Discovery MUST be read-only by default and MUST NOT require administrator privileges.
- **FR-008** Discovery MUST react to adapter arrival/removal and route changes, or provide a documented refresh mechanism.

### 3.2 Connection and session management

- **FR-010** The client MUST establish one authenticated session with the aggregation server over one initial path.
- **FR-011** The client MUST register additional paths into the same session without re-authenticating the whole session.
- **FR-012** The server MUST authenticate clients using a pinned server identity and a client credential (public key and/or pre-shared key). Unauthenticated packets MUST be dropped.
- **FR-013** The server MUST associate multiple paths with one logical session and MUST enforce per-session path limits.
- **FR-014** The client MUST support at least 2 simultaneous paths in v1; the design SHOULD support up to 8.
- **FR-015** The client MUST detect path failure and remove the path from scheduling within the failover target.
- **FR-016** The client MUST probe failed paths and reinstate them after sustained recovery.
- **FR-017** The client MUST survive a path IP/port change (NAT rebinding) by re-registering the path with the same session, subject to authentication.
- **FR-018** The client MUST reconnect after a full session loss, with bounded exponential backoff and no unbounded retry storm.
- **FR-019** Disconnect MUST terminate the session and release all client-side network state.

### 3.3 Data plane

- **FR-020** The tunnel MUST carry IPv4 packets in v1. The framing MUST be IP-version agnostic so IPv6 can be added without a protocol redesign.
- **FR-021** Every data packet MUST be encrypted and authenticated with an AEAD using keys derived from the session handshake.
- **FR-022** Every data packet MUST carry a monotonically increasing session sequence number used for replay protection and reordering.
- **FR-023** The receiver MUST reject replayed and duplicate packets using a sliding replay window.
- **FR-024** The receiver MUST provide a bounded reorder buffer with a configurable timeout. It MUST NOT buffer indefinitely.
- **FR-025** The sender MUST schedule packets across healthy paths using measured path state (at minimum RTT, loss, and delivery rate) and configured policy.
- **FR-026** The scheduler MUST support at least: `balanced`, `throughput`, `latency`, `failover` and `redundant` policies. v1 MAY ship with a subset if documented.
- **FR-027** The tunnel MUST NOT implement TCP-like retransmission for inner IP packets. Reliability is the responsibility of inner protocols (primarily TCP); UDP applications tolerate loss.
- **FR-028** The implementation MUST measure and expose per-path and aggregate throughput, RTT, jitter, loss, reorder-buffer drops, and path status.
- **FR-029** The implementation MUST handle paths with different MTUs. The default inner MTU is 1400 bytes; the effective MTU MUST be the minimum supported by active paths, with a safe fallback of 1280 bytes.
- **FR-030** The implementation MUST avoid IP fragmentation of tunnel packets when possible and MUST document behavior when a path MTU is smaller than expected.

### 3.4 Windows virtual network

- **FR-040** The client MUST create a Wintun Layer-3 adapter with a stable identity and a configurable inner IPv4 address (default `10.77.0.2/24`).
- **FR-041** The client MUST add routes that direct system traffic into the adapter without destroying the user's existing default route. The default strategy is `0.0.0.0/1` and `128.0.0.0/1` with a low metric.
- **FR-042** The client MUST ensure tunnel transport packets to the aggregation server bypass the virtual adapter (no routing loop).
- **FR-043** The client MUST configure DNS for the tunnel according to the selected policy and MUST NOT silently change global DNS settings.
- **FR-044** The client MUST prevent or explicitly document IPv6 leaks. If IPv6 is not carried, the client MUST block or disable IPv6 for tunneled traffic with user consent.
- **FR-045** The client MUST remove the adapter, routes, DNS settings and any firewall rules it added on clean shutdown.
- **FR-046** The client MUST recover from a crash or forced termination without leaving persistent routes/DNS that break the user's connectivity. Wintun adapter removal on handle close MUST be verified, and a startup reconciliation step MUST clean stale state.
- **FR-047** The client MUST require administrator/LocalSystem privileges only for operations that need them and MUST explain why.
- **FR-048** The client MUST NOT install drivers, change routes, modify firewall rules, or alter persistent network settings without explicit user approval. Wintun driver installation is part of adapter creation and MUST be disclosed.
- **FR-049** The client MUST provide a dry-run mode that prints the exact network changes it would make.

### 3.5 Aggregation server

- **FR-050** The server MUST run on Linux x86_64 (VPS or local VM/WSL2) with a TUN device and NAT.
- **FR-051** The server MUST authenticate clients, enforce session/path limits, and resist basic replay/amplification attacks.
- **FR-052** The server MUST reassemble client→internet traffic and forward it via the host's routing/NAT.
- **FR-053** The server MUST schedule internet→client return traffic across the session's healthy paths.
- **FR-054** The server MUST expose health and metrics (sessions, paths, throughput, loss, errors) on a local-only endpoint by default.
- **FR-055** The server MUST support clean restart and client reconnection.
- **FR-056** The server configuration MUST be file-based, validated, and portable from local WSL2/Docker to a VPS without protocol changes.
- **FR-057** The server MUST NOT require a custom kernel or MPTCP. A standard Linux kernel with TUN and netfilter is sufficient.

### 3.6 User experience

- **FR-060** The CLI MUST provide `discover`, `doctor`, `connect`, `disconnect`, `status` and `logs` commands (names may evolve).
- **FR-061** The CLI MUST support machine-readable JSON output for discovery and status.
- **FR-062** The desktop UI MUST show: discovered adapters, path health, per-path and aggregate throughput, latency, loss, data usage, tunnel state, server state, and actionable errors.
- **FR-063** The UI MUST clearly label simulated/test data and MUST NOT present stale or fabricated values as live.
- **FR-064** The UI MUST require confirmation before privileged network changes and show a summary of what will change.
- **FR-065** Logs MUST be structured, rotated, and free of secrets, private keys, PSKs, and full packet payloads.

### 3.7 Configuration and diagnostics

- **FR-070** Configuration MUST be human-readable (TOML), validated, and versioned.
- **FR-071** Secrets MUST be stored separately from non-secret configuration and protected at rest (DPAPI on Windows; `0600` files on Linux).
- **FR-072** The client MUST provide a diagnostic bundle (config with secrets redacted, adapter snapshot, route table snapshot, logs, version info) for support.
- **FR-073** The client MUST support a loopback/self-test mode that exercises the protocol without changing system routes.

## 4. Non-functional requirements

### 4.1 Performance

| ID | Requirement | Target | Verification |
|---|---|---|---|
| NFR-001 | Single-flow aggregate throughput in simulation, equal low-loss paths | ≥90% of sum of path capacities | Automated simulation |
| NFR-002 | Single-flow aggregate throughput in simulation, asymmetric paths | ≥80% of sum, no path starvation | Automated simulation |
| NFR-003 | Tunnel overhead at 1400-byte inner MTU | MultiLink protocol overhead ≤5% bytes (50-byte DATA overhead: 34,482 ppm at 1400, 39,936 ppm at 1202); wire overhead including outer IPv4+UDP (52,774 ppm at 1400; 60,937 ppm at 1202) reported separately with >5% warning | Packet-size accounting test (ADR-0042) |
| NFR-004 | Failover time from outage start (path stops delivering) to Suspect/removal from scheduling | ≤2 s operational target; last-successful-PONG-to-Suspect reported separately as diagnostic (phase-dependent; SIM-003: 2,000,000 us outage-to-Suspect vs 2,979,222 us last-PONG-to-Suspect) | Simulation + field test (ADR-0042) |
| NFR-005 | Reconnect after full session loss | ≤5 s with backoff | Integration test |
| NFR-006 | CPU at 200 Mbps aggregate on the reference laptop | ≤1 core | Benchmark |
| NFR-007 | Client memory steady state | ≤200 MB | Benchmark |
| NFR-008 | Reorder buffer added latency (default policy) | ≤10 ms p95 | Simulation |
| NFR-009 | Startup to discovery results | ≤2 s | Manual/automated |

These are acceptance targets, not measured results. Real internet performance is limited by carriers, server capacity, and path independence.

### 4.2 Security and privacy

- **NFR-020** All tunnel traffic MUST be encrypted and authenticated end-to-end between client and server.
- **NFR-021** Handshake MUST provide forward secrecy and mutual authentication.
- **NFR-022** Keys and PSKs MUST never be written to logs, crash reports, telemetry, or diagnostic bundles.
- **NFR-023** The client MUST verify the Wintun DLL's Authenticode signature and pinned SHA-256 before loading it in release builds.
- **NFR-024** The service IPC endpoint MUST be restricted to authorized local users; unprivileged processes MUST NOT be able to reconfigure the tunnel.
- **NFR-025** The server MUST rate-limit handshakes and cap sessions/paths per source and globally.
- **NFR-026** DNS and IPv6 leak behavior MUST be tested and documented; known leaks MUST be treated as release blockers for a privacy-focused release.
- **NFR-027** Dependencies MUST be license-audited and vulnerability-scanned in CI.

### 4.3 Reliability and recovery

- **NFR-030** A single path failure MUST NOT tear down the session.
- **NFR-031** A server restart MUST allow clients to reconnect without manual configuration changes.
- **NFR-032** A client crash MUST NOT leave the machine without working internet due to stale routes/DNS. Startup reconciliation MUST run before connecting.
- **NFR-033** Packet loss on one path MUST NOT stall the entire tunnel; the reorder buffer MUST time out and skip gaps.
- **NFR-034** Clock skew between client and server MUST NOT break the session (use monotonic timers for scheduling; wall clock only for coarse handshake freshness).

### 4.4 Compatibility and portability

- **NFR-040** Client: Windows 11 x64 (build 22000+). Windows 10 is a SHOULD, not a v1 requirement.
- **NFR-041** Server: Linux x86_64, kernel 5.15+ with TUN and netfilter; tested on Ubuntu 24.04/Debian 12 and WSL2.
- **NFR-042** The protocol and server MUST NOT depend on Windows-specific APIs.
- **NFR-043** The client MUST work with Wi-Fi, Ethernet and Android USB tethering (RNDIS/NCM), subject to device/carrier limitations.
- **NFR-044** The server MUST be deployable on a VPS with a public IPv4 address and no custom kernel.

### 4.5 Maintainability and observability

- **NFR-050** The workspace MUST build on Windows (client) and Linux (server) from the same repository.
- **NFR-051** Protocol code MUST be platform-independent and unit-testable without network I/O.
- **NFR-052** All public modules MUST have doc comments; unsafe code MUST be isolated and documented.
- **NFR-053** CI MUST run formatting, clippy, unit tests, license checks and vulnerability checks.
- **NFR-054** Metrics MUST be exportable in Prometheus format on the server and JSON on the client.

### 4.6 Legal and licensing

- **NFR-060** The project MUST include a third-party notices file with all dependency licenses.
- **NFR-061** The Wintun DLL MUST be the official signed binary, unmodified, with its license text and SHA-256 recorded.
- **NFR-062** No GPL-only code may be linked into the client unless the project license is changed to a compatible copyleft license.
- **NFR-063** The project MUST NOT claim carrier approval or legality in jurisdictions where bonding/tethering is restricted.

## 5. Constraints

- **C-001** The initial development machine originally lacked Rust and MSVC; installation required administrator approval. **Resolved at G1 (2026-11-27):** VS Build Tools 2022/MSVC/SDK and Rust 1.100.0 were installed and verified under the approved gate. Any later privileged install still requires explicit approval.
- **C-002** The user's live network configuration must be preserved. Privileged changes require explicit approval.
- **C-003** No paid VPS at Milestone 0. Local WSL2 server is the first target.
- **C-004** Local tests cannot prove real internet aggregation; Milestone 5 requires a public endpoint and independent paths.
- **C-005** Two Android devices are available, but their OEM/carrier tethering behavior is not yet characterized. As of 2026-12-22 no phones are connected during verification; M1 two-phone characterization is pending ([docs/M1_PHONE_TEST_PLAN.md](docs/M1_PHONE_TEST_PLAN.md)).
- **C-006** Wintun is a third-party signed driver; compatibility with Windows 11 26200 must be verified, not assumed.

## 6. Acceptance criteria by milestone

| Milestone | Acceptance criteria |
|---|---|
| M0 | All required docs exist and agree; environment verified; 10 research questions answered; architecture, threat model, milestones and risks reviewed by user; no implementation started. |
| M1 | `discover --json` enumerates every adapter with required fields; USB tether classification verified with both phones **or explicitly recorded as pending/unverified**; PnP bus/service evidence and manual override (FR-004) implemented and tested, with two-phone field behavior recorded or pending; per-interface probes work without admin; tests pass; no routes/DNS/firewall/adapter changes. *(Status 2026-12-22: implementation + PnP/override + CI/license tooling + 46 tests + Wi-Fi probes/override verified; M1 formal closure remains pending two-phone field characterization and review/acceptance.)* |
| M2 | Protocol codec, handshake, replay window, reorder buffer and scheduler pass deterministic tests; simulation covers 2–4 paths with delay/loss/bandwidth changes; benchmarks recorded. *(Status 2026-12-29: 80 protocol unit tests, 15 protocol property tests, 2 config property tests, 18 simulator tests = 161 workspace tests; 12/12 **simulated** scenarios and 92/92 checks for default seed and seeds 1–12; 12 Criterion benchmarks recorded; property tests implemented in ADR-0038; partial secret zeroization via `zeroize` ADR-0040 with `snow` internal-state limitation documented. Hosted GitHub Actions CI (Windows fmt/clippy/test + license script/`cargo-deny`) passes on `def2ad7` (ADR-0039). Fuzz smoke is not implemented and full key-state zeroization is pending, so formal M2 closure remains open — see `PROJECT_STATE.md` §9.4–§9.4.3/§10.5.)* |
| M3 | Local Linux server in WSL2; two paths; ordered reconstruction; failover ≤2 s; reconnect ≤5 s; throughput target met in simulation; overhead measured. *(Status 2026-12-29: **in progress** — portable `multilink-engine` session/path engine + real `127.0.0.1` UDP loopback tests pass locally (16 tests) and an independent Noise cipher-suite vector passes (workspace 178 tests); no Linux TUN/NAT server, WSL2 run, interface-bound sockets or field measurements yet. WSL2/Kali and nightly/cargo-fuzz environment plans await approval in `docs/APPROVAL_PLANS.md`.)* |
| M4 | Wintun adapter up; ping/HTTP/DNS through tunnel; routes and DNS applied and removed; crash recovery verified; IPv6 behavior documented; user approval recorded for each privileged test. |
| M5 | Public VPS; two phones on independent networks; real aggregate throughput and failover measured and reported with caveats; server deployable from docs. |
| M6 | Desktop app connect/disconnect, live stats, config, logs, diagnostics; no fake data; usability walkthrough completed. |
| M7 | Security review, fuzzing, performance and recovery tests, installer/uninstaller, docs, license audit, release checklist complete. |

## 7. Open requirements questions

1. Is IPv6 required at v1 launch, or is IPv4-only with explicit leak blocking acceptable? *(Resolved ADR-0042: IPv4 inner only with explicit IPv6 leak block at v1; capture verification at M4/G3.)*
2. Should the first UI be CLI-only for M1–M5, with the desktop app strictly M6?
3. Is a kill switch required at v1, or can it be a documented post-v1 feature?
4. Should the server support multiple users at v1, or one client per server? *(Resolved ADR-0042: single-tenant v1 with client key allowlist + deployment PSK.)*
5. What is the acceptable monthly VPS cost/bandwidth budget for M5?
6. Are the two Android phones able to share Wi-Fi over USB tethering on their OEM firmware?
7. What Windows 10 support level is required, if any?
8. Is code signing budget available for release binaries?
9. ~~Does NFR-003's ≤5% byte-overhead target count outer IPv4+UDP headers?~~ *(Resolved ADR-0042: target applies to MultiLink 50-byte protocol overhead; wire overhead reported alongside with warning.)*
10. ~~Does NFR-004's 2 s failover target measure from outage start or from the last successful PONG?~~ *(Resolved ADR-0042: operational target from outage start to Suspect; last-PONG diagnostic reported separately.)*
11. When should key zeroization (`zeroize`/`secrecy`) and key-lifetime tests be added — M3 client/server engine or M4 service hardening? *(Partial zeroization landed ADR-0040; full `snow` internal-state zeroization/secret storage still open for M3/M4.)*
