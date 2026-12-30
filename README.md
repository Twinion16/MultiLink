# MultiLink

**System-wide internet bonding for Windows 11.**

MultiLink combines multiple independent internet connections — Wi-Fi, Ethernet, and Android USB tethering — into one logical virtual network interface. Normal Windows applications use the bonded connection without modification.

> **Project status: Milestone 0 approved (G0); G2 complete; G1 complete; M1 non-hardware implementation complete and locally verified; M2 protocol core, deterministic simulator and property tests implemented and locally verified; partial secret zeroization added (our secret types wipe on drop; `snow` internal state does not); M3 first slice (`multilink-engine` portable session engine + real UDP loopback) implemented and locally verified; two-phone field characterization pending.**
> A read-only M1 discovery, diagnostics and interface-bound probe CLI exists, an M2 protocol library (`multilink-proto`: codec, Noise handshake wrapper, replay/reorder, scheduler) plus seeded virtual-clock simulator (`multilink-sim`) are implemented and tested on Windows, and an M3 portable client/server session engine (`multilink-engine`) now passes real UDP loopback tests. **All throughput/behavior results so far are simulated or local-loopback, not internet measurements.** No Linux TUN/NAT aggregation server, Windows interface-bound transport, Wintun adapter or service has been built or verified yet. Nothing in this repository has been verified as a working bonding product.

---

## The problem

Windows can use only one default route for a given flow. Connecting two phones by USB tethering gives Windows two extra adapters, but it does not combine their bandwidth. Windows NIC teaming is designed for ports on the same switch, not independent WAN links. Native MPTCP does not exist on Windows.

MultiLink is a userspace multipath tunnel:

- A **Wintun** Layer-3 virtual adapter gives Windows one interface to route through.
- A **client engine** sends encrypted IP packets over every available path, bound to the correct physical interface.
- An **aggregation server** on a Linux VPS reassembles the traffic and forwards it to the internet.
- Return traffic is scheduled back across the same paths.

The result is packet-level bonding: a single TCP download can use the sum of the paths, and a path failure does not necessarily break the session.

## Architecture at a glance

```mermaid
flowchart LR
  subgraph L["Windows 11 laptop"]
    A["Applications"] --> W["Wintun adapter<br/>MultiLink 10.77.0.2/24"]
    W --> C["multilink client<br/>discovery · scheduler · crypto"]
    C --> P0["Path 0<br/>Wi-Fi"]
    C --> P1["Path 1<br/>USB tether A"]
    C --> P2["Path 2<br/>USB tether B"]
    U["CLI / desktop UI"] <-->|local IPC| C
  end
  P0 --> I["Internet"]
  P1 --> I
  P2 --> I
  I --> S["Aggregation server<br/>Linux VPS · UDP 51820<br/>TUN 10.77.0.1/24 · NAT"]
  S --> I2["Internet"]
```

See [ARCHITECTURE.md](ARCHITECTURE.md) for components and data flow, and [docs/PROTOCOL.md](docs/PROTOCOL.md) for the wire protocol.

## Documentation

| Document | Purpose |
|---|---|
| [PROJECT_VISION.md](PROJECT_VISION.md) | Product vision, users, principles, non-goals |
| [REQUIREMENTS.md](REQUIREMENTS.md) | Functional and non-functional requirements |
| [ARCHITECTURE.md](ARCHITECTURE.md) | Components, data flow, process model, deployment |
| [TECH_STACK.md](TECH_STACK.md) | Languages, crates, tools, licenses |
| [NETWORKING_RESEARCH.md](NETWORKING_RESEARCH.md) | Candidate technologies and the 10 research questions |
| [THREAT_MODEL.md](THREAT_MODEL.md) | Assets, adversaries, mitigations, residual risk |
| [SECURITY.md](SECURITY.md) | Security policy, key handling, privilege model |
| [IMPLEMENTATION_PLAN.md](IMPLEMENTATION_PLAN.md) | Work breakdown for M1–M3 and outline for M4–M7 |
| [MILESTONES.md](MILESTONES.md) | Milestone goals, deliverables, exit criteria |
| [TEST_STRATEGY.md](TEST_STRATEGY.md) | Unit, simulation, integration, field and security testing |
| [DECISIONS.md](DECISIONS.md) | Architecture decision records and rejected alternatives |
| [PROJECT_STATE.md](PROJECT_STATE.md) | Verified environment report and current state |
| [HANDOVER.md](HANDOVER.md) | How to resume the project |
| [docs/PROTOCOL.md](docs/PROTOCOL.md) | Draft v1 wire protocol specification |
| [docs/M1_DISCOVERY.md](docs/M1_DISCOVERY.md) | M1 native discovery CLI, probes, tests and verified results |
| [docs/M1_PHONE_TEST_PLAN.md](docs/M1_PHONE_TEST_PLAN.md) | Pending two-phone USB-tethering characterization plan |

## Verified environment

Refreshed by M1 read-only verification on **2026-12-22** (full log in [PROJECT_STATE.md](PROJECT_STATE.md)):

| Item | Result |
|---|---|
| OS | Windows 11 Pro, 10.0.26200.9974, x64 |
| Rust | 1.100.0 (rustup 1.29.3, `x86_64-pc-windows-msvc`, pinned in `rust-toolchain.toml`) |
| MSVC build tools / Windows SDK | VS Build Tools 17.14.45; cl 19.44.35230; SDK 10.0.26100.0 |
| Node.js / npm | v26.3.0 / 12.0.1 |
| Git | 2.56.1 (repository initialized 2026-11-27; initial commit `bcc910a`) |
| Python | 3.12.10 |
| WSL2 | 2.7.10, kernel 6.18.33.2, Kali Linux; `/dev/net/tun` works |
| Docker | CLI 29.8.2; daemon not running |
| Administrator | No (standard user; privileged operations require explicit approval) |
| Active network | Wi-Fi only; IPv4 and IPv6 both reachable; native discovery sees 24 adapters (9 up), 56 routes, 2 default routes via Wi-Fi ifIndex 10; 16 adapters carry PnP bus/service/parent evidence |
| USB tethering | Not connected; two-phone characterization **pending** |
| Wintun / MultiLink adapter | None installed or created |

## What is implemented today (M1 + M2 + M3 first slice)

**M2 protocol core, deterministic simulator, and M3 portable engine/real UDP loopback:**

```powershell
cargo test --workspace
cargo test -p multilink-proto --test property
cargo test -p multilink-core --test config_property
cargo test -p multilink-engine
cargo run -q -p multilink-sim -- list
cargo run -q -p multilink-sim -- run-all
cargo run -q -p multilink-sim -- run-all --json
cargo bench -p multilink-proto --bench proto_bench
```

- `multilink-proto`: wire codec, Noise `IKpsk2` handshake wrapper via `snow` 0.10.3, 4096-bit replay window, session transport, bounded reorder buffer and WDRR scheduler (80 unit tests + 15 property tests; partial secret zeroization via `zeroize` 1.9.2 with `snow` internal-state limitation).
- `multilink-sim`: seeded virtual-clock simulator with delay/loss/bandwidth/reordering/outages and 12 scenarios (18 tests). Default seed `0x4D756C74694C696E` and seeds `1..=12` pass **12/12 scenarios, 92/92 checks**; every report is labeled **simulated** (`simulated=true`, "not an internet measurement").
- `multilink-engine` (M3 first slice): portable client/server session state machines (handshake orchestration, session/path management, `PATH_HELLO`/`PATH_ACK`, heartbeat PING/PONG feedback, scheduler/reorder integration, reconnect, limits/rate-limiting, redundant copies) plus nonblocking real UDP wrappers (`UdpClient`/`UdpServer`) and **real UDP loopback tests** (16 tests: 3 unit + 11 engine + 2 UDP loopback). An independent Noise cipher-suite vector test (`crates/multilink-proto/tests/noise_vector.rs`) checks the published Cacophony `IKpsk2/ChaChaPoly/BLAKE2s` vector. Results are **local loopback only**.
- **237 workspace tests pass** (2026-12-30, see [PROGRESS.md](PROGRESS.md)); `cargo fmt --all -- --check`, strict `clippy`, `cargo test --workspace`, `scripts/check-licenses.ps1` and simulator `run-all` exit `0`; **96 resolved packages / 91 third-party** are allowlisted and listed in `THIRD_PARTY_NOTICES.md` (M2 baseline commit: 143 tests, 87/83 packages). Property tests use dev-only `proptest` 1.12.0 with fixed seed `0x4D756C74694C696E`, 64 cases, bounded inputs and `failure_persistence = None`; `PROPTEST_CASES`/`PROPTEST_RNG_SEED` override for longer runs. 12 Criterion microbenchmark baselines are recorded in [TEST_STRATEGY.md](TEST_STRATEGY.md) §0.1. See [PROJECT_STATE.md](PROJECT_STATE.md) §9.4–§9.5 and ADR-0033–0043 in [DECISIONS.md](DECISIONS.md). Hosted GitHub Actions CI (Windows fmt/clippy/test + license script/`cargo-deny`) passes on `main` commit `def2ad7` (run `52515115405`) and on draft PR #1 for `agent/opencode-core` at `52a10ed` (run `52535872854`, 178 tests); `cargo-deny` is still not installed locally. The backend engine and the desktop UI are both on `main`; they are not connected to each other yet. Environment setup plans (WSL2 Kali toolchain, nightly/cargo-fuzz) are prepared in [docs/APPROVAL_PLANS.md](docs/APPROVAL_PLANS.md) but **not executed** pending approval.
- Known caveats: SIM-003 last-PONG-to-Suspect is 2,979,222 us (outage-to-Suspect 2,000,000 us); SIM-006 protocol overhead 39,936 ppm but wire overhead including outer IPv4+UDP 60,937 ppm (>5% per ADR-0042 reporting rule); SIM-002/SIM-010 throughput ratios slightly >100% due to accounting; SIM-007 reorder hold p95 ~2.12 s. Property tests are bounded/sampled; no fuzz smoke, full `snow` key-state zeroization, Linux/WSL2 run or TUN/NAT/Wintun integration yet.

**M1 read-only, standard-user commands:**

```powershell
cargo run -p multilink-cli -- discover
cargo run -p multilink-cli -- discover --json
cargo run -p multilink-cli -- doctor
cargo run -p multilink-cli -- doctor --json
cargo run -p multilink-cli -- probe --interface WiFi --timeout-ms 3000 --json
```

- Native Win32 discovery via `GetAdaptersAddresses`, `GetIfEntry2` and `GetIpForwardTable2`, with NDIS filter pseudo-interfaces excluded.
- Evidence-bearing adapter classification with PnP enumerator/service/parent-chain evidence (`pnp_bus`, `pnp_service`, `pnp_parent_chain`), plus read-only JSON `adapter_overrides` and repeatable `--override SELECTOR=CLASS` manual overrides (in-memory, `manual` confidence/evidence).
- Interface-bound TCP probes using `IP_UNICAST_IF` (IPv4, network byte order) and `IPV6_UNICAST_IF` (IPv6, host byte order), literal IP targets only and no DNS resolution. No system configuration is changed.
- `.github/workflows/ci.yml`, `deny.toml`, `THIRD_PARTY_NOTICES.md` and the license check script are in place; hosted CI (including `cargo-deny`) passes on `def2ad7`, while the `cargo-deny` binary is still not installed locally. See [docs/M1_DISCOVERY.md](docs/M1_DISCOVERY.md).

### Linux server (M3)

`multilink-server` accepts the client's paths, reassembles the traffic and forwards it to the internet through a TUN device. It has been tested only locally, with emulated links: [docs/M3_LOCAL_TEST_REPORT.md](docs/M3_LOCAL_TEST_REPORT.md).

```sh
multilink-server new-key server.key    # prints the public key for the client
multilink-server new-psk psk.key
multilink-server check server.toml     # start from crates/multilink-server/server.example.toml
scripts/linux/server-network.sh show --wan eth0    # "apply" asks before changing anything
multilink-server run server.toml       # needs CAP_NET_ADMIN
```

Do not run it on a public address before ADR-0045 is implemented. It is accepted, but not built yet.

## What is not true yet

- **Update 2026-12-30:** the Linux server exists (see above). The next point describes 2026-12-29.
- Real UDP transport exists only as nonblocking `std::net::UdpSocket` wrappers tested on `127.0.0.1` loopback with virtual timestamps. No Linux TUN/NAT aggregation server, platform interface-bound sockets, Tokio/async runtime, Windows service or installer has been implemented. M2 simulator and M3 loopback are not internet measurements.
- No Wintun adapter has been created on this machine; no routes, DNS, firewall or proxy changes have been made.
- No real internet aggregation, failover or throughput has been measured; no simulation number in these documents is an internet measurement.
- Two Android phones have not been connected or characterized. The field test plan is pending ([docs/M1_PHONE_TEST_PLAN.md](docs/M1_PHONE_TEST_PLAN.md)); simultaneous USB tethering and duplicate-subnet behavior remain unverified.
- Secret handling is only **partially** zeroized: our `PrivateKey`/`Psk`/config types wipe on drop via `zeroize`, but `snow 0.10.3` internal handshake/transport state is opaque with no Drop/zeroize API and remains in memory; no mlock/crash-dump protection or DPAPI/Linux secret storage yet. Property tests exist (17 tests, bounded/fixed-seed defaults) and an independent Noise cipher-suite vector test exists, but fuzz targets and full independent MultiLink protocol/wire interop are not implemented; no security audit has occurred.

## Milestone status

1. **G1 (complete 2026-11-27):** Rust toolchain and MSVC Build Tools installed and verified.
2. **G2 (complete 2026-11-24):** read-only network discovery and limited reachability probes recorded.
3. **M1 implementation (complete and locally verified 2026-12-22):** native Win32 `discover`/`doctor`, interface-bound `probe`, PnP evidence + manual overrides, 46 tests, CI/license tooling and documentation. Changes are committed on `main`.
4. **M1 open field item (pending):** connect the two Android phones and execute [docs/M1_PHONE_TEST_PLAN.md](docs/M1_PHONE_TEST_PLAN.md); record the results or explicitly accept the unverified gap at M1 closure. No real USB-tether or simultaneous-path behavior is claimed yet.
5. **M2 (implementation, deterministic simulation, property tests and partial secret zeroization locally verified 2026-12-29; hosted CI green on `def2ad7`; not formally closed):** `multilink-proto` and `multilink-sim` (80 proto unit + 15 proto property + 2 config property + 18 sim tests = 161 total; 12/12 scenarios, 92/92 checks simulated for default seed and seeds 1–12; 12 benchmarks; 96 packages / 91 third-party; our secret types wipe on drop, `snow` internal state does not; independent Noise cipher-suite vector passes). Remaining M2 gaps: fuzz targets/smoke run, full key-state zeroization/secret storage, Linux/WSL2 run, full independent MultiLink protocol/wire interop. See [PROJECT_STATE.md](PROJECT_STATE.md) §9.4–§9.4.3 and §10.5. Repository (private): https://github.com/Twinion16/MultiLink; backend branch `agent/opencode-core`.
6. **M3 (in progress, first slice locally verified 2026-12-29):** `multilink-engine` portable client/server session engine + real UDP loopback transport (16 tests; plus 1 independent Noise vector; total **178 tests**), covering handshake, multi-path registration, encrypted data both directions, heartbeats/feedback, redundant same-seq copies, reconnect, limits and disconnect over real loopback UDP. **Not yet:** Linux TUN/nftables server, WSL2/interface-bound sockets, Windows Wintun/service, Tokio/config/JSON diagnostics, route/DNS/firewall changes (blocked until **G3** at M4), VPS/field tests (**G4**). Environment plans (`docs/APPROVAL_PLANS.md`) await approval. Exact commands/safety rules: [HANDOVER.md](HANDOVER.md).

## License

Approved at G0: **MIT OR Apache-2.0** for MultiLink's own code. `LICENSE-MIT` and `LICENSE-APACHE` are present with **MultiLink contributors** recorded as the provisional copyright holder (2026); confirm the final legal holder before public release. Third-party crate licenses are inventoried in `THIRD_PARTY_NOTICES.md` and checked by `scripts/check-licenses.ps1`/CI. The bundled Wintun DLL, when added, remains under WireGuard LLC's prebuilt-binary license; see [TECH_STACK.md](TECH_STACK.md) and [DECISIONS.md](DECISIONS.md).

## Security

Do not report security issues in public GitHub issues. See [SECURITY.md](SECURITY.md). A private security contact must be configured before the first release.
