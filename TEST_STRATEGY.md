# TEST STRATEGY — MultiLink

**Status:** Milestone 0 approved (G0); living document
**Last updated:** 2026-12-22
**Purpose:** Define how every claimed behavior is verified, what counts as evidence, and what is explicitly not tested.

A read-only Milestone 1 implementation exists and was locally verified on 2026-12-22 (46 tests passing; see §0). Planned tests for later milestones are listed below and are **not executed** unless recorded in §0 or a linked field report. Results are recorded with date, environment, commands and raw/redacted output.

---

## 0. M1 executed verification (2026-12-22)

**Scope:** standard-user read-only discovery, diagnostics and interface-bound TCP probes on Windows 11 Pro 10.0.26200 (`x86_64-pc-windows-msvc`, Rust 1.100.0). No Wintun, tunnel, route, DNS, firewall, proxy or adapter changes.

Commands (all exit `0`):

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pwsh -NoProfile -File scripts/check-licenses.ps1
```

| Suite | Location | Result |
|---|---|---|
| Unit tests | `crates/multilink-core/src/{config,discovery,doctor,probe}.rs` | 33 passed |
| Native discovery integration | `crates/multilink-core/tests/native_discovery.rs` | 3 passed |
| Interface probes | `crates/multilink-core/tests/interface_probe.rs` | 3 passed |
| CLI JSON/override/exit contracts | `crates/multilink-cli/tests/cli.rs` | 7 passed |
| **Total** | | **46 passed, 0 failed** |

Additional live evidence is recorded in [docs/M1_DISCOVERY.md](docs/M1_DISCOVERY.md) §5 and [PROJECT_STATE.md](PROJECT_STATE.md) §9.3:

- Native `GetAdaptersAddresses` + `GetIfEntry2` + `GetIpForwardTable2`: 24 real adapters (9 up, 15 down) on the latest run, filter pseudo-interfaces excluded, 56 routes (29 IPv4/27 IPv6), IPv4/IPv6 default routes via Wi-Fi; 16 adapters carried PnP bus/service/parent evidence.
- `doctor`: `ok=true`, 13 checks; warnings for `tunnel_adapters` and `usb_tether` (0 detected).
- Interface-bound probes: Wi-Fi `--interface WiFi --timeout-ms 3000` succeeded 2/2 for IPv4/IPv6 (25,281 us / 28,380 us). An earlier run hit a transient IPv6 1000 ms timeout (exit `2`) and retries at 1000/3000/5000 ms succeeded both families; recorded honestly.
- Manual override: `discover --override WiFi=tunnel --json` applied in memory (`manual` confidence, `manual_override` evidence) in live verification; unit/CLI tests cover config+CLI precedence, probe propagation, unmatched warning and invalid input.
- License script: 31 resolved packages (29 third-party) allowlisted and all listed in `THIRD_PARTY_NOTICES.md`.
- Safety recheck: standard user, no MultiLink/Wintun adapter, no `10.77.*` route, proxy off, no raw JSON committed; temporary JSON deleted.

**Not executed / pending:** two-phone USB-tether characterization ([docs/M1_PHONE_TEST_PLAN.md](docs/M1_PHONE_TEST_PLAN.md)); `cargo-deny` binary and GitHub Actions workflow; protocol/simulation tests; Wintun/route/DNS/service tests; VPS/field tests; performance/soak/security suites below. `discover`/`probe` JSON contract tests use loopback and live host data, not committed raw snapshots (to avoid committing MAC/private addresses).

---

## 1. Principles

1. **Test the risky logic first.** Protocol parsing, crypto, replay, reordering and scheduling are tested before Windows integration.
2. **Deterministic before live.** Simulation uses a virtual clock and seeded randomness. Live-network tests are for integration and field evidence, not for debugging basic logic.
3. **Simulated is labeled simulated.** WSL2 tests share one uplink. They validate protocol/NAT/failover logic, not real internet aggregation.
4. **Privileged tests are manual and consented.** Wintun, routes, DNS and firewall changes are never run in CI or without a dry-run and rollback.
5. **Evidence over assertion.** A test result is a command, an output, a capture, a metric snapshot or a signed field report.
6. **No fake tests.** A skipped, blocked or simulated test is reported as such. A mock is not a real result.
7. **Security tests are adversarial.** Assume malformed packets, replayed traffic, hostile clients and a compromised local user.

---

## 2. Test levels

| Level | What it proves | Environment | Runs in CI | Evidence |
|---|---|---|---|---|
| Static | Formatting, lints, licenses, advisories, secrets | Linux/Windows | Yes | CI log |
| Unit | Functions and state machines | Any | Yes | Test output |
| Property | Invariants over many inputs | Any | Yes | Test output, seeds |
| Fuzz | No panic/crash on malformed input | Linux nightly | Smoke only | Corpus, crash report |
| Simulation | Scheduler/reorder behavior under modeled paths | Any | Yes | Scenario JSON, seeds |
| Integration | Client/server over real UDP, TUN/NAT | WSL2/Docker | Linux only | Test log, metrics |
| Windows system | Wintun, routes, DNS, service, IPC | Elevated Windows | **No** | Manual report, captures |
| Field | Real VPS + phones/carriers | VPS + devices | **No** | Field report, raw data |
| Security | Replay, tamper, flood, privilege, leaks | Mixed | Partial | Security report |
| Performance/soak | Throughput, CPU, memory, stability | Mixed | Bench only | Bench/soak report |
| Recovery | Crash, reboot, sleep, uninstall | Mixed | Partial | Recovery log |
| Usability | A human can use it safely | Windows | No | Walkthrough notes |

---

## 3. Deterministic simulation

### 3.1 Design

`multilink-sim` provides:

- A **virtual clock**; no `sleep` or wall-clock dependence.
- **Path models** with configurable bandwidth, one-way delay, jitter, loss, burst loss, reordering, duplication, MTU and outage windows.
- A **packet source/sink** that generates IPv4-like payloads and records delivery order.
- A **scheduler and reorder buffer** under test, wired to the simulated paths.
- A **seed** for every random decision; the same seed reproduces the same run.
- Assertions for ordering, loss, duplication, buffer bounds and scheduler fairness.

### 3.2 Scenarios

| ID | Scenario | What it checks |
|---|---|---|
| SIM-001 | Two equal 10 Mbps paths, 20 ms RTT, 0% loss | Aggregation ≈ sum; no starvation; ordering |
| SIM-002 | 50 Mbps + 5 Mbps paths, 20/80 ms RTT | Weighting; no starvation; bounded reorder |
| SIM-003 | One path dies at t=5 s | Suspect at ~2 s; failover; session survives |
| SIM-004 | Path flaps every 3 s | Re-registration; no thrash; stable scheduling |
| SIM-005 | 5% random loss + 1% reordering | Reorder timeout; late drops; no unbounded growth |
| SIM-006 | Path MTU 1280 vs 1500 | Effective MTU; no fragmentation; fallback |
| SIM-007 | Eight paths, mixed health | Max-path handling; CPU/memory bounds |
| SIM-008 | Zero healthy paths | Bounded queue; drop policy; recovery |
| SIM-009 | Server restart | Client backoff; reconnect; no retry storm |
| SIM-010 | High BDP (100 ms RTT, 100 Mbps) | In-flight caps; replay window; reorder memory |
| SIM-011 | Duplicate/replayed packets | Replay window; first copy wins; counters |
| SIM-012 | Control packets interleaved with data | Reorder skip logic; no control delay |

### 3.3 Rules

- No wall-clock sleeps. If a test needs time, advance the virtual clock.
- Every random choice comes from the seeded RNG.
- A failing scenario prints the seed and a reproducible command.
- Throughput results are labeled **simulated** and never presented as internet measurements.

---

## 4. Unit tests

### 4.1 Protocol and crypto

| ID | Test | Pass condition |
|---|---|---|
| UNIT-PROTO-001 | Encode/decode every packet type | Round-trip equality; no trailing bytes |
| UNIT-PROTO-002 | Truncated, oversized and invalid-length packets | Typed error; no panic; no out-of-bounds read |
| UNIT-PROTO-003 | Unknown magic/version/type | Dropped silently or counted; no state change |
| UNIT-PROTO-004 | Inner header length mismatch | Rejected |
| UNIT-CRYPTO-001 | Valid Noise handshake | Both sides derive matching transport keys |
| UNIT-CRYPTO-002 | Wrong server key / client key / PSK | Handshake fails closed |
| UNIT-CRYPTO-003 | Stale/future handshake timestamp | Rejected outside ±120 s |
| UNIT-CRYPTO-004 | Out-of-order transport decrypt | `set_receiving_nonce` path works; AEAD verifies |
| UNIT-CRYPTO-005 | Tampered ciphertext/tag | Rejected; replay window not advanced |
| UNIT-REPLAY-001 | Boundaries 0, 1, 1023, 1024, 1025 | Correct accept/reject; window shifts |
| UNIT-REPLAY-002 | Duplicate and old packets | Dropped; counters increment |
| UNIT-REORDER-001 | In-order, single gap, multiple gaps | Correct delivery order |
| UNIT-REORDER-002 | Timeout skip and late packet | Gap skipped; late packet dropped/counted |
| UNIT-REORDER-003 | Buffer overflow | Oldest gap skipped; memory bounded |
| UNIT-SCHED-001 | Weights and deficit round robin | No starvation; distribution within tolerance |
| UNIT-SCHED-002 | In-flight cap and token bucket | No path exceeds cap; no busy loop |
| UNIT-SCHED-003 | Degraded/dead path removal | No packets scheduled on dead paths |
| UNIT-CONFIG-001 | Valid/invalid TOML | Typed errors; no panics; defaults documented |
| UNIT-CONFIG-002 | Unknown fields / bad ranges | Rejected or warned per policy |
| UNIT-DISC-001 | Adapter classification fixtures | Expected class + evidence for each fixture |
| UNIT-DISC-002 | Duplicate subnet detection | Warning emitted |
| UNIT-REDACT-001 | Log/diagnostic redaction | No keys/PSKs/payloads in output |
| UNIT-IPC-001 | IPC message validation | Oversized/unknown commands rejected |

### 4.2 Platform code

- Windows API wrappers are tested with recorded fixtures where possible.
- Code that cannot run on Linux is `#[cfg(windows)]` or Windows-only and tested manually on Windows.
- No test may require administrator rights unless it is explicitly in the Windows system suite.
- M1 evidence (2026-12-22): 46 tests in `multilink-core`/`multilink-cli` (unit tests in `multilink-core/src/` and Windows integration tests in `crates/multilink-core/tests/` and `crates/multilink-cli/tests/`) pass as a standard user. Loopback probe tests bind local listeners only; CLI tests exercise loopback targets, config/override precedence and clean up temporary config files.

---

## 5. Property tests

| ID | Property | Tool |
|---|---|---|
| PROP-PROTO-001 | Any byte sequence decodes to a typed error or a valid packet; never panics | `proptest` |
| PROP-PROTO-002 | Encode(decode(x)) == x for valid packets | `proptest` |
| PROP-REPLAY-001 | A sequence accepted by the window is never accepted twice | `proptest` |
| PROP-REORDER-001 | Delivered packets are unique and in non-decreasing sequence order | `proptest` |
| PROP-REORDER-002 | Buffer size never exceeds the configured cap | `proptest` |
| PROP-SCHED-001 | Every ready path receives traffic over a long run | `proptest` |
| PROP-SCHED-002 | No path exceeds its in-flight cap | `proptest` |
| PROP-CONFIG-001 | Valid configs round-trip; invalid configs never panic | `proptest` |

Property tests use bounded input sizes so CI stays fast. Longer runs are nightly.

---

## 6. Fuzzing

| ID | Target | Corpus | Budget |
|---|---|---|---|
| FUZZ-PKT-001 | Packet parser (all types, lengths, versions) | Valid packets + mutations | 60 s PR smoke; 1 h nightly |
| FUZZ-HS-001 | Handshake payload parser | Handshake messages | 60 s PR smoke; 1 h nightly |
| FUZZ-CTRL-001 | Control message parser | PING/PONG/PATH_*/ERROR | 60 s PR smoke |
| FUZZ-CFG-001 | TOML config parser | Example configs | 60 s PR smoke |
| FUZZ-CLI-001 | CLI argument parser | Argument combinations | Optional |

Rules:

- Fuzz targets must not require network access or admin.
- A crash is a release blocker until triaged.
- The corpus is checked in if small; otherwise a seed corpus is generated from tests.
- Fuzzing is not a substitute for unit/property tests.

---

## 7. Integration tests (local UDP, TUN/NAT)

Environment: WSL2 Kali (verified TUN), or a Linux VM/container.

| ID | Test | Pass condition |
|---|---|---|
| INT-001 | Client/server handshake over UDP | Session established; keys match; no plaintext |
| INT-002 | Two paths registered | Both paths carry traffic; server sees both endpoints |
| INT-003 | One path loss | Failover within target; session survives |
| INT-004 | Server restart | Client reconnects with backoff; new session |
| INT-005 | NAT/forwarding | Client reaches an external host through the tunnel |
| INT-006 | DNS proxy | Queries resolve through `10.77.0.1`; no physical DNS |
| INT-007 | Metrics/status | Counters match observed traffic |
| INT-008 | MTU/PMTU | 1400-byte inner packets pass; smaller path falls back |
| INT-009 | Reorder/loss injection | `tc netem` on the WSL2 side; ordering preserved |
| INT-010 | Path rebind | Source port change re-registers after auth |
| INT-011 | Session limits | Max paths/sessions enforced; clear errors |
| INT-012 | Graceful shutdown | No leaked sockets/TUN; client gets a clear close |

Notes:

- `tc netem` requires root **inside WSL2**, not on Windows. It changes only the VM's network namespace. Still, record what was changed and restore it.
- WSL2 shares the Windows host uplink. Results are labeled **local**, not field.
- Docker tests use `--cap-add=NET_ADMIN --device /dev/net/tun`; no `--privileged`.

---

## 8. Windows system tests (privileged, manual)

These tests require administrator approval. Run them on a test machine or after a restore point. Every test has a dry-run and a rollback.

| ID | Test | Pass condition | Rollback |
|---|---|---|---|
| WIN-001 | Wintun adapter create/open/close | Adapter appears with expected name/GUID; close removes it | Close handle; remove adapter if needed |
| WIN-002 | Wintun packet I/O | Ping/HTTP through the adapter; no corruption | Stop client; close adapter |
| WIN-003 | Route add/remove | `/1` + `/32` routes added; removed on disconnect | Delete owned routes |
| WIN-004 | Default route preserved | Original default route still present | Restore from journal |
| WIN-005 | DNS set/restore | Wintun DNS set; original DNS restored | Restore from journal |
| WIN-006 | Crash recovery | Kill process; adapter/routes/DNS cleaned or reconciled | Startup reconciliation |
| WIN-007 | Reboot recovery | After reboot, no stale state; client can reconnect | Manual cleanup if needed |
| WIN-008 | Sleep/resume | Paths re-probe; session recovers or rehandshakes | Reconnect |
| WIN-009 | USB unplug/replug | Path removed/added; session survives | Replug |
| WIN-010 | Duplicate tether subnets | Both paths usable, or limitation documented | Disconnect |
| WIN-011 | IPv6 leak | No IPv6 bypass in strict mode; documented otherwise | Restore IPv6 policy |
| WIN-012 | DNS leak | No physical DNS in strict mode; capture proves it | Restore DNS |
| WIN-013 | IPC ACL | Unprivileged user denied; authorized user allowed | Remove test user/ACL |
| WIN-014 | Service start/stop | Starts at boot; stops cleanly; no orphan adapter | SCM stop |
| WIN-015 | Wintun DLL tamper | Modified DLL rejected by hash/signature | Restore DLL |
| WIN-016 | Uninstall | Service/adapter/routes/DNS removed; internet works | Reinstall |

### 8.1 Leak test method

Do not rely only on a website. Use a local or controlled endpoint plus packet capture:

1. Start a local DNS resolver and an IPv6-only test service.
2. Capture on the physical interfaces and Wintun during a connection.
3. Query a unique name and connect to the IPv6 service.
4. Verify the query/connection goes through the tunnel (or is blocked), not the physical interface.
5. Record the capture with payloads redacted.

### 8.2 Privileged test protocol

Before each test:

- Print the exact commands/API calls and expected changes.
- Record the current adapter/route/DNS state.
- Get explicit user approval.
- Have a rollback command ready.

After each test:

- Verify the rollback.
- Record the result and any side effects.
- Do not leave test routes, DNS or firewall rules behind.

---

## 9. Field tests (VPS + phones)

Environment: public VPS, laptop Wi-Fi, two Android phones on independent connections (for example, home Wi-Fi and mobile data).

| ID | Test | Pass condition | Evidence |
|---|---|---|---|
| FIELD-001 | Per-path baseline | Each path measured independently with `iperf3`/`curl` | JSON/CSV, timestamps |
| FIELD-002 | Single-flow tunnel | Throughput clearly exceeds best single path, or explained | `iperf3` output |
| FIELD-003 | Multi-flow tunnel | Aggregate approximates sum, within targets | `iperf3 -P` output |
| FIELD-004 | Failover | Disable Wi-Fi / unplug USB; session survives; recovery measured | Timeline, logs |
| FIELD-005 | Latency/jitter | Ping/HTTP latency under load; no pathological bufferbloat | `ping`, `mtr`, logs |
| FIELD-006 | 30-minute soak | No crash/leak; memory stable; throughput stable | Metrics, logs |
| FIELD-007 | Data usage | Client/server counters roughly match | Metrics |
| FIELD-008 | Server reboot | Client reconnects; no manual config | Timeline |
| FIELD-009 | Phone reconnect | Unplug/replug; path returns; no session loss | Timeline |
| FIELD-010 | Carrier variability | Record signal/technology; note throttling/blocking | Notes |

Field report must include:

- date/time and location,
- laptop model/OS,
- phone models, Android versions, carriers, signal/technology,
- server provider/region/uplink,
- commands and raw results,
- what was measured vs what is a target,
- caveats and failures.

No field number is generalized beyond the tested topology.

---

## 10. Security and adversarial tests

| ID | Test | Pass condition |
|---|---|---|
| SEC-001 | Replay/duplicate/tamper | Rejected; counters; no state corruption |
| SEC-002 | Handshake flood | Rate limits hold; server stays responsive |
| SEC-003 | Session/path exhaustion | Caps enforced; clear errors; no OOM |
| SEC-004 | Path spoofing / forged PATH_HELLO | Rejected without valid AEAD |
| SEC-005 | NAT rebind hijack | Only authenticated endpoint updates |
| SEC-006 | Key file permissions | Windows ACL / Linux `0600` verified |
| SEC-007 | Log/diagnostic redaction | No keys/PSKs/payloads/private IPs in privacy mode |
| SEC-008 | Config injection | No shell/command execution; schema validation |
| SEC-009 | IPC privilege | Unprivileged user denied; no raw key retrieval |
| SEC-010 | Wintun DLL tamper | Hash/signature mismatch rejected |
| SEC-011 | Dependency audit | `cargo-deny`/`cargo-audit` clean or documented |
| SEC-012 | Secret scan | No secrets in repo/history/fixtures |
| SEC-013 | DNS/IPv6 leak | Capture proves policy |
| SEC-014 | Crash dump/secret exposure | No keys in default logs/dumps |

Security tests are run in M2–M7 and repeated before release.

---

## 11. Performance and soak

| ID | Test | Target | Notes |
|---|---|---|---|
| PERF-001 | Codec/crypto microbench | Record baseline | Criterion; no pass/fail initially |
| PERF-002 | Single-flow throughput (simulation) | ≥90% of sum on equal paths | Simulated |
| PERF-003 | Single-flow throughput (asymmetric simulation) | ≥80% of sum, no starvation | Simulated |
| PERF-004 | Tunnel overhead at 1400 MTU | ≤5% bytes | Packet-size accounting |
| PERF-005 | CPU at 200 Mbps aggregate | ≤1 core on reference laptop | Measured |
| PERF-006 | Client memory steady state | ≤200 MB | Measured |
| PERF-007 | Reorder added latency | ≤10 ms p95 default | Simulation |
| PERF-008 | 24-hour soak | No crash/leak; stable memory | Local/field |
| PERF-009 | Handshake rate | Meets configured limits | Load test |
| PERF-010 | Server throughput | Meets VPS/uplink capacity | Field |

Targets are acceptance criteria, not results. Report the machine, build, topology and date.

---

## 12. Recovery tests

| ID | Test | Pass condition |
|---|---|---|
| REC-001 | Kill client process | Adapter/routes/DNS cleaned or reconciled; internet works |
| REC-002 | Kill server process | Client reconnects with backoff; no retry storm |
| REC-003 | Reboot Windows | No stale state; service starts; client can connect |
| REC-004 | Sleep/resume | Paths re-probe; session recovers/rehandshakes |
| REC-005 | Uninstall | Service/adapter/routes/DNS/firewall removed; internet works |
| REC-006 | Power loss (test VM) | No persistent broken state; journal recovers |
| REC-007 | USB driver reset | Path removed/added; session survives |

Recovery is a release blocker. A product that breaks the user's internet on crash is not shippable.

---

## 13. Usability and accessibility

| ID | Test | Pass condition |
|---|---|---|
| UX-001 | New-user walkthrough | Phones connected → bonded in under two minutes after setup |
| UX-002 | Error comprehension | A non-expert can understand and act on common errors |
| UX-003 | No fake data | Simulated/stale data is labeled; no invented speeds |
| UX-004 | Confirmation flow | Privileged changes show a clear summary and require consent |
| UX-005 | Keyboard/screen reader | Core actions are keyboard accessible; labels are meaningful |
| UX-006 | Disconnect clarity | User can always disconnect and restore networking |

Usability tests are manual and recorded with notes/screenshots. Screenshots must not contain secrets.

---

## 14. CI and automation

### 14.1 CI jobs

**Current state (2026-12-22):** `.github/workflows/ci.yml` runs a Windows fmt/clippy/test job and a dependency-policy job with `scripts/check-licenses.ps1` plus `cargo deny check`; `deny.toml` and `THIRD_PARTY_NOTICES.md` exist and the local license script passes. The workflow has not been executed on GitHub Actions and `cargo-deny` was not installed/run locally. The matrix below is the target; `nextest`, `audit`, fuzzing and coverage jobs are planned for later milestones.

| Job | Runner | Command/scope |
|---|---|---|
| `fmt` | Ubuntu | `cargo fmt --all --check` |
| `clippy` | Ubuntu + Windows | `cargo clippy --workspace --all-targets -- -D warnings` |
| `test-linux` | Ubuntu | `cargo nextest run --workspace` (non-privileged) |
| `test-windows` | Windows | Non-privileged tests; build check for `cfg(windows)` |
| `deny` | Ubuntu | `cargo deny check` |
| `audit` | Ubuntu | `cargo audit` |
| `fuzz-smoke` | Ubuntu nightly | Short fuzz runs |
| `coverage` | Ubuntu | `cargo llvm-cov` (non-blocking initially) |

### 14.2 Not in CI

- Wintun adapter creation.
- Route/DNS/firewall changes.
- VPS deployment.
- Phone tethering.
- Any test requiring administrator rights.

These are manual suites with recorded evidence.

### 14.3 Flaky tests

- A flaky test is quarantined and tracked, not ignored.
- Simulation tests must be deterministic; flakiness indicates a real bug or a wall-clock dependency.
- Do not "fix" a flaky test by adding sleeps.

---

## 15. Test data and evidence

### 15.1 Storage

```text
tests/
├─ fixtures/                 # synthetic packets, configs, adapter snapshots
├─ integration/              # scripts and expected outputs
└─ field/
   └─ YYYY-MM-DD-<topology>/
      ├─ README.md           # what was tested, devices, commands
      ├─ results.json        # raw metrics
      ├─ iperf3.txt
      ├─ ping.txt
      ├─ logs/               # redacted
      └─ captures/           # redacted pcaps, if needed
```

### 15.2 Redaction

- Use synthetic keys and PSKs in fixtures.
- Redact private IPs, MAC addresses, public IPs, phone numbers and carrier identifiers unless the user approves retaining them.
- Packet captures should contain headers only, or be redacted, because payloads may contain personal data.
- Never commit real keys, PSKs, tokens or credentials.

### 15.3 Evidence quality

A result is credible when it includes:

- build/commit,
- date/time,
- machine and OS,
- network topology,
- exact command,
- raw output,
- whether it was simulated, local or field.

A screenshot without a command is weak evidence. A number without a label is not evidence.

---

## 16. Traceability matrix

| Requirement group | Tests |
|---|---|
| FR-001–FR-008 (discovery) | UNIT-DISC-001/002, M1 field characterization, WIN-010 |
| FR-010–FR-019 (sessions/paths) | UNIT-CRYPTO-001–005, INT-001/002/004/010/011, SIM-003/004/009 |
| FR-020–FR-030 (data plane) | UNIT-PROTO-001–004, UNIT-REPLAY-001/002, UNIT-REORDER-001–003, SIM-001–012 |
| FR-040–FR-049 (Windows) | WIN-001–016, REC-001–007 |
| FR-050–FR-057 (server) | INT-001–012, FIELD-001–010 |
| FR-060–FR-065 (UX) | UX-001–006 |
| FR-070–FR-073 (config/diagnostics) | UNIT-CONFIG-001/002, UNIT-REDACT-001, SEC-007/008 |
| NFR-001–009 (performance) | PERF-001–010, SIM-001/002 |
| NFR-020–027 (security) | SEC-001–014, UNIT-CRYPTO, FUZZ-* |
| NFR-030–034 (reliability) | SIM-003/004/009, INT-003/004/012, REC-001–007 |
| NFR-040–044 (compatibility) | WIN-001–016, FIELD-001–010 |
| NFR-050–054 (maintainability) | CI, static analysis, benchmarks |
| NFR-060–063 (legal/licensing) | `cargo-deny`, license audit, docs review |

---

## 17. Release test checklist

Before v1.0:

- [ ] Static checks clean (`fmt`, `clippy`, `deny`, `audit`, secret scan).
- [ ] Unit/property/integration tests pass.
- [ ] Fuzz smoke/nightly runs have no open crashes.
- [ ] Simulation scenarios meet targets or gaps are documented.
- [ ] Windows system tests pass on build 26200.
- [ ] DNS/IPv6 leak tests pass or limitations are disclosed.
- [ ] Crash/reboot/sleep/uninstall recovery tests pass.
- [ ] Field tests pass with the documented topology.
- [ ] Performance/soak targets met or gaps disclosed.
- [ ] Security review has no open critical/high findings.
- [ ] Installer/uninstaller clean.
- [ ] Third-party notices and licenses complete.
- [ ] Release notes state limitations and evidence.

---

## 18. Limitations

- Local WSL2 tests cannot prove independent internet paths.
- Field results apply only to the tested phones, carriers, locations and server.
- Simulation is a model; it can miss real-world behavior.
- Fuzzing finds some bugs, not all.
- No formal verification.
- A test pass does not prove the absence of vulnerabilities.
- Windows build 26200 behavior may differ from other Windows 11 builds.
- Carrier tethering behavior can change without notice.
- M1 classifier tests cover PnP enumerator/service/parent evidence, description heuristics, generic USB Ethernet non-tether behavior and manual override parsing/precedence/warnings; real two-phone USB-tether classification and field behavior are still pending.
- External probe results depend on network conditions: a single IPv6 probe timed out at 1000 ms and succeeded on retry, so probe failures must be interpreted with retries and network evidence.

These limitations must appear in release notes and field reports.
