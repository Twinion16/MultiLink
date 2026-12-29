---
name: network-testing
description: MultiLink verification strategy for unit, property, fuzz, simulation, local integration and field tests, including evidence, labeling and exit-code rules. Use when adding tests, running verification, fuzzing, benchmarks, or recording results.
---

# Network Testing (MultiLink)

Use when writing/running tests, fuzzing, benchmarks, local UDP/TUN integration, or recording evidence. Full matrix: `TEST_STRATEGY.md`; current executed evidence: `PROJECT_STATE.md` §9 and `TEST_STRATEGY.md` §0–§0.1.2.

## Principles

1. Test risky logic first (parsing, crypto, replay, reorder, scheduler) before platform integration.
2. Deterministic before live: seeded virtual clock/randomness first; live network for integration/field evidence.
3. **Label honestly:** `simulated` (virtual clock/model), `local` (loopback/WSL2 shared uplink), `field` (real independent paths). Never present simulated/local numbers as internet throughput/aggregation.
4. Evidence over assertion: record commit, date, machine/OS, topology, exact command, raw/redacted output, exit code and label.
5. No fake/skipped tests; a missing/blocked test is reported as missing. Do not weaken assertions, delete failing tests, ignore tests or hide clippy warnings to get green.
6. Adversarial mindset: malformed packets, replays, hostile clients, crashes, leaks, resource exhaustion.

## Required verification commands

Run after each coherent change from the worktree root; check `$LASTEXITCODE` explicitly in PowerShell:

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pwsh -NoProfile -File scripts/check-licenses.ps1
```

Also relevant:

```powershell
cargo run -q -p multilink-sim -- run-all
cargo test -p multilink-proto --test property
cargo test -p multilink-core --test config_property
cargo bench -p multilink-proto --bench proto_bench -- ...
```

Do not run WSL2, Docker and MSVC builds concurrently on the 2-core/7.8 GB laptop. Do not install nightly Rust/`cargo-fuzz`/WSL packages without an exact plan and approval.

## Existing baseline (as of M2 / 2026-12-29)

- 160 workspace tests: 46 M1 (33 core unit + 3 native discovery + 3 interface probe + 7 CLI) + 2 config property + 79 protocol unit + 15 protocol property + 18 simulator.
- Simulator: 12/12 scenarios, 92/92 checks for default seed `0x4D756C74694C696E` and seeds `1..=12`; all simulated; known caveats (SIM-003/006/007/accounting) preserved as warnings.
- 12 Criterion benchmarks recorded; canonical baseline `TEST_STRATEGY.md` §0.1; exact invocation uses `--bench proto_bench`; lib-test argument form exits 101.
- Hosted GitHub Actions CI (Windows fmt/clippy/test + license script/`cargo-deny`) passes on latest pushed commit; local `cargo-deny` not installed.
- Not yet verified: fuzz smoke, real UDP/TUN/server/Wintun, Linux/WSL2 test run, independent Noise vectors/interop, field tests.

## Test categories and rules

- **Unit/property:** parse boundaries/truncation/malformed inputs; typed errors/no panic; deterministic. Property tests: `proptest`, bounded inputs, fixed default seed `0x4D756C74694C696E`, 64 cases, `failure_persistence = None`; `PROPTEST_CASES`/`PROPTEST_RNG_SEED` override for longer runs. `PROP-SCHED-001` intentionally only Balanced/Throughput with static Ready paths; don't weaken to claim other policies.
- **Simulation:** virtual clock only, no wall-clock sleeps; seeded RNG; same seed → identical report; every report `simulated=true`/label simulated; failing scenario prints seed/reproduce command; `run-all --json` contract tested.
- **Fuzzing:** targets planned in `TEST_STRATEGY.md` §6 (`FUZZ-PKT-001`, `FUZZ-HS-001`, `FUZZ-CTRL-001`, `FUZZ-CFG-001`); no network/admin; 60 s PR smoke/1 h nightly; crash is release blocker; corpus small or generated; fuzz not substitute for unit/property tests. Currently **not implemented** — installing cargo-fuzz/nightly requires approval.
- **Local integration (M3):** unprivileged loopback UDP tests first, then WSL2 with TUN/NAT; INT-001..012 (handshake, 2 paths, loss/failover, restart reconnect, NAT/forwarding, metrics, MTU, reorder/loss injection, path rebind, limits, graceful shutdown). `tc netem` only inside WSL2/Linux namespace with recorded changes/restore. Label **local**; WSL2 shares uplink.
- **Windows system tests (M4, privileged manual):** WIN-001..016 (Wintun create/packet I/O, routes, DNS, crash/reboot/sleep, USB, duplicate subnets, IPv6/DNS leaks, IPC ACL, service, DLL tamper, uninstall) only after G3 approval, exact plan/dry-run/current-state snapshot/rollback/verification; never CI/automated/unattended. Leak tests need capture, not just websites.
- **Field tests (M5, G4):** VPS + two phones on independent networks; FIELD-001..010; record devices/os/carriers/topology/timestamps/commands/raw data/caveats; no generalization beyond tested topology; no public VPS/spend without G4.
- **Security tests:** SEC-001..014 replay/tamper/flood/exhaustion/path spoof/NAT hijack/key perms/redaction/config injection/IPC/tamper/audit/secret scan/leaks/crash dumps. Crash dumps are secrets.
- **Benchmarks:** Criterion dev-only; record machine/date/build/command; variance under CPU contention expected; does not establish line-rate/200 Mbps targets.

## Evidence and docs

- Record executed commands/results in `TEST_STRATEGY.md` §0.x and `PROJECT_STATE.md` §9.x; distinguish verified `[V]`, documented `[D]`, unverified `[U]`.
- Keep test artifacts/captures out of Git; use synthetic fixtures and temp cleanup; no raw discovery JSON/MACs/SSIDs/keys/PSKs/payload dumps.
- Update counts, environment, limitations and next steps in living docs after each increment; commit coherent test+code+docs changes on `agent/opencode-core`; never merge to `main` without verification.
