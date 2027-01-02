# MILESTONES — MultiLink

**Status:** M0 approved. M1 needs two-phone testing. M2 technical exit criteria met, awaiting owner review. M3 passed local integration. M4 Windows client transport tested locally with a fake packet device. Live Wintun and service validation require G3. M5 and M6 need field evidence. M7 is pending.
**Last updated:** 2027-01-01
**Purpose:** Define what each milestone delivers, how it is verified, and what is explicitly out of scope.

A milestone is complete only when its exit criteria are met and the evidence is recorded. Compiling code is not a milestone.

---

## 1. Milestone principles

1. **One risk at a time.** Protocol logic is proven before Windows integration; local networking before a public VPS.
2. **Evidence over assertions.** Every exit criterion has a test, capture, JSON output or field report.
3. **No privileged surprises.** Read-only first; privileged changes require a dry-run, explicit approval and rollback.
4. **Simulated is labeled simulated.** Local WSL2 tests share one uplink; they do not prove internet aggregation.
5. **No release without a working rollback.** If disconnect or crash leaves the host broken, the milestone is not done.
6. **Scope changes are explicit.** A new feature requires a docs update and user approval, not silent scope creep.

---

## 2. Milestone summary

| Milestone | Version | Goal | Duration | Approval | Status |
|---|---|---|---:|---|---|
| **M0** | — | Research, architecture, docs, environment verification | 2–3 d | **G0** | **Approved 2026-11-24** |
| **M1** | - | Discovery CLI and environment characterization | 6–10 d | G1 complete; G2 complete | Implementation verified; two-phone field characterization pending |
| **M2** | — | Protocol core and deterministic simulation | 12–18 d | — | Exit criteria verified. Owner review pending. See [M2 verification](TEST_STRATEGY.md#6-fuzzing). |
| **M3** | v0.1 | Local Linux server integration | 8–12 d | — | Exit criteria met locally; in review |
| **M4** | v0.2-alpha | Wintun, routes, DNS, Windows service | 10–16 d | G3 | UDP transport verified locally. Wintun, recovery and service checks pending. |
| **M5** | v0.2 | VPS and two-phone field validation | 6–10 d | G4 | Not started |
| **M6** | v0.9 | Desktop application | 8–14 d | G3, G4 (exit) | **In progress (NOT COMPLETE):** Unprivileged Tauri 2 host wired to `multilink-core` + `multilink-control` (`Status`/`Plan`/`Connect`/`Disconnect`), local prefs & redacted diagnostics (PR #39 draft); §9.2 criteria 1–4 partly met, 5 blocked (G3/G4), 6 met |
| **M7** | v1.0 | Hardening, installer, release | 8–12 d | **G5** | Not started |

Total: **58–92 engineer-days** (≈3–4.5 months solo full-time), excluding 15–20% contingency and post-release hardening.

---

## 3. Milestone 0 — Research and architecture

**Goal:** Decide whether the product is feasible, what to build, and how it will be verified — before writing implementation code.

**Status:** Approved at G0 on 2026-11-24. Historical record: at M0 completion no implementation existed and no system changes had been made. Later G1/M1 work is tracked below and in [PROJECT_STATE.md](PROJECT_STATE.md).

### 3.1 Deliverables

| Document | Purpose | Status |
|---|---|---|
| [README.md](README.md) | Project overview, status, doc index, verified environment | Complete |
| [PROJECT_VISION.md](PROJECT_VISION.md) | Vision, users, principles, non-goals, success criteria | Complete |
| [REQUIREMENTS.md](REQUIREMENTS.md) | Functional/non-functional requirements and acceptance criteria | Complete |
| [ARCHITECTURE.md](ARCHITECTURE.md) | Components, data flow, process model, deployment | Complete |
| [TECH_STACK.md](TECH_STACK.md) | Languages, crates, APIs, licenses | Complete |
| [NETWORKING_RESEARCH.md](NETWORKING_RESEARCH.md) | Ten research questions, technology comparison, sources | Complete |
| [THREAT_MODEL.md](THREAT_MODEL.md) | Assets, adversaries, threats, mitigations, residual risk | Complete |
| [SECURITY.md](SECURITY.md) | Reporting, key handling, privilege model, hardening | Complete |
| [IMPLEMENTATION_PLAN.md](IMPLEMENTATION_PLAN.md) | Task breakdown, estimates, gates, risks | Complete |
| [MILESTONES.md](MILESTONES.md) | This document | Complete |
| [TEST_STRATEGY.md](TEST_STRATEGY.md) | Unit, simulation, integration, field, security tests | Complete |
| [DECISIONS.md](DECISIONS.md) | Architecture decision records and rejected alternatives | Complete |
| [PROJECT_STATE.md](PROJECT_STATE.md) | Verified environment and current state | Complete |
| [HANDOVER.md](HANDOVER.md) | How to resume the project safely | Complete |
| [docs/PROTOCOL.md](docs/PROTOCOL.md) | Draft v1 wire protocol | Complete |

### 3.2 M0 exit criteria

- [x] Environment inspected and recorded (OS, tools, network, WSL2, Wintun artifact).
- [x] Ten research questions answered with primary sources and evidence labels.
- [x] Candidate technologies compared; rejected alternatives documented with reasons and licenses.
- [x] Architecture, protocol direction, threat model, security policy and test strategy documented.
- [x] Milestone plan, task estimates, risks and unresolved questions documented.
- [x] No implementation started; no privileged system changes made.
- [x] **User review and approval of the direction (G0), 2026-11-24.**

### 3.3 M0 evidence

- `PROJECT_STATE.md` contains the verified environment report, commands and hashes.
- `NETWORKING_RESEARCH.md` contains the source list and "what remains unverified" section.
- `DECISIONS.md` records accepted, proposed and rejected decisions.
- `docs/PROTOCOL.md` contains the draft wire format and open protocol questions.
- **G0 approval recorded 2026-11-24:** architecture, protocol direction, MIT OR Apache-2.0 license, and milestone plan.
- **G2 read-only discovery completed 2026-11-24, 16:59–17:00 IST:** adapters, IPv4/IPv6 addresses, routes, DNS, firewall/proxy state, listeners and limited reachability. No system changes. Evidence: `PROJECT_STATE.md` §4 and §9.1. IPv6 is active; phone tethering remains unverified.
- **G1 toolchain install completed and verified 2026-11-27:** VS Build Tools 2022/MSVC/SDK and Rust 1.100.0 (rustfmt, clippy) installed as approved; smoke test passed. Evidence: `PROJECT_STATE.md` §5, §6.1 and §9.2.

### 3.4 M0 non-goals

- No code, no build, no installer.
- No Wintun adapter creation.
- No route, DNS, firewall or driver changes.
- No VPS deployment.
- No performance claims.

---

## 4. Milestone 1 — Discovery CLI and environment characterization

**Goal:** See every adapter, route and candidate path on Windows without changing system configuration, and characterize the two phones.

**Version:** Internal.
**Duration:** 6–10 engineer-days.
**Dependencies:** G1 toolchain install (complete 2026-11-27); G2 read-only discovery (complete 2026-11-24).

**G2 status:** read-only discovery is complete and recorded in [PROJECT_STATE.md](PROJECT_STATE.md) §4 and §9.1. It confirmed active IPv6 and no existing tunnel adapter. It does not replace the M1 `discover --json` deliverable and does not verify phone tethering.

**M1 status (2026-12-22; CI follow-up 2026-12-29):** native discovery, diagnostics, interface-bound probes, PnP evidence and read-only config/CLI overrides, CI/license tooling, 46 tests and docs are implemented and locally verified ([docs/M1_DISCOVERY.md](docs/M1_DISCOVERY.md); [PROJECT_STATE.md](PROJECT_STATE.md) §9.3). M1 formal closure remains open only for the two-phone field characterization ([docs/M1_PHONE_TEST_PLAN.md](docs/M1_PHONE_TEST_PLAN.md)); hosted GitHub Actions CI (including `cargo-deny`) passes on `def2ad7`, while `cargo-deny` is not installed locally. M2 protocol work can start independently.

### 4.1 Deliverables

- [x] `multilink discover --json` and human-readable output.
- [x] `multilink doctor` with actionable checks.
- [x] Adapter classification with evidence (Wi-Fi, Ethernet, USB tether, Bluetooth, virtual, loopback): PnP bus/service/parent evidence plus manual config/CLI overrides implemented and tested.
- [x] Per-interface reachability probes that do not change configuration (`IP_UNICAST_IF`/`IPV6_UNICAST_IF`).
- [x] Unit and integration tests (46 passing); raw JSON fixtures are not committed.
- [ ] Phone characterization note: adapters, subnets, simultaneous tethering, Wi-Fi coexistence — plan exists, execution pending (no phones connected).

### 4.2 Exit criteria

- [x] Every adapter is enumerated with name, description, ifIndex, LUID, MAC, status, type, IPv4/IPv6 addresses, prefixes, gateways, DNS, metrics, MTU, link speed and counters (optional fields may be null with a note if a Win32 call lacks data).
- [x] USB tether classification uses device/bus evidence, not only the description string; a manual override exists. **Implemented/tested:** PnP enumerator/service/parent evidence (`pnp_bus`, `pnp_service`, `pnp_parent_chain`) plus read-only JSON and `--override SELECTOR=CLASS` manual overrides; live PnP evidence on 16 adapters. Real phone behavior still pending field verification.
- [ ] Default route and gateway per adapter are identified; shared gateway/subnet warnings appear. **Partial:** default routes and interface metrics are verified, and warning logic exists with unit tests, but shared gateway/subnet warnings have not been verified with two phones.
- [x] Per-interface probes work without administrator rights and leave no persistent state.
- [x] `discover --json` is machine-readable and covered by JSON contract/round-trip tests (no raw fixture snapshot is committed because it would contain private addresses/MACs).
- [x] `doctor` explains missing prerequisites and unsafe configurations (toolchain checks, native discovery/probe transport, default routes, tunnel/USB warnings).
- [x] Both phones are tested, or the report explicitly marks them unverified. **Marked unverified/pending** in [docs/M1_PHONE_TEST_PLAN.md](docs/M1_PHONE_TEST_PLAN.md) and [PROJECT_STATE.md](PROJECT_STATE.md) §10.1; M1 formal closure awaits that field evidence or explicit user waiver.
- [x] No routes, DNS, firewall or adapter state is changed.

### 4.3 Evidence

- Redacted JSON summaries and commands in [docs/M1_DISCOVERY.md](docs/M1_DISCOVERY.md) and [PROJECT_STATE.md](PROJECT_STATE.md) §4/§9.3; raw JSON cleaned up.
- Test output: 46 passed (`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `scripts/check-licenses.ps1` clean, 2026-12-22).
- Phone characterization note: **pending** — execute [docs/M1_PHONE_TEST_PLAN.md](docs/M1_PHONE_TEST_PLAN.md) with date, devices, carriers and results when phones are connected.
- A statement of what was not verified: [PROJECT_STATE.md](PROJECT_STATE.md) §10.

### 4.4 Non-goals

- No Wintun, no tunnel, no service, no UI, no route/DNS changes.

---

## 5. Milestone 2 — Protocol core and deterministic simulation

**Goal:** Implement and prove the wire format, handshake, replay window, reorder buffer and scheduler without Windows or a real network.

**Version:** Internal.
**Duration:** 12–18 engineer-days.
**Dependencies:** M1.

**M2 status (2027-01-02).** All eight engineering criteria below have evidence. Owner review under §13 remains open. See [M2 verification](TEST_STRATEGY.md#6-fuzzing) for commands and coverage.

### 5.1 Deliverables

- [x] `multilink-proto` implements the codec, handshake, transport, replay, reorder and scheduler.
- [x] `multilink-sim` runs 12 named scenarios on a virtual clock. Integration tests also cover three and four paths.
- [x] Unit, property, fuzz smoke and benchmark suites. See `TEST_STRATEGY.md` §§0.1, 5 and 6.
- [x] Updated protocol document with implementation-driven corrections/notes (`docs/PROTOCOL.md`).

### 5.2 Exit criteria

- [x] The codec round-trips valid packets and rejects truncated or inconsistent lengths. Fixed byte examples cover both handshake payloads and PATH_CLOSE.
- [x] Noise handshake succeeds with valid keys/PSK and fails closed with wrong key, wrong PSK or stale timestamp (16 handshake tests; ±120 s inclusive boundary checked against caller-supplied time).
- [x] Replay window passes boundary tests and commits only after successful AEAD decryption (7 replay + 14 transport tests).
- [x] Reorder buffer handles in-order, gaps, timeout, overflow and late packets; memory is bounded (15 reorder tests; SIM-007 hold-latency caveat documented under ADR-0035).
- [x] WDRR scheduler meets distribution/no-starvation tests and responds to RTT/loss/queue delay (14 scheduler tests + seeded simulator scenarios; deterministic fixed-seed checks).
- [x] Simulation scenarios reproduce exactly from a seed; no wall-clock sleeps (same-seed reports identical for all 12 scenarios; virtual clock only; results labeled simulated).
- [x] Packet and handshake parser smoke runs completed without crashes. See [M2 verification](TEST_STRATEGY.md#6-fuzzing).
- [x] Benchmarks record codec, crypto, reorder and scheduler cost (12 Criterion benchmarks; canonical baseline in `TEST_STRATEGY.md` §0.1; microbenchmarks on the 2-core development laptop only).

### 5.3 Evidence

- See [M2 verification](TEST_STRATEGY.md#6-fuzzing) for the test results and §0.1 for historical benchmark measurements.
- Simulation scenario results with seeds: 12/12 scenarios, 92/92 checks for default seed `0x4D756C74694C696E` (`5581486560434219374`) and seeds `1..=12`; all reports labeled **simulated**; known NFR/accounting caveats preserved as warnings (ADR-0036).
- [Hosted fuzz smoke run on `18da222`](https://github.com/Twinion16/MultiLink/actions/runs/53286365943) and [Windows and Linux workspace CI](https://github.com/Twinion16/MultiLink/actions/runs/53286366106) passed.
- Protocol diff/notes: `docs/PROTOCOL.md` M2 implementation notes; ADR-0033–0040 in `DECISIONS.md`.
- `crates/multilink-proto/tests/wire_layout.rs` checks v1 byte layouts. `crates/multilink-sim/tests/simulator.rs` verifies deterministic delivery over surviving paths after an outage with three and four paths.
- **Limitations for review.** ADR-0040 covers application-owned keys. Full wiping of opaque `snow` state, process memory protection and independent end-to-end MultiLink interoperability remain open. The published Noise vector and fixed wire examples cover different parts of the protocol. Neither establishes interoperability with a second MultiLink implementation.

### 5.4 Non-goals

- No Wintun, no real UDP, no server, no UI.

---

## 6. Milestone 3 — Local Linux server integration (v0.1)

**Goal:** Run a real client and server over UDP in WSL2 with TUN, NAT, two paths and failover.

**Version:** v0.1 (internal/demo).
**Duration:** 8–12 engineer-days.
**Dependencies:** M2.

**M3 status (2026-12-30):** **exit criteria met locally**; see [docs/M3_LOCAL_TEST_REPORT.md](docs/M3_LOCAL_TEST_REPORT.md). The Linux server, network script and tunnel tests are in `crates/multilink-server` and `scripts/linux`. ADR-0049 to ADR-0051 are accepted. The Windows side belongs to M4.

**Earlier status (2026-12-29):** **in progress — first portable slice locally verified.** New `multilink-engine` crate implements portable client/server session/state machines (handshake orchestration, path registration, PING/PONG feedback, scheduler/reorder, reconnect, limits/rate-limiting, redundant same-seq copies) plus nonblocking real UDP wrappers; **16 tests** including real `127.0.0.1` UDP loopback handshake/multi-path/data/heartbeat/disconnect; independent Noise cipher-suite vector adds 1 test (workspace total **178 tests** / 96 resolved packages, 91 third-party). **Local loopback only:** still missing Linux TUN/nftables `multilink-server`, WSL2 test pass, platform interface-bound sockets, Windows Wintun (G3), Tokio/config/JSON logs, independent-path/field tests. Environment plans (WSL2 Kali toolchain, nightly/cargo-fuzz) prepared in `docs/APPROVAL_PLANS.md` and awaiting approval. See `PROJECT_STATE.md` §9.5, `TEST_STRATEGY.md` §0.1.4/§0.1.5 and ADR-0041/0042/0043.

### 6.1 Deliverables

- `multilink-server` with TUN `multilink0`, UDP listener, session/path manager.
- nftables setup script with confirmation and docs.
- Client engine integration over real UDP.
- Metrics, structured logs and JSON status.
- Local integration test report.

### 6.2 Exit criteria

- [x] Server creates TUN and forwards/NATs traffic.
- [x] Client authenticates and registers multiple paths.
- [x] A single TCP flow is reconstructed in order through the tunnel.
- [x] Killing one path causes failover within the target; the session survives.
- [x] Server restart allows client reconnection within the target.
- [x] Throughput, latency, loss and overhead are measured and labeled as local/shared-uplink.
- [x] No Windows system changes are made.
- [x] Logs contain no keys, PSKs or payloads.

### 6.3 Evidence

- Integration test output.
- `iperf3`/`curl`/`ping` results with topology.
- Packet capture or metric snapshots.
- A report that distinguishes simulated/local from real internet.

### 6.4 Non-goals

- No Wintun, no real independent paths, no VPS, no desktop UI.

---

## 7. Milestone 4 — Wintun, routes, DNS and Windows service (v0.2-alpha)

**Goal:** Make the tunnel system-wide on Windows with a service, safe rollback and crash recovery.

**Version:** v0.2-alpha (internal).
**Duration:** 10–16 engineer-days.
**Dependencies:** M3; **G3 privileged approval**.

### 7.1 Deliverables

- `multilinkd` Windows service running as LocalSystem.
- Wintun adapter with stable GUID and verified DLL.
- Route manager (`/1` routes, `/32` host routes, journal, rollback).
- DNS manager and IPv6 leak policy.
- Named-pipe IPC with ACL and command validation.
- Crash/reboot/sleep recovery and startup reconciliation.
- Privileged test report with consent records.

### 7.2 Exit criteria

- [ ] Wintun adapter is created with the expected name/GUID and removed on close.
- [ ] `ping`, HTTP and DNS work through the tunnel.
- [ ] The user's default route is preserved; tunnel traffic does not loop.
- [ ] Disconnect removes only MultiLink-owned routes/DNS/firewall rules.
- [ ] Crash/kill/reboot recovery leaves working internet and no stale state.
- [ ] Service IPC is inaccessible to unauthorized users; commands are validated.
- [ ] DNS leak behavior is tested with packet capture; IPv6 behavior is tested and documented.
- [ ] No "no leaks" claim is made unless the capture proves it.
- [ ] Each privileged test has a dry-run, explicit consent and rollback note.

### 7.3 Evidence

- Route/DNS snapshots before and after.
- Packet captures for DNS/IPv6.
- Crash/reboot test logs.
- IPC ACL test output.
- Signed consent record for each privileged test.

### 7.4 Non-goals

- No VPS, no real phones, no desktop UI, no kill switch unless explicitly scoped.

---

## 8. Milestone 5 — VPS and two-phone field validation (v0.2)

**Goal:** Prove real aggregation and failover with independent paths, and report honestly.

**Version:** v0.2 (field-validated alpha).
**Duration:** 6–10 engineer-days.
**Dependencies:** M4; **G4 VPS/spend approval**.

### 8.1 Deliverables

- Hardened VPS deployment with systemd, nftables, keys and metrics.
- Two-phone characterization: adapters, subnets, tethering, Wi-Fi coexistence.
- Field test report with raw data, topology, devices, carriers, timestamps and caveats.
- Updated docs/requirements if reality differs from the plan.

### 8.2 Exit criteria

- [ ] Server is reachable with only UDP 51820 and restricted SSH exposed.
- [ ] Two independent paths are active and visible.
- [ ] A single TCP flow clearly exceeds the best single path, or the report explains why not.
- [ ] Killing one path does not permanently break the session; recovery is measured.
- [ ] Throughput, latency, loss and overhead are reported with caveats.
- [ ] The server can be deployed from the docs without reading the source.
- [ ] No invented numbers; raw data is retained.

### 8.3 Evidence

- VPS deployment log (redacted).
- `iperf3`/`curl`/`ping` results per path and through the tunnel.
- Failover timeline.
- Phone models, Android versions, carriers, signal/thermal notes.
- A written report separating measured facts from targets.

### 8.4 Non-goals

- No desktop UI, no multi-tenant server, no universal carrier support claim.

---

## 9. Milestone 6 — Desktop application (v0.9)

**Goal:** A usable, honest UI for connect/disconnect, path health, stats, config, logs and diagnostics.

**Version:** v0.9 (beta).
**Duration:** 8–14 engineer-days.
**Dependencies:** M4; can overlap M5.

### 9.1 Deliverables

- Tauri 2 desktop app (or the approved alternative).
- Connect/disconnect with confirmation and dry-run summary.
- Path cards and live charts (RTT, loss, throughput, data usage, status).
- Config/key setup UX with validation.
- Logs and redacted diagnostic bundle export.
- Usability walkthrough notes.

### 9.2 Exit criteria

> **M6 Acceptance Status (2027-01-01, PR #39 draft — NOT COMPLETE):** Unprivileged desktop integration, local preferences, runtime analytics, pipe ownership/lifecycle mapping, redacted diagnostics preview, navigation/CSP hardening, and simulation verification are implemented and verified locally/CI; Criteria 1–4 are **PARTLY MET** (live service/Wintun/field execution awaits G3/G4), Criterion 5 is **BLOCKED** (requires G3 + two phones/G4), and Criterion 6 is **MET**.

- [ ] User can connect/disconnect from the UI. *(PARTLY MET: `ml_plan_connect`/`ml_connect`/`ml_disconnect` wired to `multilink-control` and verified via fake transport, real `multilink_control::pipe::Server`, Playwright mocked IPC, and `multilinkd simulate`; real service tunnel connection blocked on G3/G4 and `CM-015` loopback plan refusal.)*
- [ ] Live stats match service metrics; stale/simulated data is labeled. *(PARTLY MET: unit conversions, reset-safe delta throughput, `reconnect_attempts`, runtime-only analytics, stale `Last known` / `OverviewScreen` warnings, and `SIMULATED`/`LOCAL (READ-ONLY)`/`LOCAL (SHARED UPLINK)`/`LIVE FIELD` labels verified locally; real field stats & `CM-014` per-path RX/`session_id`/server RTT/overhead ratios remain `null`/blocked on G3/G4 & OpenCode pipe v2.)*
- [ ] Privileged changes show a summary and require confirmation. *(PARTLY MET: fresh `ml_plan_connect` dry-run modal with single-use `plan_id`, path list, planned actions, rollback summary, and explicit Cancel safety verified locally and in `--simulation`; executing privileged Wintun/route actions in `multilinkd` blocked on G3.)*
- [ ] Secrets never appear in logs, UI, or diagnostic bundles. *(PARTLY MET: unprivileged UI/IPC/logs/exports never transport raw PSKs/keys and `redact.rs` scrubs keys, PSKs, `server_public_key`, tokens, auth headers, MACs, IPs, LUIDs, `{GUID}`s, PnP identifiers, SSIDs, personal names, secret paths, and malformed inputs cleanly; verifying live privileged daemon/G3 tunnel logs waits for G3.)*
- [ ] A new user can go from "phones connected" to "bonded" in under two minutes after setup. *(BLOCKED on G3 Wintun/service install and G4 physical two-phone + VPS deployment.)*
- [x] No fake speed/security claims. *(MET: production builds exclude demo data via `import.meta.env.DEV` verified by `bundle.spec.ts`; unmeasured metrics render `null`/`—`; unavailable pipe settings & per-path controls stay disabled and refuse with `NOT_IMPLEMENTED`; mode banners remain honest.)*

### 9.3 Evidence

- UI screenshots with synthetic/redacted/simulated labels only (`apps/desktop/docs/screenshots/`).
- Usability notes ([`apps/desktop/README.md`](apps/desktop/README.md)), reconciled test matrix ([`apps/desktop/docs/INTEGRATION_TEST_PLAN.md`](apps/desktop/docs/INTEGRATION_TEST_PLAN.md)), contract & mismatch register ([`docs/UI_BACKEND_CONTRACT.md`](docs/UI_BACKEND_CONTRACT.md), [`apps/desktop/docs/CONTRACT_MISMATCHES.md`](apps/desktop/docs/CONTRACT_MISMATCHES.md)).
- Diagnostic bundle sample & adversarial redaction tests (`apps/desktop/src-tauri/src/redact.rs`, `tests/smoke/host.spec.ts`).
- Desktop unit, Playwright, Tauri Rust host, and `--simulation` test outputs (G3/G4 real-world tests blocked).

### 9.4 Non-goals

- No mobile app, no per-app split tunneling, no account system.

---

## 10. Milestone 7 — Hardening and v1.0 release

**Goal:** Security review, performance/soak/recovery evidence, installer, docs, license audit and release.

**Version:** v1.0.
**Duration:** 8–12 engineer-days.
**Dependencies:** M5, M6; **G5 release approval**.

### 10.1 Deliverables

- Security review report and fixes.
- Fuzz/soak/performance/recovery/leak test results.
- Installer/uninstaller with clean service/adapter/route/DNS cleanup.
- Third-party notices, license audit, release notes.
- Release artifacts, checksums and signing decision.

### 10.2 Exit criteria

- [ ] No open critical/high security findings; medium findings documented.
- [ ] Fuzz/soak/performance/recovery tests meet targets or disclose gaps.
- [ ] Clean install/uninstall on a test machine; no stale state.
- [ ] `cargo-deny` clean; notices complete.
- [ ] Release checklist signed off by the user.
- [ ] Every claimed feature has a test or field report.

### 10.3 Evidence

- Security review report.
- Test result bundles.
- Install/uninstall logs.
- Checksums and release notes.

### 10.4 Non-goals

- No new major features. v1.0 is hardening and release, not scope expansion.

---

## 11. Release gates

| Release | Milestone | What it means | What it does not mean |
|---|---|---|---|
| v0.1 | M3 | Local protocol/server demo; internal | Not system-wide; not real internet aggregation |
| v0.2-alpha | M4 | System-wide Windows tunnel against a local server | Not field-validated; no VPS/phones |
| v0.2 | M5 | Field-validated with a VPS and two phones | Not polished; no desktop UI; limited carrier support |
| v0.9 | M6 | Desktop beta | Not security-hardened/released |
| v1.0 | M7 | Hardened release | Not anonymity; not universal carrier support |

Each release must state its limitations and the evidence behind its claims.

---

## 12. Simulated vs real labeling

| Label | Meaning | Allowed claims |
|---|---|---|
| **Simulated** | Deterministic simulator with virtual paths | Protocol/scheduler behavior under modeled conditions |
| **Local** | WSL2/Docker on one host, shared uplink | Integration, NAT, reordering, failover logic |
| **Field** | VPS + real phones/carriers | Real throughput/failover for that topology and date |
| **Target** | Acceptance criterion | "We aim for X", never "we achieve X" |

A number without a label is a bug in the documentation.

---

## 13. Definition of Done

A milestone is done when:

- Its exit criteria are met and checked off.
- Evidence is stored in the repository or a linked report.
- Documentation is updated to match reality.
- No secrets or private data are committed.
- The user has reviewed the result at the gate.
- Known limitations and unverified claims are explicit.

---

## 14. Change control

- A scope change requires an update to this document, [IMPLEMENTATION_PLAN.md](IMPLEMENTATION_PLAN.md), and the affected requirements.
- A protocol change requires an update to [docs/PROTOCOL.md](docs/PROTOCOL.md), [DECISIONS.md](DECISIONS.md) and tests.
- A new dependency requires a license/security review.
- A new privileged operation requires a threat-model update and explicit user approval.
- No milestone is skipped. A later milestone may start only when its dependencies' exit criteria are met.

---

## 15. Current status and next step

See [PROGRESS.md](PROGRESS.md#milestones) for the full milestone table.

**M2.** Review the technical evidence and limitations in §5 to close the owner gate.

**M3.** Local Linux integration passed. See [local results](docs/M3_LOCAL_TEST_REPORT.md).

**Next.** Complete the [two-phone discovery checks](docs/M1_PHONE_TEST_PLAN.md) and prepare the [Windows VM review](docs/G3_TEST_PLAN.md). The G3 network and service tests require separate written approvals.
