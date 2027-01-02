# TEST STRATEGY — MultiLink

**Status:** Milestone 0 approved (G0); living document
**Last updated:** 2026-12-29
**Purpose:** Define how every claimed behavior is verified, what counts as evidence, and what is explicitly not tested.

A read-only Milestone 1 implementation was locally verified on 2026-12-22 (46 tests passing; see §0), and the Milestone 2 protocol core plus deterministic simulator were locally verified on 2026-12-26 (97 additional tests; 143 workspace tests total; see §0.1). Follow-ups added 17 property-based tests (160 workspace tests; §0.1.1/ADR-0038), partial secret zeroization with 1 new handshake test (161 tests; §0.1.3/ADR-0040), the M3 first slice (`multilink-engine` portable session engine + real UDP loopback transport, 16 tests; §0.1.4/ADR-0041), and an independent Noise cipher-suite vector (1 test; **178 workspace tests total**; §0.1.5/ADR-0043). Planned tests for later milestones are listed below and are **not executed** unless recorded in §0, §0.1–§0.1.5 or a linked field report. Results are recorded with date, environment, commands and raw/redacted output.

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

**Not executed / pending:** two-phone USB-tether characterization ([docs/M1_PHONE_TEST_PLAN.md](docs/M1_PHONE_TEST_PLAN.md)); Wintun/route/DNS/service tests; VPS/field tests; performance/soak/security suites below. Hosted CI status is recorded in §0.1.2. `discover`/`probe` JSON contract tests use loopback and live host data, not committed raw snapshots (to avoid committing MAC/private addresses).

---

## 0.1 M2 executed verification (2026-12-26)

> **Baseline note:** This section records the committed M2 baseline (`1e599b0`): 143 tests and 87 resolved / 83 third-party packages. The later property-test increment (current total **160 tests**, **94 resolved / 90 third-party**) is recorded in §0.1.1; statements below about property tests being pending describe that baseline commit only.

**Scope:** `multilink-proto` (wire codec, Noise `IKpsk2` handshake wrapper, replay window, session transport, bounded reorder buffer, WDRR scheduler) and `multilink-sim` (seeded virtual-clock simulator with virtual delay, loss, bandwidth, reordering and outages). Standard-user, Windows 11 Pro 10.0.26200 (`x86_64-pc-windows-msvc`, Rust 1.100.0). No real UDP sockets, TUN device, client/server engine, Wintun adapter, route, DNS, firewall, proxy or service changes. All simulation output is **simulated**, not an internet measurement.

Commands (all exit `0`):

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pwsh -NoProfile -File scripts/check-licenses.ps1
cargo run -q -p multilink-sim -- run-all
cargo run -q -p multilink-sim -- run-all --json
cargo bench -p multilink-proto --bench proto_bench
```

| Suite | Location | Result |
|---|---|---|
| Codec unit tests | `crates/multilink-proto/src/codec.rs` | 13 passed |
| Handshake unit tests | `crates/multilink-proto/src/handshake.rs` | 16 passed |
| Replay unit tests | `crates/multilink-proto/src/replay.rs` | 7 passed |
| Transport unit tests | `crates/multilink-proto/src/transport.rs` | 14 passed |
| Reorder unit tests | `crates/multilink-proto/src/reorder.rs` | 15 passed |
| Scheduler unit tests | `crates/multilink-proto/src/scheduler_tests.rs` | 14 passed |
| Simulator CLI contracts | `crates/multilink-sim/tests/cli.rs` | 9 passed |
| Simulator integration/scenario checks | `crates/multilink-sim/tests/simulator.rs` | 9 passed |
| **M2 subtotal** | | **97 passed, 0 failed** |
| **Workspace total** (46 from M1 + 97 from M2) | | **143 passed, 0 failed** |

**Deterministic simulator results (default seed `0x4D756C74694C696E` = `5581486560434219374`, virtual clock, no wall-clock sleeps):**

`run-all` reported `SUMMARY (simulated): 12/12 scenarios passed, 92/92 checks passed`; every JSON report had `simulated=true` and `label="simulated"`. Seed sweep with seeds `1..=12` also passed 12/12 scenarios and 92/92 checks for every seed.

| Scenario | Checks | Key simulated results (default seed) | Caveat |
|---|---:|---|---|
| SIM-001 | 7/7 | Two equal 10 Mbps paths: 19,986,400 bps in window (999,320 ppm of sum), 7,138 packets / 9,993,200 B in window, 9,180 data received=delivered run-wide, 0 late/skipped, queue drops 1,981 | Throughput ratio <100% from overhead/queue effects; protocol and wire overhead 34,482/52,774 ppm |
| SIM-002 | 8/8 | 50+5 Mbps: 55,661,200 bps, window 19,879 pkt / 27,830,600 B; paths scheduled 22,555 vs 2,251 packets (~10:1); 0 skipped, peak buffer 400 pkt / 560,000 B | Ratio 1,012,021 ppm (>100%): path serialization uses inner payload bytes while overhead is reported separately; not a throughput claim |
| SIM-003 | 8/8 | Path 0 outage at 5,000,000 us: Suspect at 7,000,000 us, Dead at 8,000,000 us; path 1 window 933 pkt / 1,306,200 B; session survives (1 session) | Warning: last successful PONG to Suspect is 2,979,222 us (>2,000,000 us literal NFR-004 reading); outage-to-Suspect is exactly 2,000,000 us |
| SIM-004 | 7/7 | Flapping path 1: Suspect at 5,000,000/11,000,000 us, Dead at 6,000,000/12,000,000 us; 3 PATH_HELLO/PATH_ACK re-registrations; no reconnect storm; window 265 pkt / 371,000 B | Session survives flapping; both paths Ready at measurement end |
| SIM-005 | 8/8 | 5% loss + 1% reorder: 4,578 received, 4,540 delivered, 38 late drops, 262 gaps skipped (262 timeout skips, 277 sequences skipped); peak buffer 24 pkt / 33,600 B; path 0 Suspect at 3,000,000 us; window 3,782 pkt / 5,294,800 B | One path became Suspect due to heartbeat/data loss; bounded buffer held |
| SIM-006 | 8/8 | Outer path MTU 1280 -> effective inner MTU 1202; 0 fragmentation events; 1 oversize probe sent and dropped; window 2,337 pkt / 2,809,074 B, 14,981,728 bps | **NFR-003 caveat:** protocol overhead 39,936 ppm, but wire overhead incl. outer IPv4+UDP is 60,937 ppm (>5%); at 1400 payload protocol is 34,482 ppm, wire 52,774 ppm. Confirm NFR-003 denominator |
| SIM-007 | 9/9 | 8 paths: path 5 Degraded, path 6 Dead at 4,000,000 us, backup path 7 scheduled 0 (primary Ready paths active); peak reorder buffer 4096 pkt / 5,734,400 B; reorder hold p95 2,123,152 us, max 2,171,818 us; 990 timeout + 71 overflow skips; queue drops 1,656; 11,733 delivered | Reorder gap deadlines reset per gap and compound under mixed health; memory bounded but hold latency is a tuning caveat, not a correctness pass for low latency |
| SIM-008 | 7/7 | Zero healthy paths: both paths Suspect at 3,000,000 us / Dead at 4,000,000 us; recovered at 6,020,103 us after second heartbeat; 2 hellos/acks; queue peak 256 pkt / 358,400 B, 204 left queued; 3,281 drop-oldest; window 177 pkt / 247,800 B | Queue bounded; recovery needs two successful heartbeats |
| SIM-009 | 9/9 | Server restart: 2 sessions established, 3 reconnect attempts (2 failed) with backoff 500,000 / 1,000,000 us, reconnect success at 7,500,000 us; window 1,293 pkt / 1,810,200 B; path scheduled totals 2,609 + 2,605 = 5,214 = original data datagrams | Per-path scheduled totals are run-wide across reconnect; session/scoped report fields reset on reconnect |
| SIM-010 | 7/7 | High BDP (100 ms, 100 Mbps): 100,004,800 bps, window 8,929 pkt / 12,500,600 B, server received 20,185, 0 replay/AEAD errors, 0 skipped, 3,224 queue drops | Ratio 1,000,048 ppm (>100%) uses same accounting convention as SIM-002 |
| SIM-011 | 7/7 | Redundant policy: 65 duplicate copies (33+32), 65 server replay duplicates rejected, 1,429 delivered with 0 reorder duplicates/late; two paths scheduled 715/714 packets | First copy wins; replay window drops redundant copies |
| SIM-012 | 7/7 | Controls interleaved: 22 controls processed, max control processing delay 0 us, 11 recorded / 11 advanced / 0 evicted; 141 timeout skips (148 sequences skipped); 52 late; 2,853 delivered; hold p95 5,000 us | Controls bypass data reorder; data gap timeouts still occur from injected loss/reorder |

**Run-wide vs session-scoped report semantics:** `SimReport.protocol_overhead_bytes`, `original_data_datagrams`, `protocol_payload_bytes`, `delivered_*`, per-path model totals and per-path `scheduled_*` are run-wide; `handshake`, `reorder`, `scheduler`, `client_transport` and `server_transport` reflect current (final) session state and reset on reconnect. Path `scheduled_*` accumulates via `Engine.prior_scheduled`, which is why SIM-009's schedule totals match `original_data_datagrams` across the reconnect.

**Benchmark baseline (PERF-001 partial, criterion 0.8.2, `bench` profile, 20 samples, 1 s measurement time, ~21 s total):** measured on the 2-core/4-thread i7-6600U development laptop. Microbenchmarks are order-of-magnitude baselines, not network throughput; reruns vary under CPU contention on this machine.

| Benchmark | Criterion 95% interval |
|---|---|
| Codec inner DATA 1400 round trip | `[331.60, 339.34, 350.49] ns` (~3.84 GiB/s) |
| Codec outer DATA datagram round trip | `[236.01, 243.24, 251.76] ns` (~5.55 GiB/s) |
| Full `IKpsk2` handshake | `[817.50, 842.26, 870.66] µs` |
| Transport send DATA 1400 | `[3.5354, 3.7669, 4.1123] µs` (~354 MiB/s) |
| Transport receive DATA 1400 | `[4.2256, 4.2912, 4.3534] µs` (~311 MiB/s) |
| Replay sequential accept | `[29.160, 30.308, 31.485] ns` |
| Replay out-of-order accept | `[35.846, 36.497, 37.177] ns` |
| Replay duplicate check | `[1.7227, 1.7623, 1.8092] ns` |
| Reorder in-order push | `[202.73, 207.10, 212.05] ns` (~6.30 GiB/s) |
| Reorder swapped pair | `[467.66, 484.47, 500.71] ns` (~5.38 GiB/s) |
| Scheduler, 4 paths | `[1.2316, 1.2576, 1.2867] µs` (~1.04 GiB/s) |
| Feedback metrics + heartbeat, 8 paths | `[62.483, 63.726, 64.852] ns` |

**License/notices:** `scripts/check-licenses.ps1` now inventories the workspace dependency graph selected for `x86_64-pc-windows-msvc` (normal, build and dev edges) via `cargo tree --workspace --locked --target ... --edges normal,build,dev --prefix none --format '{p}|{l}'`. Result: **87 resolved packages, 83 third-party**, all licenses allowlisted (MIT, Apache-2.0, Unlicense, Unicode-3.0, BSD-2-Clause, BSD-3-Clause) and all listed in `THIRD_PARTY_NOTICES.md` (83 rows). New M2 dependencies: `snow` 0.10.3, `sha2` 0.11.3, `getrandom` 0.4.4, and dev-only `criterion` 0.8.2.

**Lint fix recorded:** strict clippy found and M2 fixed collapsed nested `if let` in `engine.rs` (two sites), a `&mut [u64]` latency-report signature, manual checked division in `scenarios.rs` (replaced with `checked_mul`/`checked_div`), and a bool `assert_eq!` in simulator CLI tests. No warnings were hidden or allowed globally.

**Not executed / pending for M2:** property tests (`proptest` is not a dependency; §5 rows remain unexecuted); fuzz targets and smoke runs (`FUZZ-PKT-001`, `FUZZ-HS-001`, etc. do not exist yet; M2 exit criterion on fuzz smoke is unmet); real UDP/TUN/server integration (M3); any Windows system, field, soak, security-audit or independent-implementation interop test; M2 tests on Linux/WSL2; `cargo-deny` binary and GitHub Actions workflow; key zeroization on drop (`zeroize` not present) and tests for it. The two-phone M1 characterization remains pending.

### 0.1.1 Property-test follow-up (2026-12-26, after M2 commit `1e599b0`)

**Scope:** dev-only `proptest` 1.12.0 (`default-features = false`, feature `std`) for `multilink-proto` and `multilink-core`; no runtime dependency or network/system change. Local CPU-only tests as a standard user.

Commands (all exit `0`; `$LASTEXITCODE` checked explicitly):

```powershell
cargo test -p multilink-proto --test property
cargo test -p multilink-core --test config_property
$env:PROPTEST_CASES = '8'; $env:PROPTEST_RNG_SEED = '42'
cargo test -p multilink-proto --test property
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pwsh -NoProfile -File scripts/check-licenses.ps1
cargo run -q -p multilink-sim -- run-all
```

| Suite | Location | Result |
|---|---|---|
| Protocol property tests | `crates/multilink-proto/tests/property.rs` | 15 passed |
| Config property tests | `crates/multilink-core/tests/config_property.rs` | 2 passed |
| **Property subtotal** | | **17 passed, 0 failed** |
| **Workspace total** (46 M1 + 2 config property + 79 proto unit + 15 proto property + 18 sim) | | **160 passed, 0 failed** |

- **Defaults:** fixed seed `0x4D756C74694C696E` (`5581486560434219374`), 64 cases per property, bounded input sizes, `failure_persistence = None` so failures do not leave `proptest-regressions/` files in the working tree. `PROPTEST_CASES` and `PROPTEST_RNG_SEED` override the defaults; env-override sanity run (`PROPTEST_CASES=8`, `PROPTEST_RNG_SEED=42`) passed 15/15 protocol property tests.
- **Coverage:** all eight properties in §5. `PROP-PROTO-001` = 7 tests (arbitrary outer bytes, arbitrary inner bytes, arbitrary body payloads, arbitrary handshake payloads, arbitrary handshake messages, one-bit-mutated handshake messages, arbitrary datagrams against transport); `PROP-PROTO-002` = 3 round-trip tests; `PROP-REPLAY-001`, `PROP-REORDER-001`, `PROP-REORDER-002`, `PROP-SCHED-001`, `PROP-SCHED-002` = 1 each; `PROP-CONFIG-001` = 2 tests.
- **Verification:** `cargo fmt --all -- --check` clean; `cargo clippy --workspace --all-targets -- -D warnings` clean (one collapsible-`if` lint in the new test file fixed; no warnings hidden); `cargo test --workspace` **160 passed, 0 failed**; `scripts/check-licenses.ps1` **94 resolved packages, 90 third-party** (7 new dev-only packages: `proptest` 1.12.0, `bitflags` 2.13.2, `core_detect` 1.0.0, `rand` 0.10.5, `rand_core` 0.10.1, `rand_xorshift` 0.5.0, `unarray` 0.1.4; allowlist unchanged, `deny.toml` unchanged); `cargo run -q -p multilink-sim -- run-all` **12/12 scenarios, 92/92 checks** (**simulated**; simulator code unchanged from `1e599b0`; seed-sweep evidence in §0.1).
- **Property-test caveats:** `PROP-SCHED-001` covers only `Balanced` and `Throughput` with static `Ready` paths (other policies intentionally prefer subsets or cap copies and are covered by deterministic unit tests); `PROP-SCHED-002` covers all five policies with static path metrics; property tests are bounded/sampled, not exhaustive proofs and not a substitute for fuzzing.

**Still pending after this follow-up:** fuzz targets/smoke run (M2 fuzz-smoke exit criterion unmet), key zeroization on drop, Linux/WSL2 compile/test, real UDP/TUN/server/Wintun integration, and the NFR-003/NFR-004/reorder-timer decisions. Hosted CI verification is recorded in §0.1.2; the §0.1 simulator caveats remain in force.

### 0.1.2 Hosted CI and dependency-policy verification (2026-12-29)

**Scope:** user-authorized private GitHub repository `Twinion16/MultiLink`; GitHub Actions ran remotely on GitHub-hosted Windows runners. No local network/system change.

- **Commit `a1fd001`**, CI run `52513654709`: `Windows fmt, clippy, test` passed (fmt, clippy, 160 tests). `License and dependency policy` failed at `cargo-deny check`: RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659 on `serde_json` 1.0.154 (need ≥1.0.157); warning that `serde` 1.0.229 is yanked; wildcard-dependency ban errors for workspace path deps without `version`.
- **Commit `def2ad7`** (fix): `serde_json` **1.0.157**, `serde`/`serde_core`/`serde_derive` **1.0.230**; root `[workspace.dependencies]` now has `version = "0.1.0"` alongside `path` for `multilink-core`/`multilink-proto`; `deny.toml` unchanged; `THIRD_PARTY_NOTICES.md` and docs synced. Local verification: `cargo fmt --all -- --check` exit `0`; `cargo clippy --workspace --all-targets -- -D warnings` exit `0`; `cargo test --workspace` **160 passed, 0 failed**; `scripts/check-licenses.ps1` **94 resolved packages, 90 third-party** exit `0`.
- **CI run `52515115405` on `def2ad7`** (https://github.com/Twinion16/MultiLink/actions/runs/52515115405): **both jobs passed** — `Windows fmt, clippy, test` (3m41s) and `License and dependency policy` (1m20s: license/notices script + `cargo-deny check`). Non-fatal annotation: Node.js 20 deprecation for `actions/checkout@v4`.
- **Caveats:** `cargo-deny` is still not installed locally (its pass is verified via CI); Linux CI, `nextest`, `audit`, coverage and fuzz jobs are not configured; the repository was still private at that time. See ADR-0039.

### 0.1.3 Partial secret zeroization follow-up (2026-12-29, branch `agent/opencode-core`)

**Scope:** local CPU-only tests as standard user; no network/system changes. Added runtime `zeroize` 1.9.2 (`default-features = false`, Apache-2.0 OR MIT) to `multilink-proto`; inventory **95 resolved packages / 91 third-party**, allowlist and `deny.toml` unchanged.

Commands (all exit `0`; `$LASTEXITCODE` checked explicitly):

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pwsh -NoProfile -File scripts/check-licenses.ps1
cargo run -q -p multilink-sim -- run-all
```

| Suite | Location | Result |
|---|---|---|
| Handshake unit tests (including zeroization test) | `crates/multilink-proto/src/handshake.rs` | 17 passed |
| Protocol unit tests total | `crates/multilink-proto/src/**` | 80 passed |
| **Workspace total** (46 M1 + 2 config property + 80 proto unit + 15 proto property + 18 sim) | | **161 passed, 0 failed** |

- **New coverage:** `handshake::tests::own_secret_types_zeroize_and_mark_zeroize_on_drop` asserts `ZeroizeOnDrop` bounds for `PrivateKey`, `Psk`, `StaticKeypair`, `InitiatorConfig`, `ResponderConfig` and checks `zeroize()` clears private key/PSK arrays while leaving public keys unchanged. Drop is implemented by calling `zeroize()`; this is not a memory-forensics/dump test.
- **Boundary:** our own secret types/configs wipe on drop and temporary keygen/PSK copies we control are wiped, but `snow 0.10.3` internal handshake/transport state (opaque private fields, no Drop/zeroize API) remains in memory. No mlock/crash-dump protection or DPAPI/Linux secret storage yet. Do not claim full zeroization.
- **Test harness fix:** `crates/multilink-cli/tests/cli.rs` temp config files now use `CARGO_TARGET_TMPDIR` (git-ignored `target/tmp`) instead of the shared user `%TEMP%`, because this restricted local shell sandbox denied freshly built test binaries under `target/` permission to write `%TEMP%`; plain `cargo test --workspace` passes without env overrides.
- **Other results:** `scripts/check-licenses.ps1` **95/91**; simulator `run-all` **12/12 scenarios, 92/92 checks (simulated)**; property suites unchanged (15 proto + 2 config).

**Still pending:** fuzz targets/smoke run, full `snow` state zeroization/secret storage, Linux/WSL2 compile/test, real UDP/TUN/server/Wintun integration, NFR-003/NFR-004/reorder-timer decisions. See ADR-0040.

### 0.1.4a M3 Linux server (2026-12-30)

- `cargo test --workspace` on Windows also covers `multilink-server` with a fake tunnel device and real loopback UDP.
- On Linux: `cargo test --workspace --exclude multilink-core --exclude multilink-cli`. Those two crates use Windows interfaces.
- Tunnel tests (root, only temporary network namespaces): `cargo test --release -p multilink-server --test netns -- --ignored --nocapture`.
- GitHub runs all of these. Results and limits: [docs/M3_LOCAL_TEST_REPORT.md](docs/M3_LOCAL_TEST_REPORT.md) (**local**).

### 0.1.4 M3 first slice — portable engine and real UDP loopback (2026-12-29, branch `agent/opencode-core`)

**Scope:** new workspace crate `multilink-engine` (portable client/server session state machines, no OS I/O in core; nonblocking `std::net::UdpSocket` wrappers). **Real UDP loopback tests** bind only ephemeral `127.0.0.1` sockets and use virtual microsecond timestamps with no wall-clock sleeps. Results are **local loopback**, not WSL2/TUN/shared-uplink or internet measurements.

Commands (all exit `0`; `$LASTEXITCODE` checked explicitly):

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pwsh -NoProfile -File scripts/check-licenses.ps1
cargo run -q -p multilink-sim -- run-all
```

| Suite | Location | Result |
|---|---|---|
| Engine feedback unit tests | `crates/multilink-engine/src/feedback.rs` | 3 passed |
| Engine state-machine integration tests | `crates/multilink-engine/tests/engine.rs` | 11 passed |
| Real UDP loopback integration tests | `crates/multilink-engine/tests/udp_loopback.rs` | 2 passed |
| **Engine subtotal** | | **16 passed, 0 failed** |
| **Workspace total** (46 M1 + 2 config property + 80 proto unit + 15 proto property + 18 sim + 16 engine) | | **177 passed, 0 failed** |

- **Engine tests cover:** handshake + dual-path registration and observed endpoints; encrypted data both directions using both paths; redundant policy same ciphertext/seq copies with first-copy delivery and replay duplicate dropping; path-limit rejection via `PATH_ACK`; heartbeat PING/PONG RTT/success updates; reorder in-order delivery + gap timeout skip; malformed/unknown-session/rate-limit handling; session cap + allowlist rejection; dead-path reconnect to a restarted server; graceful `SESSION_CLOSE`; config validation.
- **UDP loopback tests cover:** real kernel loopback handshake, two independently bound client sockets (`127.0.0.1:0`), encrypted data both directions, heartbeat exchange, graceful disconnect/session removal, and socket/path validation errors.
- **Verification:** `scripts/check-licenses.ps1` **96 resolved packages / 91 third-party** (new workspace package only); simulator **12/12 scenarios, 92/92 checks (simulated)**; property tests unchanged.
- **Caveats:** loopback only; no TUN/nftables aggregation, no Wintun/routes/DNS, no interface-bound sockets, no Tokio/async wrapper, no JSON status/structured logs yet; server scheduler uses default capacity/RTT assumptions until PONG feedback. WSL2/Linux toolchain and fuzz tooling plans are prepared in `docs/APPROVAL_PLANS.md` but not executed. See ADR-0041/0042.

### 0.1.5 Independent Noise vector follow-up (2026-12-29, branch `agent/opencode-core`)

Added `crates/multilink-proto/tests/noise_vector.rs` (1 test): builds `snow` initiator/responder for `Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s` using the published Cacophony test vector from snow's test corpus (`tests/vectors/cacophony.txt`, MIT OR Apache-2.0; prologue `"John Galt"`, 32-byte PSK at location 2, fixed static/ephemeral keys). It asserts exact handshake message ciphertexts, handshake hash, and four transport-message ciphertexts/plaintext round-trips. **Boundary:** verifies the underlying Noise suite configuration against an independent published vector; independent MultiLink wrapper/wire-protocol interop is still pending (ADR-0043). Workspace tests become **178** (`cargo test --workspace`); license inventory unchanged (96 resolved / 91 third-party; `snow` was already a dependency).

---

### 0.1.6 Review fixes and desktop CI (2026-12-30)

Results on the merged code. Nothing here is a field result.

| Suite | Result | Label |
|---|---|---|
| `cargo test --workspace` | 237 passed | local, simulated |
| Simulator `run-all` | 12/12 scenarios, 92/92 checks | simulated |
| Desktop unit tests | 66 passed | mocked |
| Desktop browser tests | 53 passed | mocked |
| Desktop bundle smoke tests | 2 passed | local |

- Engine tests run a real client and server over a simulated link (`crates/multilink-engine/tests/common/mod.rs`). They cover link failure, path setup and closing, sessions, addresses, MTU, ordering and socket errors.
- 50+20 Mbps links deliver 66.5 of 68 Mbps (simulated; 50.2 before the fixes).
- Hosted CI also tests the desktop app and its Tauri host.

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
- M2 evidence (2026-12-26): 97 additional tests in `multilink-proto` (unit tests only; no OS APIs) and `multilink-sim` (library/scenario tests and CLI tests that spawn the simulator binary with virtual time) pass as a standard user on Windows. The M2 crates have no Windows-only code and perform no real network, filesystem (outside test temp files) or privileged I/O; they have not yet been compiled/run on Linux/WSL2.

---

## 5. Property tests

**Status (2026-12-26, property-test follow-up):** **implemented and passing locally** — 17 tests (15 in `crates/multilink-proto/tests/property.rs`, 2 in `crates/multilink-core/tests/config_property.rs`); see §0.1.1 and ADR-0038. Defaults: fixed seed `0x4D756C74694C696E`, 64 cases per property, bounded inputs, `failure_persistence = None`. `PROPTEST_CASES` and `PROPTEST_RNG_SEED` override the defaults for longer/nightly runs.

| ID | Property | Tool | Coverage (2026-12-26) |
|---|---|---|---|
| PROP-PROTO-001 | Any byte sequence decodes to a typed error or a valid packet; never panics | `proptest` | 7 tests: arbitrary outer/inner bytes, body payloads, handshake payloads, arbitrary/mutated handshake messages, transport datagrams |
| PROP-PROTO-002 | Encode(decode(x)) == x for valid packets | `proptest` | 3 round-trip tests: outer frames, inner packets, handshake payloads |
| PROP-REPLAY-001 | A sequence accepted by the window is never accepted twice | `proptest` | 1 test: check/accept/commit agreement and duplicate rejection |
| PROP-REORDER-001 | Delivered packets are unique and in non-decreasing sequence order | `proptest` | 1 test: event trace with DATA/control/poll events |
| PROP-REORDER-002 | Buffer size never exceeds the configured cap | `proptest` | 1 test: packet/byte/control caps and packet conservation |
| PROP-SCHED-001 | Every ready path receives traffic over a long run | `proptest` | 1 test: `Balanced`/`Throughput`, static `Ready` paths, 180–240 packets |
| PROP-SCHED-002 | No path exceeds its in-flight cap | `proptest` | 1 test: all five policies, static `Ready` paths, submit/poll/release trace |
| PROP-CONFIG-001 | Valid configs round-trip; invalid configs never panic | `proptest` | 2 tests: valid config round-trip/canonical override; arbitrary text/selectors never panic |

Property tests use bounded input sizes so CI stays fast (protocol property suite runs in under a second on the 2-core laptop). `PROP-SCHED-001` is restricted to policies that are expected to distribute across all ready paths; deterministic unit tests cover `Latency`/`Failover`/`Redundant` preference behavior. Property tests are sampled, not exhaustive proofs and not a substitute for fuzzing (§6).

---

## 6. Fuzzing

**M2 evidence (2027-01-02).** [Hosted run on `18da222`](https://github.com/Twinion16/MultiLink/actions/runs/53286365943) completed all six original smoke targets without a crash. Each had a 30-second budget and a 4096-byte input limit. The [Linux and Windows jobs](https://github.com/Twinion16/MultiLink/actions/runs/53286366106) also passed.

**[Extended PR run](https://github.com/Twinion16/MultiLink/actions/runs/53288242394) on `dedf14b`.** All eight targets completed the 60-second budget without crashes. The runner reported 61 seconds per target. The input limit was 4096 bytes. These counts include repeated inputs.

| Target | Executions |
|---|---:|
| `fuzz_packet_codec` | 16,275,340 |
| `fuzz_handshake` | 22,967 |
| `fuzz_control` | 22,969,498 |
| `fuzz_config` | 587,760 |
| `fuzz_transport` | 16,548 |
| `fuzz_replay` | 17,618,911 |
| `fuzz_reorder` | 187,748 |
| `fuzz_scheduler` | 147,792 |

**Reproduce on Windows** from the repository root with the pinned toolchain.

```powershell
cargo test --locked -p multilink-proto -p multilink-sim
cargo run --locked --quiet -p multilink-sim -- run-all
```

On Windows 11 x64, `cargo test --locked --workspace` passed 637 tests with opt-in lab cases excluded. The protocol tests passed (103 unit, 15 property, one published Noise vector and three fixed v1 payload layouts). The simulator passed 9 CLI and 11 integration tests. The default seed passed 92/92 checks across all 12 named scenarios. These are **simulated** results. The additional integration test runs three and four paths twice each with the same seed. Path 0 carries data before it fails at 3 seconds. From 6.5 to 7.5 seconds the failed path delivers zero bytes and each survivor delivers data. Both reports repeat exactly, with zero ordering and invariant violations.

**Coverage.** See [the workflow](.github/workflows/m2-fuzz.yml) for the toolchain, build and run commands. The config target parses UTF-8 client TOML in memory, starting with the checked-in example. It never loads key files or opens sockets. The control target reads the first byte as the inner type and passes the remaining bytes to the body decoder. Longer nightly campaigns and CLI parsing are outside this smoke run. A green run only covers the inputs actually exercised.

| ID | Target | Corpus | Budget |
|---|---|---|---|
| FUZZ-PKT-001 | `fuzz_packet_codec` | Generated frames | 60 s PR smoke; 1 h nightly planned |
| FUZZ-HS-001 | `fuzz_handshake` | Generated payloads and local handshake | 60 s PR smoke; 1 h nightly planned |
| FUZZ-CTRL-001 | `fuzz_control` | Control type and payload bytes | 60 s PR smoke |
| FUZZ-CFG-001 | `fuzz_config` | `client.example.toml` | 60 s PR smoke |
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

**Current state (2026-12-29, including property tests, hosted CI, partial zeroization and M3 engine/UDP loopback slice):** `.github/workflows/ci.yml` runs a Windows fmt/clippy/test job and a dependency-policy job with `scripts/check-licenses.ps1` plus `cargo deny check`; `deny.toml` and `THIRD_PARTY_NOTICES.md` exist and the local license script passes (**96 resolved packages, 91 third-party**, target-specific inventory; M2 baseline commit was 87/83). `cargo test --workspace` now runs **178 tests total locally:** 46 M1 + 2 config property + 80 protocol unit + 15 protocol property + 18 simulation + 16 engine (including 2 real UDP loopback tests) + 1 independent Noise vector, and benchmarks (not run in CI). Hosted CI run `52515115405` on `def2ad7` passed both jobs (§0.1.2, ADR-0039); the zeroization and M3 engine commits after that are local-only branch work until pushed/PR-tested. **Still not locally executed/installed:** `cargo-deny` binary (verified in CI only); `nextest`, `audit`, coverage, Linux/WSL2 CI and fuzzing jobs are not configured; WSL2 toolchain and cargo-fuzz plans pending approval (`docs/APPROVAL_PLANS.md`). The matrix below remains the target.

| Job | Runner | Command/scope |
|---|---|---|
| `fmt` | Ubuntu | `cargo fmt --all --check` |
| `clippy` | Ubuntu + Windows | `cargo clippy --workspace --all-targets -- -D warnings` |
| `test-linux` | Ubuntu | `cargo nextest run --workspace` (non-privileged) |
| `test-windows` | Windows | Non-privileged tests; build check for `cfg(windows)` |
| `deny` | Ubuntu | `cargo deny check` |
| `audit` | Ubuntu | `cargo audit` |
| `fuzz-smoke` | Ubuntu, pinned nightly Rust | Eight 60-second smoke budgets on PRs to main and pushes to main |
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
- M2 protocol/simulator evidence is **simulated only** (virtual clock and seeded path models); no real UDP, TUN, client/server engine, Wintun or internet path was exercised, and simulator throughput/overhead numbers are not field measurements.
- M2 property tests use bounded inputs. See §6 for smoke coverage and exact run budgets.
- Secret handling is only **partially** zeroized (ADR-0040): our `PrivateKey`/`Psk`/config types wipe via `zeroize` on drop, but `snow 0.10.3` internal handshake/transport state is not zeroized and there is no mlock/crash-dump protection or DPAPI/Linux secret storage; no security audit has occurred. Do not describe the crypto/key handling as production-hardened or fully zeroized.
- M3 first-slice evidence is **local loopback only** (kernel `127.0.0.1` UDP sockets in tests; virtual timestamps): no WSL2/TUN/nftables aggregation, no Wintun/route/DNS/firewall, no interface-bound sockets, no independent internet paths, and no field throughput/failover claim. Platform environment plans (WSL2 Kali toolchain, nightly/cargo-fuzz) are unexecuted pending approval (`docs/APPROVAL_PLANS.md`).
- The independent Noise vector verifies the `snow` cipher-suite configuration only; no independent MultiLink protocol/wire implementation interoperability test exists yet (ADR-0043).
- Known simulator caveats are retained as warnings rather than hidden: SIM-003 last-PONG-to-Suspect (2,979,222 us) exceeds a literal 2 s reading of NFR-004 (outage-to-Suspect is 2,000,000 us); SIM-006 protocol overhead is 39,936 ppm but wire overhead including outer IPv4+UDP is 60,937 ppm (>5%, and 52,774 ppm at default 1400 payload) pending NFR-003 denominator clarification; SIM-002/SIM-010 throughput ratios exceed 100% because path serialization counts inner payload bytes while overhead is reported separately; SIM-007 reorder hold reaches p95 ~2.12 s and the 4096-packet cap due to per-gap deadline compounding under mixed health (bounded, but holds are high).
- Microbenchmark baselines on the 2-core/4-thread i7-6600U laptop vary under CPU contention and measure library primitives only; they do not establish 200 Mbps line-rate performance or memory targets (PERF-005/006/008 remain unmeasured).

These limitations must appear in release notes and field reports.

## Quick probes (ADR-0057)

`crates/multilink-engine/tests/fast_probes.rs` checks the timing, `busy_links.rs` checks links that are busy or slow but not cut. All results are **simulated**. The two studies are ignored by default and run by hand:

```powershell
cargo test -p multilink-engine --test fast_probes false_alarm_study -- --ignored --nocapture
cargo test -p multilink-engine --test busy_links busy_study -- --ignored --nocapture
```

Before is `main` at `bef1749`. Counts are client/server over 20 rounds of 10 s. "First version" is the engine before the review (`f9d69ca`).

| Case (2 links unless noted) | Suspect before | First version | Now | Dead before | Dead now | Mbps before | Mbps now |
|---|---|---|---|---|---|---|---|
| Full upload, 100 ms queue | 16/14 | 1/1 | 0/1 | 0/0 | 0/1 | 4.81 | 5.37 |
| Full upload, 1 s queue | 26/26 | 11/11 | 1/1 | 26/26 | 0/0 | 2.39 | 4.81 |
| Full upload, 2 s queue | 26/26 | 29/29 | 7/5 | 26/26 | 5/2 | 2.41 | 2.90 |
| Full download, 1 s queue | 36/36 | 6/4 | 2/1 | 16/35 | 0/0 | 2.82 | 2.97 |
| Full download, 2 s queue | 28/28 | 25/31 | 0/0 | 28/27 | 0/0 | 3.08 | 2.66 |
| Full download, 2 s queue, 1 link | 33/33 | 35/35 | 0/1 | 32/32 | 0/0 | 2.91 | 2.49 |
| Stall of 1.6 s | 0/0 | 6/5 | 1/1 | 0/0 | 0/0 | 1.00 | 1.00 |
| Stall of 2 s | 1/0 | 13/12 | 2/1 | 0/0 | 0/0 | 0.91 | 0.91 |
| Download, RTT 2 s longer for 4 s | 20/20 | 20/20 | 19/20 | 20/20 | 0/0 | 0.88 | 0.78 |
| Download, RTT 3 s longer for 4 s | 20/20 | 20/20 | 20/20 | 20/20 | 19/20 | 0.88 | 0.81 |

In the full download with 1 s queues the first version delivered more (3.79 Mbps), but with more false alarms.

**Known, not caused by this change:** when the RTT of a single link jumps by 0.4 to 0.8 s, its speed estimate collapses: 0.07 of 1 Mbps arrive, before and after. ADR-0058 fixes it, see the next section.

## Delay jumps (ADR-0058)

`crates/multilink-engine/tests/rtt_jumps.rs` lets the RTT jump for 20 s and then go back. All results are **simulated**. The two studies are ignored by default and run by hand:

```powershell
cargo test --release -p multilink-engine --test rtt_jumps jump_study -- --ignored --nocapture
```

Before is `main` at `be8c655`. 1 Mbps is sent. 8 seeds: half of them upload, half download, and the jump comes at another moment each time. Mbps, median / worst seed:

| RTT jump | 1 link before | 1 link now | 2 links, one jumps, before | now | 2 links, both jump, before | now |
|---|---|---|---|---|---|---|
| 0.2 s | 0.09 / 0.05 | 1.00 / 0.90 | 1.00 / 1.00 | 1.00 / 1.00 | 0.13 / 0.05 | 1.00 / 0.90 |
| 0.4 s | 0.11 / 0.04 | 1.00 / 0.93 | 1.00 / 0.99 | 1.00 / 0.99 | 0.11 / 0.04 | 1.00 / 0.93 |
| 0.6 s | 0.10 / 0.04 | 0.99 / 0.91 | 0.98 / 0.96 | 0.98 / 0.96 | 0.11 / 0.05 | 0.99 / 0.91 |
| 0.8 s | 0.10 / 0.05 | 0.99 / 0.85 | 0.97 / 0.95 | 0.97 / 0.95 | 0.11 / 0.05 | 0.99 / 0.85 |
| 1 s | 0.64 / 0.06 | 0.64 / 0.06 | 0.53 / 0.50 | 0.53 / 0.50 | 0.94 / 0.07 | 0.94 / 0.07 |
| 2 s | 0.96 / 0.34 | 0.96 / 0.34 | 0.71 / 0.50 | 0.71 / 0.50 | 0.96 / 0.58 | 0.96 / 0.58 |

- **RTT back to normal, 1 link, jumps of 0.2 to 0.8 s:** before 0.25 to 0.42 / 0.01, now 1.01 / 0.91. If the configured speed is 2 instead of 100 Mbps: now 0.91 to 1.01 / 0.85.
- **Good link cut 5 s after the other one jumped by 0.2 to 0.8 s:** before 0.22 to 0.26, now 0.71 to 0.76 over the 20 s, which include the cut.
- **Random loss, 1 link, with a jump of 0.6 s:** 2% loss 0.10 before, 0.97 now. 10% loss 0.10, now 0.60. 20% loss 0.01, now 0.05. Without a jump nothing changes: 0.99, 0.90 and 0.03. That 20% loss alone stops a single link is a separate known limit: loss above 10% counts as overload.

**A link that really becomes slow**, from 4 to 1 Mbps while 3 Mbps are offered, 1 link, 60 seeds. "Sent" is what goes into the link in the last 10 s, so more than 1.0 fills its buffer. "Lost" is runs with a lost session. Median / p90 / max:

| Buffer | RTT jump | Mbps before | Mbps now | Sent before | Sent now | Lost before | Lost now |
|---|---|---|---|---|---|---|---|
| 0.1 s | 0 | 0.75 / 0.87 / 0.91 | 0.75 / 0.87 / 0.91 | 0.73 / 0.93 / 2.17 | 0.73 / 0.93 / 2.88 | 2 | 2 |
| 0.1 s | 0.2 s | 0.25 / 0.57 / 0.67 | 0.80 / 0.89 / 0.90 | 0.10 / 0.44 / 1.27 | 0.86 / 0.96 / 1.27 | 3 | 3 |
| 0.3 s | 0 | 0.73 / 0.89 / 0.90 | 0.74 / 0.89 / 0.90 | 0.75 / 0.95 / 2.14 | 0.76 / 0.95 / 1.88 | 4 | 4 |
| 0.3 s | 0.2 s | 0.25 / 0.38 / 0.54 | 0.84 / 0.87 / 0.88 | 0.10 / 0.22 / 0.42 | 0.93 / 0.96 / 1.89 | 0 | 1 |
| 0.3 s | 0.6 s | 0.20 / 0.35 / 0.59 | 0.71 / 0.80 / 0.84 | 0.03 / 0.18 / 0.60 | 0.89 / 1.06 / 1.64 | 2 | 3 |
| 1 s | 0 | 0.64 / 0.83 / 0.90 | 0.64 / 0.84 / 0.90 | 0.68 / 1.08 / 1.85 | 0.69 / 0.98 / 2.09 | 12 | 12 |
| 1 s | 0.2 s | 0.23 / 0.65 / 0.74 | 0.70 / 0.81 / 0.85 | 0.09 / 0.63 / 1.85 | 0.82 / 1.38 / 2.38 | 11 | 11 |
| 1 s | 0.6 s | 0.41 / 0.52 / 0.62 | 0.67 / 0.78 / 0.81 | 0.11 / 0.50 / 2.14 | 0.91 / 1.93 / 2.74 | 11 | 14 |

The last two rows are the weak spot: some runs send too much for a while. Their answers take longer than 1 s and give no queue sample.

**Busy links** (`busy_study`, before / now): all 24 cases with 2 links are identical, and there are no new `Dead` changes. Longest gap over all 48 cases, median / p90 / max: 279 / 1583 / 1983 ms before, 266 / 1583 / 1983 ms now. The slowest tenth of the cases delivered 0.75 Mbps or less, now 0.85 or less, and the slowest one 0.07, now 0.75. A full single link delivers 2.42 to 3.71 Mbps, before 2.49 to 3.71. The largest losses are 3% (download, 2 s buffer: 2.49 to 2.42) and 1% (upload, 1 s and 2 s buffer). The repeated jumps of 0.2 and 0.4 s with 1 link, 0.07 before, now deliver 0.90 to 1.00.

## Deployment files

`crates/multilink-server/tests/netns/systemd.rs` installs `deploy/linux` with the real systemd and runs the server in a network namespace (**local**). It installs a service, so it skips itself everywhere except on GitHub. It checks: nothing starts without the internet interface, the privileges, a client's transfers, a crash, update and rollback, a program that refuses the settings, and that everything is undone. What no test covers is listed at the top of `docs/LINUX_SERVER_GUIDE.md`.
