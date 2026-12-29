# AGENTS.md — MultiLink shared engineering rules

**Status:** Shared project coordination file for every agent working on MultiLink.
**Applies to:** every worktree and branch.
**Authoritative facts:** [PROGRESS.md](PROGRESS.md) shows what works, what is open and what comes next; [PROJECT_STATE.md](PROJECT_STATE.md) wins for environment facts; [docs/PROTOCOL.md](docs/PROTOCOL.md) wins for wire format; [DECISIONS.md](DECISIONS.md) records accepted ADRs.

---

## 1. Mission

Build a genuine **Windows 11 system-wide, many-device internet bonding application**:

- Multiple independent internet sources must contribute bandwidth to one computer.
- Supported sources should eventually include Android USB tethering, multiple Wi-Fi hotspots through multiple Wi-Fi adapters, Ethernet, USB Ethernet, compatible USB modems, and other supported network interfaces.
- Do **not** impose an arbitrary fixed number of devices or paths. Treat the path set as dynamic/configurable. Existing v1 wire `path_id`/`MAX_PATHS = 8` is a protocol constraint to review/extend, not a product-level device cap; do not add new hard-coded device/path caps in backend, config, UI contract or tests.
- Primary objective: **maximum practical aggregate application throughput**, system-wide through a virtual network adapter.
- Keep the existing custom Rust multipath architecture (userspace UDP multipath tunnel, Wintun L3 adapter, Noise `IKpsk2`, Linux TUN/NAT aggregation server) as the primary direction.
- Plexo may be researched as a technical reference for network-aware downloading, but do not replace MultiLink with a Plexo-based download manager.
- The final product must be real networking, not a simulator or a dashboard with invented values.

## 2. Ownership and file boundaries

| Owner | Files / areas |
|---|---|
| **OpenCode (lead developer)** | `crates/**`, `Cargo.toml`, `Cargo.lock`, Rust protocol/networking implementations, client and server, simulation/integration tests, Rust/backend CI, backend architecture/protocol docs (`ARCHITECTURE.md`, `docs/PROTOCOL.md`, `TEST_STRATEGY.md`, `DECISIONS.md`, `PROJECT_STATE.md`, `HANDOVER.md`, `README.md`, `REQUIREMENTS.md`, `TECH_STACK.md`, `MILESTONES.md`, `IMPLEMENTATION_PLAN.md`, `SECURITY.md`, `THREAT_MODEL.md`, `deny.toml`, `THIRD_PARTY_NOTICES.md`, scripts) |
| **Antigravity (desktop frontend)** | `apps/desktop/**`, UI-specific components and styling, `docs/UI_BACKEND_CONTRACT.md`, frontend tests and desktop UX documentation |
| **Shared** | `AGENTS.md`, `.agents/skills/` project-specific skills |

Rules:

- **Never edit or overwrite files owned by the other agent.** If a backend/UI interface change is needed, coordinate through `docs/UI_BACKEND_CONTRACT.md` (Antigravity owns it); do not silently change field names, semantics or values.
- Do not modify unrelated untracked environment/tooling files (`opencode.json`, `skills-lock.json`, pre-existing third-party skill bundles) unless explicitly asked.
- Do not install unnecessary or unreviewed skill bundles. Keep project-specific skills in `.agents/skills/<name>/SKILL.md` with clear scope.
- If a task needs a change outside your ownership, document the needed change and leave it to the owner rather than editing it.

## 3. Git, branches and worktrees

- `main` must stay stable. It changes only through pull requests with green CI, merged with merge commits.
- The repository is public by decision of the owners (2026-12-30) and stays public until release. Commit with your GitHub no-reply address and check every diff for secrets and personal data.
- Say in the pull request who reviewed it. A review by the author is not an independent review.
- Update `PROGRESS.md` with every pull request.
- Start each change on a new branch from `main`, and keep backend and UI work in separate worktrees.
- Inspect `git status --short --branch`, current branch, `git log` and `origin/main` before editing.
- Commit coherent increments on your own branch with a clear message. Do not rewrite shared history or force-push.
- Preserve pre-existing work and unresolved files. Never use destructive commands to clean a dirty tree.
- Before staging, review the file list and `git diff --check`. Never commit `target/`, secrets, keys, PSKs, tokens, raw discovery JSON, packet captures with personal data, or temporary artifacts.
- After each increment, update the relevant living docs and record what is verified, simulated, local or unverified.

## 4. Project-specific skills

Load the relevant skill before working in that area:

- `.agents/skills/multilink-architecture/SKILL.md` — system components, boundaries, dynamic paths, data flow and decision process.
- `.agents/skills/rust-networking/SKILL.md` — Rust workspace, async/UDP patterns, errors, bounds, dependencies and tests.
- `.agents/skills/windows-networking/SKILL.md` — Windows discovery/probes, Wintun/route/DNS/service safety and G3 boundary.
- `.agents/skills/linux-tunnel-server/SKILL.md` — Linux TUN/NAT aggregation server, WSL2 constraints and M3 plan.
- `.agents/skills/protocol-security/SKILL.md` — wire format, Noise handshake, replay/reorder, secrets, hardening and fuzzing.
- `.agents/skills/network-testing/SKILL.md` — simulation, property/fuzz/integration/field evidence and labeling rules.
- `.agents/skills/multilink-ui/SKILL.md` — backend/frontend contract, data semantics and UI boundary.

## 5. Architecture and engineering principles

- Keep **portable networking code separate from platform-specific code**: protocol/session/scheduler/engine logic must compile and test without Windows APIs; Windows-specific code is `#[cfg(windows)]` or a separate module; Linux server/TUN code is isolated for Linux builds.
- The protocol core (`multilink-proto`) performs no OS/network I/O. `multilink-sim` is deterministic and uses a virtual clock. Future client/server engines should use injectable clocks, RNG and transport/socket abstractions where practical.
- Do not add arbitrary fixed limits on devices, paths or sessions beyond protocol/security needs; make limits configurable with documented safe defaults and explicit rejection/error behavior.
- Every packet path must remain encrypted/authenticated and replay-protected. No custom cryptography; use the documented Noise `IKpsk2` parameters and `snow` 0.10.3 until an ADR changes it.
- Never log keys, PSKs, plaintext payloads, tokens or sensitive connection details. Redact `Debug` for secret material; never claim full key zeroization while `snow` 0.10.3 internal state is not wiped.
- Never report simulated, synthetic or stale metrics as real application/network values. Label every result **simulated**, **local** or **field**, with commit/date/command/topology evidence.
- Prefer small, independently testable vertical slices with deterministic tests and measured evidence over large untested rewrites.

## 6. Safety, gates and approvals

Existing gates (see [PROJECT_STATE.md](PROJECT_STATE.md) and [HANDOVER.md](HANDOVER.md)):

- **G0:** architecture/protocol/license/milestone plan — approved.
- **G1:** Rust/VS Build Tools/SDK install — complete.
- **G2:** read-only discovery/probes — complete.
- **G3:** Wintun adapter, routes, DNS, firewall changes, Windows service — **pending M4; privileged**.
- **G4:** VPS spend, public UDP exposure, SSH, two-phone field test — **pending M5**.
- **G5:** release artifacts, code signing, public distribution — **pending M7**.

Never silently:

- install Wintun or load/create an adapter;
- modify routes, DNS, firewall, interface metrics, Wi-Fi/Ethernet settings;
- install a Windows service or persistent startup task;
- expose a public server, open external firewall ports, or bind non-loopback interfaces for development;
- purchase a VPS/paid service;
- upload private discovery data, secrets, captures or logs;
- bypass administrator approval.

Before any privileged operation, prepare an **exact action plan** covering: what changes and why, exact commands/APIs, required privileges, risks, rollback, verification, and whether a reboot is needed. Pause at the boundary for explicit user approval and record consent/results in `PROJECT_STATE.md`.

If nightly Rust, `cargo-fuzz`, a WSL/Linux toolchain install, WSL package install or any development-environment change is needed, prepare the exact plan and seek approval **before** changing the environment. Continue platform-independent implementation while waiting.

Unprivileged localhost/loopback tests and CPU-only builds/tests are allowed. Do not start WSL2/Docker or heavy builds/containers unnecessarily on this 2-core/4-thread, 7.8 GB laptop; do not run WSL2, Docker and VS/MSVC builds concurrently.

## 7. Quality gates and commands

Run repeatedly after changes (from the worktree root; check `$LASTEXITCODE` explicitly in PowerShell):

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pwsh -NoProfile -File scripts/check-licenses.ps1
```

For the desktop app, from `apps/desktop`:

```powershell
npm ci
npm run verify
pwsh -NoProfile -File scripts/check-licenses.ps1
cargo clippy --manifest-path src-tauri/Cargo.toml --locked --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml --locked
```

Relevant targeted checks:

```powershell
cargo run -q -p multilink-sim -- run-all
cargo test -p multilink-proto --test property
cargo test -p multilink-core --test config_property
cargo bench -p multilink-proto --bench proto_bench -- ...
```

Rules:

- Do not hide clippy warnings, weaken assertions, delete failing tests or mark tests ignored to get green.
- Add deterministic unit/property tests for new behavior and failure paths. Keep property tests bounded with fixed default seed (`0x4D756C74694C696E`), 64 cases and `failure_persistence = None`; `PROPTEST_CASES`/`PROPTEST_RNG_SEED` override for longer runs.
- Keep simulator output labeled **simulated**; local WSL2/loopback integration results are **local**, not field/internet aggregation.
- Any dependency change requires updating `Cargo.lock`, `THIRD_PARTY_NOTICES.md`, `scripts/check-licenses.ps1` audit and `deny.toml`/allowlist if licenses change. License allowlist is MIT, Apache-2.0, Unlicense, Unicode-3.0, BSD-2-Clause, BSD-3-Clause.
- Use Context7/current docs before writing code that depends on a library API or stating library facts; verify instead of relying on stale memory.
- Major protocol, security or architecture changes should receive independent review (NVIDIA Nemotron when available) and be recorded as an ADR in `DECISIONS.md`; do not blindly accept review advice.
- Update docs with each coherent increment: `PROJECT_STATE.md` (evidence), `HANDOVER.md` (resume state), `TEST_STRATEGY.md` (tests), `docs/PROTOCOL.md` (wire), `DECISIONS.md` (ADRs), `README.md`/`MILESTONES.md`/`IMPLEMENTATION_PLAN.md` when status changes.

## 8. Frontend contract

- Backend must expose stable, truthful interfaces for: adapter discovery; connection status; per-path throughput; combined throughput; latency; packet loss; active path info; server status; connect/disconnect lifecycle; errors and diagnostics.
- `docs/UI_BACKEND_CONTRACT.md` is owned by Antigravity. Backend changes must keep contract semantics accurate and never fake/stale-label data.
- Antigravity-owned UI files (`apps/desktop/**`, UI docs/tests) must not be edited by backend agents.

## 9. Current priorities (order of work)

1. **M2 closure/hardening:** fuzz harnesses for packet/handshake/control/config parsers; partial secret zeroization for our own secret types with explicit `snow 0.10.3` internal-state limitation; independent Noise interoperability/test vectors; resolve material protocol decisions in `DECISIONS.md`; keep property tests and deterministic simulation green. Do not chase checklist perfection at the expense of working networking; document justified remaining limitations.
2. **M3 real networking vertical slices:** real UDP client transport; real Linux UDP aggregation server; session/path management; authentication and encrypted session establishment; independently bound paths; `PATH_HELLO`/`PATH_ACK` and health monitoring; `PING`/`PONG` feedback; encrypted data plane; scheduler/reorder integration; reconnection/path failure; metrics/structured diagnostics; real localhost/WSL2 integration tests. Label local/shared-uplink results accurately.
3. Keep all Wintun/route/DNS/firewall/service/persistent changes behind G3; VPS/field behind G4; release behind G5.
