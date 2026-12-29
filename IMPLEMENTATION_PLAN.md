# IMPLEMENTATION PLAN — MultiLink

**Status:** Milestone 0 approved (G0); G2 complete; G1 complete; M1 non-hardware implementation complete and locally verified (two-phone characterization pending); M2 code, deterministic simulation, property tests and partial secret zeroization implemented and locally verified, M2 review/fuzz-smoke/full-zeroization/Linux gaps open; M3 first portable engine + real UDP loopback slice implemented and locally verified, environment approval plans pending
**Last updated:** 2026-12-29
**Scope:** M1–M7 work breakdown, estimates, dependencies, approval gates.
**Assumption:** one full-time engineer, five working days per week, familiar with Rust and Windows networking but new to this codebase.

A read-only M1 implementation exists and is locally verified; M1 formal closure awaits the two-phone field characterization and review. M2 protocol core (`multilink-proto`), deterministic simulator (`multilink-sim`), property tests, partial secret zeroization and an independent Noise cipher-suite vector are implemented and locally verified; the M3 `multilink-engine` first slice is implemented/tested over real loopback UDP (**178 workspace tests total**). Fuzz smoke, full `snow` state zeroization, Linux/WSL2 run, full independent MultiLink protocol/wire interop, and M3 Linux TUN/NAT/Wintun/interface-bound integration remain open. Hosted GitHub Actions CI (including `cargo-deny`) passes on `def2ad7`; environment setup plans (`docs/APPROVAL_PLANS.md`) await approval. This plan is not an authorization to run privileged commands.

---

## 1. Planning principles

1. **Protocol before platform.** Build and test the wire format, replay/reorder and scheduler without Windows APIs first. This de-risks the hard logic before privileged integration.
2. **Simulation before the internet.** A deterministic simulator with virtual delay/loss/bandwidth proves behavior without a VPS or phones.
3. **Local server before VPS.** WSL2 validates TUN, NAT and client/server integration. It cannot prove independent paths.
4. **Read-only before privileged.** Discovery and probing are standard-user operations. Wintun, routes and DNS come later with explicit consent.
5. **One milestone, one demo.** Every milestone ends with evidence: tests, JSON output, captures, a written result, and a user review.
6. **No fake progress.** A task is done only when its acceptance test passes. Simulated results are labeled simulated.

---

## 2. Estimate summary

| Milestone | Scope | Estimate (engineer-days) | Depends on | Gate |
|---|---|---:|---|---|
| M0 | Research, architecture, docs | 2–3 (complete) | — | **G0 approved 2026-11-24** |
| M1 | Discovery CLI and environment characterization | 6–10 | G1 complete; G2 complete | M1 field evidence pending (implementation complete) |
| M2 | Protocol core and deterministic simulation | 12–18 | M1 | M2 review (code/simulation verified; fuzz-smoke/zeroization gaps open) |
| M3 | Local Linux server integration | 8–12 | M2 | M3 review / v0.1 |
| M4 | Wintun, routes, DNS, Windows service | 10–16 | M3, G3 privileged approval | M4 review / v0.2-alpha |
| M5 | VPS and two-phone field validation | 6–10 | M4, G4 VPS approval | M5 review / v0.2 |
| M6 | Desktop application | 8–14 | M4; can overlap M5 | M6 review / v0.9 |
| M7 | Hardening, installer, release | 8–12 | M5, M6 | **G5: release approval** / v1.0 |
| **Total** | | **58–92** | | |

- **Optimistic:** 58 engineer-days ≈ 12 weeks.
- **Likely:** ~75 engineer-days ≈ 15 weeks.
- **Pessimistic:** 92 engineer-days ≈ 18.5 weeks.
- **With 15–20% contingency:** 67–110 engineer-days ≈ 13–22 weeks (3–5 months).
- **Production hardening beyond M7:** 4–8 additional weeks for audits, long-duration testing, documentation polish and release engineering.

Part-time work multiplies the calendar time. A second engineer can parallelize M6 with M5 and some M2/M3 test work, but the critical path remains M1 → M2 → M3 → M4 → M5 → M7.

---

## 3. Critical path and parallel work

```mermaid
flowchart LR
  G0["G0 approved"] --> G1["G1 install toolchain"]
  G1 --> M1["M1 discovery<br/>6–10 d"]
  M1 --> M2["M2 protocol + sim<br/>12–18 d"]
  M2 --> M3["M3 local server<br/>8–12 d"]
  M3 --> M4["M4 Wintun + service<br/>10–16 d"]
  M4 --> M5["M5 VPS + phones<br/>6–10 d"]
  M4 --> M6["M6 desktop UI<br/>8–14 d"]
  M5 --> M7["M7 hardening + release<br/>8–12 d"]
  M6 --> M7
  M7 --> G5["G5 release"]
```

- **Critical path:** G0 → G1 → M1 → M2 → M3 → M4 → M5 → M7.
- **Parallel:** M6 can start after M4 and overlap M5. Documentation and test fixtures can be written alongside each milestone.
- **Do not parallelize** M2 and M4: the protocol must be stable enough before Wintun integration, or debugging becomes ambiguous.
- **Do not start M5** until M4 has a working local tunnel and crash recovery; otherwise field failures are unattributable.

---

## 4. Approval gates

| Gate | When | What the user approves | What is blocked until approval |
|---|---|---|---|
| **G0** | End of M0 | Architecture, protocol direction, license, milestone plan | All implementation | **Approved 2026-11-24** |
| **G1** | Before M1 | Install Rust, VS Build Tools, Windows SDK (administrator) | Compiling any Rust code | **Complete and verified 2026-11-27** |
| **G2** | Before M1 probes | Read-only adapter/route/DNS discovery and reachability probes | None — completed 2026-11-24 with no changes | **Complete 2026-11-24** |
| **G3** | Before M4 privileged tests | Wintun adapter creation, route/DNS changes, firewall rules; dry-run and rollback plan | Wintun/route/DNS work |
| **G4** | Before M5 | VPS spend, public UDP exposure, SSH access, two-phone field test | Real internet tests |
| **G5** | Before v1.0 | Release artifacts, code signing, public distribution | Public release |

Each gate requires a written summary of what will change, how to roll back, and what evidence will be collected. A gate approval is not blanket permission for later destructive operations.

---

## 5. Milestone 1 — Discovery CLI and environment characterization

**Goal:** Prove we can see every adapter, route and candidate path on Windows without changing system configuration, and characterize the two phones.

**Duration:** 6–10 engineer-days.
**Dependencies:** G1 toolchain (complete 2026-11-27); G2 read-only discovery (complete 2026-11-24).
**Output:** `multilink discover --json`, `multilink doctor`, `multilink probe`, a recorded environment report, and a phone characterization note.

**Current status (2026-12-22; CI follow-up 2026-12-29):** native discovery, diagnostics, interface probes, PnP evidence and read-only config/CLI overrides are implemented and verified with 46 passing tests, CI/license tooling and docs; see [docs/M1_DISCOVERY.md](docs/M1_DISCOVERY.md) and [PROJECT_STATE.md](PROJECT_STATE.md) §9.3. M1 remains open for formal closure pending two-phone field characterization ([docs/M1_PHONE_TEST_PLAN.md](docs/M1_PHONE_TEST_PLAN.md)). Hosted GitHub Actions CI (including `cargo-deny`) passes on `def2ad7`; `cargo-deny` is still not installed locally.

| Task | Description | Estimate | Depends on | Done when | Current status |
|---|---|---:|---|---|---|
| M1-T1 | Workspace scaffold: Cargo workspace, `rust-toolchain.toml`, CI, `cargo-deny`, formatting, error/config skeleton | 1 d | G1 | `cargo fmt`, `clippy`, tests pass | **Done:** workspace, pinned toolchain, config errors, CI workflow, `deny.toml`, notices/license check script; local fmt/clippy/test/license checks pass; hosted CI including `cargo-deny` passes on `def2ad7`; `cargo-deny` binary not installed locally |
| M1-T2 | Windows adapter enumeration with `GetAdaptersAddresses` + `GetIfEntry2`; all required fields | 1–2 d | M1-T1 | JSON contains every adapter with fields | **Done:** native path verified on 24 adapters; filter pseudo-interfaces excluded; optional data may be null with notes |
| M1-T3 | Route and DNS enumeration with `GetIpForwardTable2`; default route/gateway analysis | 1 d | M1-T2 | JSON identifies default route per adapter and warns on shared gateway/subnet | **Done:** 56 routes/default routes/metrics verified; duplicate-prefix/gateway warnings implemented and unit/synthetic-tested, unverified with phones |
| M1-T4 | Adapter classification with evidence (Wi-Fi, Ethernet, USB tether, Bluetooth, virtual, loopback) plus per-interface reachability probes | 1–2 d | M1-T2 | Each adapter has class/evidence; probes run without admin; manual override documented | **Done:** PnP bus/service/parent evidence + manual overrides implemented/tested; probes verified both families; live PnP evidence on 16 adapters |
| M1-T5 | CLI output (`discover --json`, human table) and `doctor` checks | 1 d | M1-T3, M1-T4 | Tests pass; `doctor` gives actionable findings | **Done:** human/JSON output, probe CLI, exit codes and 13 doctor checks implemented/tested |
| M1-T6 | Tests, fixtures, docs, and phone characterization plan | 1–3 d | M1-T2–M1-T5 | Tests pass; report records what was and was not verified | **Partial:** 46 tests and docs/plan complete; phone characterization pending; no raw JSON fixtures committed |

**M1 exit criteria (status 2026-12-22):**

- [x] `discover --json` enumerates every adapter and the required fields (optional values may be null with notes).
- [ ] USB tether classification is verified with both phones (or explicitly marked unverified if phones are unavailable) — **pending**; phones marked unverified in [docs/M1_PHONE_TEST_PLAN.md](docs/M1_PHONE_TEST_PLAN.md) and `PROJECT_STATE.md`.
- [x] USB tether classification uses PnP device/bus evidence and has a manual override (FR-004) — **implemented and verified by unit/CLI tests and live host PnP evidence**; real phone behavior still pending field characterization.
- [x] Per-interface probes work without administrator rights.
- [x] No routes, DNS, firewall or adapter state is changed.
- [x] Unit and integration tests pass (46 total) and local license/notices check passes.
- [x] The environment report is recorded in `PROJECT_STATE.md` and `docs/M1_DISCOVERY.md`.

**M1 non-goals:** no Wintun, no tunnel, no route changes, no service, no UI.

---

## 6. Milestone 2 — Protocol core and deterministic simulation

**Goal:** Implement and prove the wire format, Noise handshake, replay window, reorder buffer and scheduler without Windows or a real network.

**Duration:** 12–18 engineer-days.
**Dependencies:** M1.
**Output:** `multilink-proto` and `multilink-sim` with deterministic tests, benchmarks and fuzz targets.

**Current status (2026-12-29, including property tests, hosted CI, partial zeroization and M3 engine/real UDP loopback slice):** `multilink-proto` implements the codec, `snow` `IKpsk2` handshake wrapper, replay window, session transport, bounded reorder buffer and WDRR scheduler (80 unit tests + 15 property tests; partial `zeroize` wiping for our own secret types). `multilink-core` adds 2 config property tests; `multilink-sim` wires the protocol into a seeded virtual-clock simulator with 12 scenarios (18 tests); `multilink-engine` adds a portable client/server session engine + real UDP loopback wrappers (16 tests); `cargo run -q -p multilink-sim -- run-all` reports **12/12 scenarios, 92/92 checks** for the default seed and seeds 1–12. Workspace total: **178 tests**; fmt, strict clippy, tests and `scripts/check-licenses.ps1` (96 resolved packages / 91 third-party; M2 baseline 87/83) pass. Criterion benchmarks recorded in `TEST_STRATEGY.md` §0.1. Hosted CI run `52515115405` on `def2ad7` passed both jobs (Windows fmt/clippy/test + license script/`cargo-deny`). **Still open:** fuzz targets/smoke run (Plan B), full `snow 0.10.3` internal-state zeroization/secret storage, Linux/WSL2 compilation/test run (Plan A), full independent MultiLink wrapper/wire interop (Noise cipher-suite vector passes ADR-0043); local `cargo-deny` binary not installed. Real UDP/loopback engine exists, but no Linux TUN/NAT server, platform interface binding, Wintun or client/server binaries yet. See `PROJECT_STATE.md` §9.5/§9.5.1, `TEST_STRATEGY.md` §0.1.4/§0.1.5 and ADR-0041/0042/0043.

| Task | Description | Estimate | Depends on | Done when | Current status (2026-12-26) |
|---|---|---:|---|---|---|
| M2-T1 | Packet codec: common prefix, encrypted header, inner header, control messages, length validation | 2–3 d | M1 | Round-trip and malformed-input tests pass; property tests cover arbitrary bytes | **Done:** 13 codec unit tests plus `PROP-PROTO-001`/`PROP-PROTO-002` property tests (arbitrary bytes, round trips, canonical re-encode); fuzz smoke remains open under M2-T7 |
| M2-T2 | Noise handshake wrapper with `snow`; pinned server key, client key, PSK; test vectors | 2–3 d | M2-T1 | Handshake succeeds with valid keys and fails closed with wrong key/PSK/timestamp | **Done (with limitations):** 17 handshake tests (valid, wrong key/PSK/timestamp, allowlist, versions, session_id 0, fixed test-only ephemeral, partial zeroize); `snow` 0.10.3; own secret types wipe on drop (ADR-0040), `snow` internal state is not wiped; independent Noise cipher-suite vector passes (ADR-0043); full MultiLink wire interop vectors still pending |
| M2-T3 | Session sequence, nonce handling, replay window | 1–2 d | M2-T2 | Boundary tests pass (0, 1, 1023, 1024, 1025, duplicates, wraparound); window commits only after AEAD | **Done:** 7 replay + 14 transport tests cover boundaries, duplicates, tamper and commit-after-AEAD |
| M2-T4 | Bounded reorder buffer with timeout, skip, late-drop and overflow behavior | 2–3 d | M2-T3 | In-order, single gap, multiple gaps, timeout, overflow, late packets and interleaved control packets pass | **Done:** 15 reorder tests; sequential gap-deadline hold-latency caveat recorded (ADR-0035, SIM-007) |
| M2-T5 | WDRR scheduler with pacing, weights, in-flight caps and health feedback | 3–4 d | M2-T3 | Statistical tests with fixed seeds; no starvation; weights respond to RTT/loss/queue delay | **Done:** 14 scheduler tests plus seeded simulator scenarios; deterministic tests, no starvation; hold/pacing caveats documented |
| M2-T6 | Deterministic simulator: virtual clock, path delay/loss/bandwidth/reorder, scenarios | 1–2 d | M2-T4, M2-T5 | Scenarios reproduce exactly with a seed; no wall-clock sleeps | **Done:** 18 simulator tests; 12 scenarios; same seed identical, 12/12 & 92/92 for seeds 1–12; all results labeled simulated |
| M2-T7 | Benchmarks and fuzz targets | 1 d | M2-T1–M2-T5 | Criterion benchmarks recorded; fuzz targets run for a fixed budget without crashes | **Partial:** 12 Criterion benchmarks recorded (baseline in `TEST_STRATEGY.md` §0.1); fuzz targets and smoke run not implemented |

**M2 exit criteria (status 2026-12-26):**

- [x] Codec, handshake, replay, reorder and scheduler pass deterministic tests (79 unit tests in `multilink-proto`; see `PROJECT_STATE.md` §9.4 and `TEST_STRATEGY.md` §0.1).
- [x] Simulation covers 2–4 paths with delay, loss, bandwidth changes, outages and reordering — **simulated:** 2-path scenarios (SIM-001–006, SIM-008–012) plus an 8-path mixed-health scenario (SIM-007); 3–4 path counts are not separate scenarios. Throughput remains modeled only.
- [ ] No panics on malformed input in the fuzz smoke run — **unmet:** malformed-input unit tests exist, but no fuzz targets or `cargo-fuzz` smoke run exist yet.
- [x] Benchmarks record codec/crypto/reorder/scheduler cost (12 Criterion benchmarks; canonical baseline in `TEST_STRATEGY.md` §0.1; 2-core laptop microbenchmarks only).
- [x] Protocol docs and test vectors are updated — `docs/PROTOCOL.md` documents M2 constants/rules; deterministic unit tests and simulator scenarios serve as executable vectors (no independent-implementation interop vectors yet).

**M2 non-goals:** no Wintun, no real UDP, no server, no UI. Fuzz coverage and full `snow` internal-state zeroization/secret storage were not completed in M2 and are tracked for closure; property tests were added in the 2026-12-26 follow-up (ADR-0038), partial zeroization of our own secret types was added on 2026-12-29 (ADR-0040), and M2/M3 protocol scope decisions were resolved in ADR-0042. `multilink-engine` (ADR-0041) begins M3 separately.

---

## 7. Milestone 3 — Local Linux server integration

**Goal:** Run a real client and server over UDP in WSL2, with TUN, NAT, two paths and failover, and measure the result.

**Duration:** 8–12 engineer-days.
**Dependencies:** M2.
**Output:** `multilink-server`, a local integration harness, nftables setup script, metrics/logs, and a v0.1 demo.

| Task | Description | Estimate | Depends on | Done when |
|---|---|---:|---|---|
| M3-T1 | Linux UDP server skeleton with TUN `multilink0`, config, graceful shutdown | 2–3 d | M2 | Server starts, creates TUN, reads/writes packets, shuts down cleanly |
| M3-T2 | Session/path manager, handshake, allowlist, path registry, limits | 2–3 d | M3-T1 | Client authenticates; multiple paths register; limits enforced |
| M3-T3 | nftables setup script and docs; IP forwarding, masquerade, MSS clamp | 1–2 d | M3-T1 | Script prints exact commands, requires confirmation, and a client can reach the internet through the tunnel |
| M3-T4 | Client engine integration over real UDP; two local paths; scheduler/reorder wired | 1–2 d | M3-T2 | A TCP flow through the tunnel completes; packets are ordered; failover works |
| M3-T5 | Integration tests: 2 paths, path loss, reconnect, reorder, MTU, metrics | 1 d | M3-T4 | Tests pass in WSL2; results are labeled simulated/shared-uplink |
| M3-T6 | Metrics, structured logs, status JSON | 1 d | M3-T2 | Metrics show sessions/paths/throughput/loss; logs contain no secrets |

**M3 progress (2026-12-30):** M3-T1 to M3-T6 are implemented and tested in WSL2 network namespaces; results in [docs/M3_LOCAL_TEST_REPORT.md](docs/M3_LOCAL_TEST_REPORT.md). The server uses the standard library, `nix` and `toml` instead of Tokio (ADR-0051), and the status is a JSON file.

**Earlier progress (2026-12-29):** first portable slice implemented in `multilink-engine`: client/server session state machines, path registration, PING/PONG feedback, scheduler/reorder integration, reconnect, limits/rate-limiting, redundant same-seq copies, in-memory metrics/events and nonblocking real UDP wrappers; 16 tests including 2 real `127.0.0.1` loopback UDP integration tests. **Partial:** M3-T2 session/path core is implemented portably in Rust (no OS I/O); M3-T4 portable client engine + real UDP loopback done (TUN/Wintun wiring pending); M3-T6 raw Rust metrics structs exist (JSON/structured logs pending); M3-T1/T3 Linux TUN/nftables server and M3-T5 WSL2 integration are **blocked on environment approval** (`docs/APPROVAL_PLANS.md` Plan A) and not implemented yet. See `PROJECT_STATE.md` §9.5 and ADR-0041/0042.

**M3 exit criteria:**

- Client and server run in WSL2 with TUN and NAT.
- Two paths carry a single TCP flow; packets are reconstructed in order.
- Killing one path causes failover within the target and the session survives.
- Server restart allows client reconnection within the target.
- Throughput and overhead are measured in the local topology and labeled as such.
- No Windows system changes are made.

**M3 non-goals:** no Wintun, no real independent paths, no VPS, no desktop UI.

---

## 8. Milestone 4 — Wintun, routes, DNS and Windows service

**Goal:** Make the tunnel system-wide on Windows, with a service, safe rollback and crash recovery.

**Duration:** 10–16 engineer-days.
**Dependencies:** M3, G3 privileged approval.
**Output:** `multilinkd` service, Wintun adapter, route/DNS manager, IPC, crash recovery, privileged test report.

| Task | Description | Estimate | Depends on | Done when |
|---|---|---:|---|---|
| M4-T1 | Wintun DLL verification and adapter create/open/close; stable GUID; LUID | 1–2 d | M3, G3 | Adapter appears with expected name/GUID; packet I/O works; close removes it |
| M4-T2 | Wintun packet I/O integration with the client engine; ring sizing; shutdown | 2–3 d | M4-T1 | Ping/HTTP through the tunnel; no packet corruption; clean shutdown |
| M4-T3 | Route manager: `/1` routes, `/32` host routes, metric, dry-run, rollback, journal | 2–3 d | M4-T1 | Default route preserved; tunnel traffic does not loop; disconnect removes only owned routes |
| M4-T4 | DNS manager and leak policy; IPv6 policy; test with packet capture | 1–2 d | M4-T3 | DNS goes through the tunnel in strict mode; IPv6 leak behavior is documented and tested |
| M4-T5 | Windows service, named pipe IPC, ACL, command validation | 2–3 d | M4-T2 | Service starts at boot; unprivileged CLI can connect/status; unauthorized user is denied |
| M4-T6 | Crash recovery, startup reconciliation, stale-state cleanup | 1–2 d | M4-T3, M4-T5 | Kill/reboot/sleep tests leave working internet and no stale MultiLink state |
| M4-T7 | Privileged test plan and evidence; user approval record | 1 d | M4-T1–M4-T6 | Each privileged test has a dry-run, consent, result and rollback note |

**M4 exit criteria:**

- Wintun adapter up; `ping`, HTTP and DNS work through the tunnel.
- Routes and DNS are applied and removed cleanly; default route preserved.
- Crash/kill/reboot recovery verified.
- Service IPC ACL verified with an unprivileged user.
- DNS and IPv6 leak behavior tested and documented.
- No unsupported claim of "no leaks" unless the capture proves it.

**M4 non-goals:** no VPS, no real phones, no desktop UI, no kill switch unless explicitly scoped.

---

## 9. Milestone 5 — VPS and two-phone field validation

**Goal:** Prove real aggregation and failover with independent paths, and report the result honestly.

**Duration:** 6–10 engineer-days.
**Dependencies:** M4, G4 VPS approval.
**Output:** deployed server, field test report, raw data, caveats.

| Task | Description | Estimate | Depends on | Done when |
|---|---|---:|---|---|
| M5-T1 | VPS provisioning and hardening docs; SSH, firewall, updates, disk | 1–2 d | G4 | Server reachable; only UDP 51820 and restricted SSH exposed |
| M5-T2 | Deploy server, systemd unit, nftables, keys, allowlist, metrics | 1–2 d | M5-T1 | Client connects from the laptop; reboot/reconnect works |
| M5-T3 | Characterize both phones: adapters, subnets, tethering, Wi-Fi coexistence | 1–2 d | G4 | Report records what works and what does not; duplicate subnets identified |
| M5-T4 | Field tests: per-path baseline, single-flow tunnel, multi-flow, failover, latency, soak | 2–3 d | M5-T2, M5-T3 | Raw results captured with commands, devices, carriers, timestamps |
| M5-T5 | Results report with caveats; update docs/requirements if reality differs | 1 d | M5-T4 | Report distinguishes measured facts from targets; no invented numbers |

**M5 exit criteria:**

- Two independent paths are active and visible.
- A single TCP flow clearly exceeds the best single path, or the report explains why not.
- Killing one path does not permanently break the session; recovery is measured.
- Throughput, latency, loss and overhead are reported with topology and caveats.
- The server can be deployed from the docs without reading the source.

**M5 non-goals:** no desktop UI, no multi-tenant server, no claim of universal carrier support.

---

## 10. Milestone 6 — Desktop application

**Goal:** A usable, honest UI for connect/disconnect, path health, stats, config, logs and diagnostics.

**Duration:** 8–14 engineer-days.
**Dependencies:** M4; can overlap M5.
**Output:** Tauri app, UI tests, usability notes.

| Task | Description | Estimate | Depends on | Done when |
|---|---|---:|---|---|
| M6-T1 | Tauri scaffold, IPC client, packaging skeleton | 1–2 d | M4 | App launches; can query service status |
| M6-T2 | Connect/disconnect, state machine, confirmations, dry-run summary | 2–3 d | M6-T1 | User can connect/disconnect; privileged changes require confirmation |
| M6-T3 | Path cards and live charts: RTT, loss, throughput, data usage, status | 2–3 d | M6-T1 | Values match service metrics; stale data is labeled |
| M6-T4 | Config and secret setup UX; validation; no secrets in logs | 1–2 d | M6-T1 | User can configure server/key/PSK safely; errors are actionable |
| M6-T5 | Logs and diagnostic bundle export with redaction preview | 1–2 d | M6-T1 | Bundle excludes secrets; user reviews contents |
| M6-T6 | Usability walkthrough and fixes | 1–2 d | M6-T2–M6-T5 | A new user can go from phones connected to bonded in under two minutes after setup |

**M6 exit criteria:**

- Connect/disconnect works from the UI.
- Live stats are real, not fabricated; simulated data is labeled.
- Privileged changes show a summary and require confirmation.
- Logs/diagnostics are redacted.
- No fake "speed boost" claims.

**M6 non-goals:** no mobile app, no per-app split tunneling, no account system.

---

## 11. Milestone 7 — Hardening and v1.0 release

**Goal:** Security review, performance/soak/recovery evidence, installer, docs, license audit and release.

**Duration:** 8–12 engineer-days.
**Dependencies:** M5, M6.
**Output:** signed/unsigned release artifacts, third-party notices, release checklist, v1.0.

| Task | Description | Estimate | Depends on | Done when |
|---|---|---:|---|---|
| M7-T1 | Security review against the threat model; fix findings; update tests | 2–3 d | M5, M6 | No open critical/high findings; medium findings documented |
| M7-T2 | Fuzzing, soak, performance, recovery, leak tests | 2–3 d | M5 | Results recorded; no crashes/leaks in the defined budget |
| M7-T3 | Installer/uninstaller, service registration, adapter/route/DNS cleanup | 2–3 d | M5, M6 | Clean install/uninstall on a test machine; no stale state |
| M7-T4 | Docs, third-party notices, license audit, release notes | 1 d | M5, M6 | `cargo-deny` clean; notices complete; docs match behavior |
| M7-T5 | Release checklist, signing decision, artifacts, checksums | 1–2 d | M7-T1–M7-T4 | Artifacts reproducible from a clean checkout; hashes published |

**M7 exit criteria:**

- Security review complete; critical/high issues fixed.
- Fuzz/soak/performance/recovery tests meet the documented targets or the gaps are disclosed.
- Installer/uninstaller clean.
- License audit and notices complete.
- Release checklist signed off by the user.
- No feature is claimed without a test or field report.

---

## 12. M1 execution sequence and current status

G1 and G2 are complete; the original M1 sequence is retained with current status (see [docs/M1_DISCOVERY.md](docs/M1_DISCOVERY.md)).

| Day | Work | Output | Status (2026-12-22) |
|---|---|---|---|
| 1 | Toolchain verified (2026-11-27); workspace scaffold | Toolchain report; workspace builds | Toolchain, workspace, CI workflow, `deny.toml`, notices/license script and config errors in place |
| 2 | Config/error types, CLI skeleton, logging; CI skeleton | `multilink --help`; `cargo fmt/clippy/test` pass | CLI, error/config types, fmt/clippy/test and CI config done; structured logging still later |
| 3–4 | Adapter enumeration (`GetAdaptersAddresses`, `GetIfEntry2`) | `discover --json` lists adapters | Done; 24 adapters enumerated, NDIS filter pseudo-interfaces excluded |
| 5 | Route/DNS enumeration and default-route analysis | JSON identifies default route and DNS | Done; 56 routes and interface metrics verified |
| 6–7 | Classification with evidence; manual override | Wi-Fi/Ethernet/USB/virtual labels with evidence | Done: PnP bus/service/parent evidence + read-only config/CLI overrides tested; live PnP evidence on 16 adapters |
| 8 | Per-interface reachability probes | Probe results per adapter; no admin | Done for IPv4/IPv6; live Wi-Fi verified both families (earlier transient IPv6 timeout documented) |
| 9 | `doctor`, tests, docs | Actionable diagnostics; tests pass | Done: 13 checks, 46 tests, license check, docs updated |
| 10 | M1 review; connect phones for characterization | M1 report and go/no-go for M2 | **Pending field characterization/review:** no phones connected; M1 implementation committed, formal closure open for phone evidence or explicit waiver |

Do not start privileged work to fill the remaining M1 field gap. M2 protocol foundation can proceed locally without phones; privileged M4 work remains blocked on G3.

---

## 13. Risks and contingency

| Risk | Impact | Probability | Mitigation | Trigger |
|---|---|---|---|---|
| Toolchain install blocked/delayed | Schedule slip | Medium | Prepare docs/tests; install only with approval | **Closed at G1 (2026-11-27)** |
| Phones unavailable or tethering disabled | M1/M5 blocked | Medium | Use Wi-Fi + Ethernet for local tests; defer phone claims | No USB adapter appears |
| Duplicate tether subnets | Path binding fails | Medium | Bind + `IP_UNICAST_IF`; host routes; test; document limitation | Two phones share a subnet |
| Wintun incompatibility on build 26200 | M4 blocked | Low | Test create/close early; fallback to TAP only with a license/design review | Adapter creation fails |
| DNS/IPv6 leak prevention is harder than expected | Privacy claims blocked | Medium | Prototype NRPT/firewall/WFP in M4; fail closed; disclose | Leak test fails |
| Reordering hurts TCP throughput | Performance target missed | Medium | Delay-aware WDRR; flow affinity; measure in M3/M5; M2 SIM-007 showed sequential gap deadlines compound hold latency under mixed health | Single-flow throughput < target or reorder hold p95 high |
| NFR-003 wire overhead exceeds 5% when outer IPv4+UDP headers are counted | Requirement/claim mismatch | High | Report protocol and wire ratios separately (SIM-006: 39,936 vs 60,937 ppm at MTU 1202); resolve denominator before release | Requirement wording not clarified |
| Server uplink is the bottleneck | Field result disappointing | High | Choose VPS with enough bandwidth; report honestly | Server uplink saturated |
| VPS budget not approved | M5 blocked | Medium | Local tests only; defer real claims | G4 not granted |
| UI scope creep | M6/M7 slip | Medium | CLI-first; UI only after M4; fixed screen list | New UI feature not in plan |
| Security review finds high issues | Release slip | Medium | Fix before release; no "ship anyway" | Open high finding |
| Code signing unavailable | SmartScreen warnings | High | Label unsigned; document; plan budget | Release without cert |

Contingency is **not** included in the milestone ranges. Add 15–20% at the project level.

---

## 14. Definition of Done

A task is done when:

- The code builds on the target platform with `--locked`.
- Unit/property/integration tests for the change pass.
- `cargo fmt` and `clippy -D warnings` pass.
- No secrets, private keys or payloads are added to logs or fixtures.
- Documentation is updated (architecture, protocol, requirements, or runbook as applicable).
- The change has a rollback path if it touches network state.
- The evidence is recorded (test output, JSON, capture, or field report).
- A reviewer (or the user, for milestone gates) has accepted it.

A milestone is done when its exit criteria are met, the evidence is recorded, and the user has reviewed the result. "It compiles" is not done.

---

## 15. Deferred and out of scope for v1

- IPv6 carriage inside the tunnel (v1 is IPv4-first with an explicit leak policy).
- FEC and redundant-mode tuning beyond the basic design.
- Flow affinity/QoS per application.
- Multi-tenant server and billing.
- macOS/Linux/Android clients.
- Per-application split tunneling.
- Obfuscation/pluggable transports.
- A public relay service or account system.
- A mobile management app.
- A custom kernel driver.
- Formal verification.

These can be reconsidered after v1, with a new architecture/threat-model review.

---

## 16. Open decisions blocking tasks

| Decision | Blocks | Needed by | Default / status |
|---|---|---|---|
| Final license | Public release, dependency policy | Resolved at G0 | MIT OR Apache-2.0 selected; LICENSE files added 2026-11-27 using provisional copyright holder **MultiLink contributors**; confirm final holder before release |
| IPv6 v1 policy | M4 DNS/IPv6 work | M4 start | Block with consent; carry later |
| Kill switch at v1 | M4/M6 scope | M4 start | Not in v1; document |
| Multi-user server | M5/M7 scope | M5 start | Single-tenant |
| VPS budget/provider | M5 | G4 | User decision |
| Windows 10 support | M1/M4 testing | M1 | Windows 11 only |
| Desktop UI framework | M6 | M6 start | Tauri 2 + Svelte 5 |
| Code signing | M7 release | G5 | Pending budget |
| Security contact/PGP | Public release | G5 | Must be configured |
| Key zeroization timing (`zeroize`/`secrecy`) | M3/M4 secret handling | Before any real key handling ships | Partial `zeroize` landed for own secret types (ADR-0040); `snow 0.10.3` internal state has no Drop/zeroize API and remains un-wiped; secret storage/mlock full decision still open |
| NFR-003 overhead denominator / NFR-004 failover reference point | Overhead/failover acceptance claims | Before M3/M5 acceptance | Open; ADR-0036 documents protocol vs wire and last-PONG vs outage readings |

---

## 17. References

- [MILESTONES.md](MILESTONES.md) — milestone definitions and exit criteria.
- [TEST_STRATEGY.md](TEST_STRATEGY.md) — test levels and evidence.
- [ARCHITECTURE.md](ARCHITECTURE.md) — component design.
- [docs/PROTOCOL.md](docs/PROTOCOL.md) — wire protocol.
- [REQUIREMENTS.md](REQUIREMENTS.md) — FR/NFR IDs.
- [DECISIONS.md](DECISIONS.md) — architecture decisions.
