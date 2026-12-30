# HANDOVER — MultiLink

> **Update 2026-12-30:** all backend and desktop pull requests, including the fixes from the independent review, are merged into `main`. [PROGRESS.md](PROGRESS.md) has the current status, the fixed bugs and the known limits. Older branch names, commits and test counts below are history.
>
> **M3 (2026-12-30):** the Linux server exists and meets the M3 exit criteria in local tests; see [docs/M3_LOCAL_TEST_REPORT.md](docs/M3_LOCAL_TEST_REPORT.md). Statements below that it is missing are history.

**Status:** M1 non-hardware implementation complete and locally verified; M2 protocol core, deterministic simulation, property tests and partial secret zeroization implemented and locally verified; independent Noise cipher-suite vector verified; M3 first slice (`multilink-engine` portable session engine + real UDP loopback transport) implemented and locally verified; hosted GitHub Actions CI green on `def2ad7` (review gaps: fuzz smoke/Linux/full zeroization; environment plans await approval; `cargo-deny` verified via CI, not installed locally) — G0 approved; G2 complete; G1 complete; M1 two-phone field characterization pending
**Branch/worktree:** backend work on `agent/opencode-core` (pushed; draft PR #1 https://github.com/Twinion16/MultiLink/pull/1; multi-agent shared baseline `c4ebfe9`); UI worktree `C:\Users\Laptop\Projects\MultiLink-UI` on `agent/antigravity-ui` (desktop shell/contract baseline present). All of it is merged into `main` (2026-12-30); start new work from `main`.
**Last updated:** 2026-12-29
**Audience:** The next engineer or AI agent resuming this project.

This document tells you where the project is, what is safe to do, what requires approval, and how to reproduce the environment. A read-only M1 implementation exists (native discovery, diagnostics and interface-bound TCP probes), an M2 protocol library plus deterministic simulator exist (`multilink-proto`, `multilink-sim`), and an M3 portable session engine plus nonblocking real UDP loopback transport exist (`multilink-engine`). No Linux TUN/NAT aggregation server, platform interface-bound sockets, Wintun adapter or service exists yet, and no privileged system/network changes have been made.

---

## 1. Current state in one paragraph

Milestone 0 is approved (G0). **G2 read-only discovery is complete (2026-11-24)** and **G1 toolchain installation is complete and verified (2026-11-27)**. The M1 Windows network discovery CLI is implemented and locally verified (2026-12-22): native Win32 discovery via `GetAdaptersAddresses`/`GetIfEntry2`/`GetIpForwardTable2`, read-only PnP evidence and JSON/CLI manual overrides, interface-bound IPv4/IPv6 TCP probes using `IP_UNICAST_IF`/`IPV6_UNICAST_IF`, 46 tests, CI/license tooling, and live Wi-Fi verification (both families; one earlier transient IPv6 timeout recorded honestly). M1 formal closure remains pending the two-phone USB-tether characterization (no phones connected). The M2 protocol core and deterministic simulator are implemented and locally verified (2026-12-26, baseline commit `1e599b0`): `multilink-proto` (codec, `snow` `IKpsk2` handshake wrapper, replay window, session transport, bounded reorder buffer, WDRR scheduler; 79 unit tests) and `multilink-sim` (seeded virtual-clock simulator, 12 scenarios, 18 tests; **12/12 scenarios, 92/92 checks** for default seed and seeds 1–12, all labeled **simulated**); plus the property-test follow-up (17 property tests: 15 protocol + 2 config; **160 workspace tests total**, 12 Criterion benchmarks, license/notices at **94 resolved / 90 third-party** packages; M2 baseline commit had 143 tests and 87/83 packages). M2 review gaps remain: no fuzz targets/smoke run, no Linux/WSL2 run, and simulator caveats for NFR-003 wire overhead, NFR-004 last-PONG timing and SIM-007 reorder hold latency. Partial secret zeroization was added on 2026-12-29 (ADR-0040): `PrivateKey`, `Psk`, `StaticKeypair`, `InitiatorConfig` and `ResponderConfig` wipe on drop via `zeroize` 1.9.2, but `snow 0.10.3` opaque internal handshake/transport state is not wiped and there is no secret storage/mlock yet. Shared multi-agent rules and skills live in `AGENTS.md` + `.agents/skills/`; backend works on `agent/opencode-core`, UI worktree `MultiLink-UI` on `agent/antigravity-ui` from baseline `c4ebfe9`. The repository is pushed to the private GitHub remote `Twinion16/MultiLink`; hosted GitHub Actions CI passed both jobs on commit `def2ad7` (run `52515115405`: Windows fmt/clippy/test and license script + `cargo-deny`; see `PROJECT_STATE.md` §9.4.2/§9.4.3 and ADR-0039/ADR-0040). The design remains a Windows userspace multipath UDP tunnel using Wintun, Noise `IKpsk2`, per-path interface binding, and a Linux TUN/NAT aggregation server. No Wintun, network configuration, routes, DNS, firewall, proxy, service or driver changes were made during G1, M1 or M2.

---

## 2. Read order

1. [README.md](README.md) — overview and status.
2. [PROJECT_STATE.md](PROJECT_STATE.md) — verified environment and what is not verified.
3. [docs/M1_DISCOVERY.md](docs/M1_DISCOVERY.md) — M1 native discovery/probes, tests, verified results and gaps.
4. [docs/M1_PHONE_TEST_PLAN.md](docs/M1_PHONE_TEST_PLAN.md) — **pending** two-phone USB-tether characterization plan.
5. [PROJECT_STATE.md](PROJECT_STATE.md) §9.4–§9.5 and [TEST_STRATEGY.md](TEST_STRATEGY.md) §0.1–§0.1.4 — M2/M3 executed verification, property/zeroization follow-ups and M3 engine/real UDP loopback slice (simulator results simulated; loopback results local).
6. [DECISIONS.md](DECISIONS.md) — accepted/proposed/rejected decisions (M1 ADRs 0029–0032, M2/M3 ADRs 0033–0042) and remaining open product decisions.
7. [docs/APPROVAL_PLANS.md](docs/APPROVAL_PLANS.md) — **unexecuted** exact plans for WSL2 Kali toolchain/networking setup (Plan A) and Rust nightly + `cargo-fuzz` (Plan B).
7. [ARCHITECTURE.md](ARCHITECTURE.md) — components, data flow, Windows integration.
8. [docs/PROTOCOL.md](docs/PROTOCOL.md) — wire format, handshake, replay/reorder (M2 implementation notes).
9. [REQUIREMENTS.md](REQUIREMENTS.md) — FR/NFR IDs and acceptance criteria.
10. [IMPLEMENTATION_PLAN.md](IMPLEMENTATION_PLAN.md) — tasks, estimates, gates.
11. [MILESTONES.md](MILESTONES.md) — exit criteria and release gates.
12. [TEST_STRATEGY.md](TEST_STRATEGY.md) — how evidence is produced.
13. [THREAT_MODEL.md](THREAT_MODEL.md) and [SECURITY.md](SECURITY.md) — threats and controls.
14. [TECH_STACK.md](TECH_STACK.md) and [NETWORKING_RESEARCH.md](NETWORKING_RESEARCH.md) — technologies and sources.

If you only read one file before touching the machine, read `PROJECT_STATE.md` and this one.

---

## 3. What is done

- Environment inspection (OS, tools, network, WSL2, Wintun artifact).
- **G2 read-only discovery (2026-11-24):** adapters, IPv4/IPv6 addresses, routes, DNS, firewall/proxy state, listeners and limited reachability. No changes; evidence in [PROJECT_STATE.md](PROJECT_STATE.md) §4 and §9.1.
- **G1 toolchain installation and verification (2026-11-27):** VS Build Tools 2022, MSVC, Windows SDK, Rustup/Rust 1.100.0, rustfmt and clippy installed as approved; smoke test passed. Evidence in [PROJECT_STATE.md](PROJECT_STATE.md) §5, §6.1 and §9.2.
- Research on Wintun, WireGuard, MPTCP, MP-QUIC, Plexo, OpenMPTCProuter, ZeroTier, glorytun/mud, MLVPN, Windows socket binding, Android tethering.
- Architecture, protocol draft, requirements, threat model, security policy, tech stack, test strategy, milestones, implementation plan, decisions.
- Git repository initialized 2026-11-27; initial commit `bcc910a` includes docs, `.gitignore` and `LICENSE-MIT`/`LICENSE-APACHE` (MIT OR Apache-2.0; copyright **MultiLink contributors**, provisional).
- **M1 implementation complete and locally verified (2026-12-22):** native Win32 `discover`/`doctor`, interface-bound IPv4/IPv6 `probe`, PnP bus/service/parent evidence, read-only JSON config + repeatable `--override` manual overrides, 46 passing tests, `fmt`/strict `clippy`/`test`/license-script clean, CI workflow + `deny.toml` + `THIRD_PARTY_NOTICES.md`, live Wi-Fi verification, and documentation (see [docs/M1_DISCOVERY.md](docs/M1_DISCOVERY.md) and [PROJECT_STATE.md](PROJECT_STATE.md) §9.3). Committed on `main` after `bcc910a`.
- **M2 protocol core and deterministic simulator complete locally (2026-12-26, baseline commit `1e599b0`):** `multilink-proto` (wire codec, `snow` `IKpsk2` handshake wrapper, 1024-bit replay window, session transport, bounded reorder buffer, WDRR scheduler; 79 unit tests) and `multilink-sim` (seeded virtual-clock simulator with 12 scenarios; 18 tests; 12/12 scenarios, 92/92 checks for default seed and seeds 1–12, all **simulated**); 143 workspace tests, fmt/strict clippy/license script clean; 12 Criterion benchmarks recorded in `TEST_STRATEGY.md` §0.1; license allowlist expanded (BSD-2/BSD-3) and target-specific audit at 87 resolved/83 third-party packages; docs updated (PROTOCOL, TEST_STRATEGY, PROJECT_STATE §9.4, ADR-0033–0037). Committed on `main` after M1.
- **M2 property-test follow-up complete locally (2026-12-26):** dev-only `proptest` 1.12.0; 17 property tests (15 protocol in `crates/multilink-proto/tests/property.rs`, 2 config in `crates/multilink-core/tests/config_property.rs`); workspace **160 tests**; fmt/strict clippy/tests/license script/simulator `run-all` clean; 94 resolved/90 third-party packages; docs updated (TEST_STRATEGY §0.1.1/§5, PROJECT_STATE §9.4.1, ADR-0038). Committed on `main` after `1e599b0`.
- **M2 partial-zeroization follow-up complete locally (2026-12-29, branch `agent/opencode-core`):** added `zeroize` 1.9.2 runtime dependency; `PrivateKey`/`Psk` and config/keypair types wipe on drop; temporary keygen/PSK copies wiped; new handshake unit test; workspace **161 tests**; inventory **95 resolved / 91 third-party**; CLI test temp helper moved to `CARGO_TARGET_TMPDIR` so standard `cargo test --workspace` passes in restricted sandboxes. `snow 0.10.3` internal state is still not zeroized (documented limitation). See §9.4.3/ADR-0040.
- **Shared multi-agent baseline (2026-12-29, `c4ebfe9`):** added `AGENTS.md` and 7 project skills under `.agents/skills/`; backend branch `agent/opencode-core` in `MultiLink`; sibling worktree `MultiLink-UI` on `agent/antigravity-ui` created from that baseline.
- **M3 first slice complete locally (2026-12-29, branch `agent/opencode-core`):** new workspace crate `multilink-engine` (portable client/server session state machines + nonblocking `std::net::UdpSocket` wrappers) with **16 tests** (3 unit + 11 engine + 2 real UDP loopback). Real loopback UDP verifies handshake, two independently bound paths, encrypted data both directions, heartbeats and disconnect; in-memory tests cover redundant same-seq copies, limits/rate-limiting, reorder timeout, malformed/unknown traffic, reconnect to restarted server and config validation. Workspace **178 tests**; inventory **96 resolved / 91 third-party** (new workspace package only). An independent Noise cipher-suite vector test (`crates/multilink-proto/tests/noise_vector.rs`) verifies the published Cacophony `IKpsk2/ChaChaPoly/BLAKE2s` vector (ADR-0043); full MultiLink wrapper/wire interop still pending. Plans for WSL2 Kali toolchain and nightly/cargo-fuzz are in [docs/APPROVAL_PLANS.md](docs/APPROVAL_PLANS.md) but unexecuted. See `PROJECT_STATE.md` §9.5/§9.5.1, `TEST_STRATEGY.md` §0.1.4/§0.1.5 and ADR-0041/0042/0043.
- **GitHub remote and hosted CI (2026-12-29):** repo `Twinion16/MultiLink` created (private then, public now) and `main` pushed. CI run `52513654709` on `a1fd001` passed Windows tests but failed dependency policy (RUSTSEC advisories on `serde_json` 1.0.154, yanked `serde` 1.0.229, wildcard path-dep ban). Fixed in `def2ad7` (serde_json 1.0.157, serde 1.0.230, versioned workspace path deps); CI run `52515115405` passed both jobs (Windows fmt/clippy/test; license script + cargo-deny). `cargo-deny` is still not installed locally; see ADR-0039.
- Wintun 0.14.1 DLL downloaded to a temp folder during M0, hash and signature verified (not installed/loaded).
- WSL2 Kali TUN capability verified.

## 4. What is not done

- **M1 formal closure pending:** two-phone USB-tether characterization is pending (no phones connected; plan in [docs/M1_PHONE_TEST_PLAN.md](docs/M1_PHONE_TEST_PLAN.md)). The implementation gaps (PnP evidence, manual override, CI/`cargo-deny` config, config/error skeleton) are closed in code/tooling; hosted GitHub Actions CI now passes on `def2ad7` (including `cargo-deny`), though `cargo-deny` is still not installed locally.
- **M2 gaps (not formally closed):** fuzz targets/smoke runs not implemented (fuzz-smoke exit criterion unmet; Plan B in `docs/APPROVAL_PLANS.md`); secret handling is only partially zeroized (`PrivateKey`/`Psk`/config types wipe on drop via `zeroize`, ADR-0040, but `snow 0.10.3` internal handshake/transport state is opaque and not wiped; no mlock/DPAPI/Linux secret storage); M2 not compiled/tested on Linux/WSL2 (Plan A in `docs/APPROVAL_PLANS.md`); simulator-only feedback and documented NFR/accounting/reorder-timing caveats (ADR-0035/0036/0042). Property tests are implemented (17 tests; bounded defaults, ADR-0038) and an independent Noise cipher-suite vector passes (ADR-0043), but full independent MultiLink protocol/wire interop remains pending; property tests are not a substitute for fuzzing. Hosted CI is green on `def2ad7` (ADR-0039).
- **M3 in progress (first slice done, not complete):** portable engine + real UDP loopback transport implemented/tested locally; still missing Linux TUN/nftables aggregation server (`multilink-server`), WSL2/interface-bound sockets, Windows Wintun/routes/DNS/service (G3), Tokio/async wrapper, persistent config/secret loading, JSON status/structured logs, PMTU probing, real independent-path/field tests. Environment plans await approval.
- No Wintun adapter created.
- No routes, DNS, firewall, proxy or drivers changed.
- No server deployed, no VPS, no phones connected/characterized.
- No installer or release.
- No performance measurement on real internet paths; no internet aggregation claim (all M2 throughput/overhead results are simulated).

---

## 5. Approvals required

| Gate | What it allows | Status |
|---|---|---|
| **G0** | Approve architecture, protocol direction, license, milestone plan | **Approved 2026-11-24** |
| **G1** | Install Rust, VS Build Tools 2022, Windows SDK (administrator) | **Complete 2026-11-27** |
| **G2** | Read-only adapter/route/DNS discovery and probes | **Complete 2026-11-24** |
| **G3** | Wintun adapter, route/DNS/firewall changes (privileged) | Pending M4 |
| **G4** | VPS spend, public UDP exposure, two-phone field test | Pending M5 |
| **G5** | Release artifacts and public distribution | Pending M7 |

Do not treat one gate as permission for another. For example, G2 does **not** allow creating a Wintun adapter.

---

## 6. Environment setup and recorded results

### 6.1 G1 execution result (COMPLETE — 2026-11-27)

G1 was executed per the approved plan. VS Build Tools was installed by the user with the approved elevated winget command; the agent verified actual versions, installed Rustup/Rust/components in user scope after checksum verification, and ran smoke tests. No network configuration was changed.

| Item | Actual result |
|---|---|
| VS Build Tools | **17.14.45+37906.3** (`VisualStudio/17.14.45+37906.3`, BuildTools, isComplete=true, isRebootRequired=false) |
| MSVC toolset dir | **14.44.35207** |
| `cl` | **19.44.35230** for x64 (`VsDevCmd.bat -arch=amd64 -host_arch=amd64`) |
| Windows SDK | **10.0.26100.0** (`ProductVersion 10.0.26100`, KitsRoot10 present) |
| Rustup | **1.29.3 (edbc831ce 2026-11-02)**; `rustup-init` SHA-256 verified: `38027D51D69A5D05493627A0634DBEA52D6CD793C8F072D2373D3F4163EEC7DB` |
| Rust toolchain | **1.100.0-x86_64-pc-windows-msvc** (default, active) |
| `rustc` | **1.100.0 (0ef1bc386 2026-11-09)**, LLVM 23.1.5 |
| `cargo` | **1.100.0 (3acc79c0c 2026-11-05)** |
| `rustfmt` | **1.11.0-stable (0ef1bc3860 2026-11-09)** |
| `clippy` | **0.1.100 (0ef1bc3860 2026-11-09)** |
| Components | cargo, clippy, llvm-tools, rust-std, rustc, rustfmt (x86_64-pc-windows-msvc) |
| Smoke test | `cargo new/build/run` outside repo: **PASS** (`Hello, world!`) |
| Disk before G1 | 73.9 GB free (pre-G1 baseline) / 70.6 GB at session pre-check |
| Disk after G1 | **64.8 GB free** on `C:` (234.6 GB total) |

**Safety:** no Wintun, no adapter/route/DNS/firewall/proxy/service changes, no Wi-Fi/Ethernet configuration changes.

### 6.2 G1 rollback (if ever needed)

```powershell
rustup self uninstall
winget uninstall --id Microsoft.VisualStudio.2022.BuildTools -e --accept-source-agreements
```

Check **Settings → Apps** for a separately installed Windows SDK before removing it. No project files or network configuration are affected by G1.

### 6.3 Repository (initialized 2026-11-27)

The workspace is a Git repository. Initial commit `bcc910a` contains the M0 docs, toolchain record and first-pass M1 files; `main`/`origin/main` is at `8178518`. Multi-agent workflow (2026-12-29): shared rules/skills committed at `c4ebfe9` on `agent/opencode-core`; backend works in `C:\Users\Laptop\Projects\MultiLink` on `agent/opencode-core`; Antigravity UI worktree is `C:\Users\Laptop\Projects\MultiLink-UI` on `agent/antigravity-ui` (created from `c4ebfe9`). Do not edit each other's owned files (`AGENTS.md` §2). Check the current state before touching anything:

```powershell
git status --short --branch
git log --oneline --decorate -5
git diff --stat
```

Keep raw discovery JSON (MACs/private addresses/temp artifacts) out of Git. Do not commit keys, PSKs, config with real endpoints, packet captures with personal data, or `target/`.

### 6.4 WSL2 server environment

The default WSL distro is `docker-desktop` (stopped). Kali is installed and stopped:

```text
NAME              STATE      VERSION
docker-desktop    Stopped    2
kali-linux        Stopped    2
```

Start Kali and verify TUN:

```powershell
wsl -d kali-linux
```

Inside Kali (the default user is root in this installation):

```bash
uname -srm
test -c /dev/net/tun && echo TUN_OK
ip tuntap add dev mltest0 mode tun && ip link del mltest0 && echo TUNTAP_OK
```

Verified during M0:

```text
Linux 6.18.33.2-microsoft-standard-WSL2 x86_64
TUN_OK
TUNTAP_OK
MPTCP_ABSENT
```

Install build tools when needed (review before running):

```bash
apt update
apt install -y build-essential pkg-config libssl-dev nftables iproute2 \
  tcpdump iperf3 curl git
```

For Rust inside WSL, prefer a reviewed rustup install rather than a blind `curl | sh`:

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs -o rustup-init.sh
# inspect rustup-init.sh, then:
sh rustup-init.sh
```

Pin the toolchain and verify:

```bash
rustc -V
cargo -V
```

### 6.5 WSL2 networking note

WSL2 has its own virtual network. The Windows side has `vEthernet (WSL (Hyper-V firewall))` at `172.21.80.1/20`; the Kali VM has an address in that subnet. Windows can reach the VM over that address. `localhost` forwarding is reliable for TCP but **UDP forwarding is not guaranteed**; for the tunnel, use the WSL VM's IP (from `wsl -d kali-linux hostname -I`) or configure mirrored networking. Verify before assuming.

All WSL2 paths share the Windows host's uplink. Local tests validate protocol/NAT/failover logic, not real internet aggregation.

### 6.6 Docker alternative

Docker CLI 29.8.2 is installed; the daemon is not running. Once the server image exists:

```powershell
docker run --rm -it `
  --cap-add=NET_ADMIN --device /dev/net/tun `
  -p 51820:51820/udp `
  -v ${PWD}/server.toml:/etc/multilink/server.toml:ro `
  multilink-server:dev
```

Do not use `--privileged`. Do not bake secrets into the image.

---

## 7. Current M1/M2 status and next tasks

The M1 non-hardware implementation is complete, locally verified (2026-12-22) and committed on `main` after `bcc910a`. **M1 is not yet formally closed** because the two-phone USB-tether characterization is pending. See [docs/M1_DISCOVERY.md](docs/M1_DISCOVERY.md), [docs/M1_PHONE_TEST_PLAN.md](docs/M1_PHONE_TEST_PLAN.md) and [PROJECT_STATE.md](PROJECT_STATE.md) §9.3, §10.1.

Completed M1:

1. **M1-T1:** Cargo workspace, `rust-toolchain.toml` (Rust 1.100.0 + rustfmt/clippy/llvm-tools), `.github/workflows/ci.yml`, `deny.toml`, `THIRD_PARTY_NOTICES.md`, `scripts/check-licenses.ps1`, read-only config parsing and typed errors. Local fmt/strict-clippy/tests/license script pass; hosted CI (including `cargo-deny`) passes on `def2ad7`, while the `cargo-deny` binary is still not installed locally.
2. **M1-T2:** Native adapter enumeration with `GetAdaptersAddresses` + `GetIfEntry2`; NDIS filter pseudo-interfaces excluded; required JSON fields present (24 real adapters on the latest live run).
3. **M1-T3:** Route/default-route enumeration with `GetIpForwardTable2`; interface metrics joined; shared USB-tether prefix/gateway warnings implemented and unit/synthetic tested, not yet exercised with phones.
4. **M1-T4:** Evidence-bearing classification plus PnP enumerator/service/parent evidence (`pnp_bus`, `pnp_service`, `pnp_parent_chain`) and read-only JSON config/repeatable CLI `--override SELECTOR=CLASS` manual overrides; interface-bound IPv4/IPv6 probes using `IP_UNICAST_IF`/`IPV6_UNICAST_IF` with no admin. 16 adapters carried all three PnP evidence kinds on the latest live run.
5. **M1-T5:** `discover`, `doctor` and `probe` human/JSON output with documented exit codes and 13 doctor checks.
6. **M1-T6:** 46 passing tests, docs and [docs/M1_PHONE_TEST_PLAN.md](docs/M1_PHONE_TEST_PLAN.md) written; phone characterization itself is **pending**.

M2 status (2026-12-29, locally verified; **not formally closed**):

- Done in code: `multilink-proto` codec (fixed sizes/validation, MTU floor 576), `snow` `IKpsk2` handshake wrapper, replay window + transport, bounded reorder buffer, WDRR scheduler (80 unit tests + 15 property tests, including partial secret zeroization with `zeroize`); independent Noise vector test (`noise_vector.rs`); `multilink-sim` virtual-clock simulator (12 scenarios, 18 tests; 12/12 scenarios, 92/92 checks for default seed and seeds 1–12, all labeled **simulated**); `multilink-engine` portable client/server engine + nonblocking real UDP wrappers (16 tests; real `127.0.0.1` UDP loopback verified); 12 Criterion benchmarks (baseline in `TEST_STRATEGY.md` §0.1); config property tests (2); dependencies/dev profile/license allowlist/notices/script updated (**96 resolved / 91 third-party**; M2 baseline 87/83); docs + ADR-0033–0043 updated; hosted CI green on `def2ad7` (run `52515115405`); workspace total **178 tests**.
- Remaining M2 gaps: fuzz targets and smoke run (M2 exit criterion unmet; Plan B awaiting approval); full secret zeroization/secret storage (`PrivateKey`/`Psk`/config types wipe on drop via `zeroize`, but `snow 0.10.3` internal handshake/transport state is opaque and not wiped; no mlock/DPAPI/Linux secret storage); Linux/WSL2 compile/test (Plan A awaiting approval); full independent MultiLink protocol/wire interop (Noise cipher-suite vector verified in ADR-0043). NFR-003/NFR-004/reorder/redundant/scope decisions resolved in ADR-0042; property tests are done but bounded/sampled (ADR-0038); `cargo-deny` passes in CI but is not installed locally (ADR-0039); partial zeroization boundary is ADR-0040.
- M3 first slice done: portable engine + real UDP loopback tests (ADR-0041). Pending: Linux TUN/nftables server (`multilink-server`), platform interface-bound sockets, Wintun (G3), Tokio/async runtime, config/secret loading, JSON metrics/structured logs, PMTU probing, local WSL2 integration and field validation.

Next tasks (M1 closure):

1. Connect the two phones and execute [docs/M1_PHONE_TEST_PLAN.md](docs/M1_PHONE_TEST_PLAN.md), record results in `PROJECT_STATE.md` / `docs/M1_DISCOVERY.md`, or obtain explicit user acceptance of the unverified gap.
2. Hosted GitHub Actions CI and `cargo-deny` have now run and pass on `def2ad7` (run `52515115405`); keep the result recorded in `PROJECT_STATE.md` §9.4.2. Optionally install `cargo-deny` locally for pre-push checks.
3. Update M1 evidence/checkboxes and record M1 review/closure.

Next tasks (M2 closure / M3 start):

1. Seek approval for `docs/APPROVAL_PLANS.md`: Plan A (WSL2 Kali Rust 1.100.0 + networking tools) to compile/test M2/M3 crates and build the Linux TUN/nftables server; Plan B (nightly + cargo-fuzz, NCSA allowlist review for `libfuzzer-sys`) for fuzz smoke. Partial `zeroize` wiping is done (ADR-0040) — decide full `snow 0.10.3` internal-state zeroization/secret storage in M3/M4; independent Noise cipher-suite vector is done (ADR-0043), full MultiLink wrapper/wire interop vectors remain open. Property tests are done (17 tests, ADR-0038); extend them nightly via `PROPTEST_CASES`/`PROPTEST_RNG_SEED`.
2. Protocol/requirement decisions for NFR-003/NFR-004/reorder/redundant/IPv6/multi-user/rekeying are resolved in ADR-0042; keep simulator caveats visible.
3. Continue M3 vertical slices: implement Linux server TUN/nftables integration (`multilink-server`) and client binary/platform socket binding after approval; add config/secret loading and JSON metrics/structured logs (M3-T6/UI contract mapping with Antigravity); write more local/WSL2 integration tests. Do not start M4 (Wintun/routes/DNS) before M3 is working and G3 is approved; do not deploy to a VPS or claim internet aggregation before G4/M5.

---

## 8. Safety rules

### 8.1 Privileged operations

- Never create a Wintun adapter, change a route, change DNS, or add a firewall rule without explicit user approval.
- Always print a dry-run of the exact changes first.
- Record the current state before changing it.
- Have a rollback command ready.
- Test on a Windows VM with a snapshot or after a system restore point if possible. The daily laptop is a fallback, not the preferred test bed.
- Never disable the user's physical adapters or delete the default route.
- Never run privileged tests remotely or unattended.

### 8.2 Network safety

- Do not assume `IP_UNICAST_IF` works with duplicate phone subnets; test it.
- Do not assume WSL2 UDP forwarding works; verify.
- Do not assume DNS/IPv6 are leak-free; capture packets.
- Do not run `nft flush ruleset` on a machine you do not own.
- Do not expose the server's metrics or SSH to the public internet without hardening.

### 8.3 Secrets

- Never commit private keys, PSKs, tokens or real config.
- Never pass secrets on the command line; use files/stdin.
- Never log keys or payloads.
- Use synthetic keys in tests and fixtures.
- Treat crash dumps as secrets.

### 8.4 Claims

- Label results as **simulated**, **local**, **field**, or **target**.
- Do not claim "no leaks" without a capture.
- Do not claim a throughput number that was not measured.
- Do not claim carrier support that was not tested.

---

## 9. Known traps

| Trap | What to do |
|---|---|
| NDIS filter pseudo-interfaces | `GAA_FLAG_INCLUDE_ALL_INTERFACES` exposes filter entries; skip `MIB_IF_ROW2.InterfaceAndOperStatusFlags` bit `0x02` or discovery over-reports adapters. |
| `IP_UNICAST_IF` byte order | IPv4 input is **network byte order**; IPv6 input is **host byte order**. Test both. |
| Probe timeout | External TCP connects can time out transiently (one IPv6 1000 ms timeout was observed and retried successfully); distinguish timeout from validation errors and record failures honestly. |
| Duplicate phone subnets | Bind + `IP_UNICAST_IF`; add host routes; test both phones; document if unsupported. |
| Wintun cleanup | `WintunCloseAdapter` removes a created adapter, but DNS/firewall state may persist. Journal + reconcile. |
| WSL2 UDP | Do not assume `localhost` forwards UDP; use the VM IP or mirrored networking. |
| WSL2 shared uplink | Local tests are not real aggregation. Label them local. |
| DNS leak | Changing Wintun DNS is not enough; test with capture and a local resolver. |
| IPv6 leak | An IPv4-only tunnel can leak IPv6; block or carry, with consent. |
| DPAPI scope | Machine-scope DPAPI is accessible to local admins. Document; use ACLs and disk encryption. |
| Service privilege | LocalSystem is powerful; keep IPC narrow and validate every input. |
| `SIO_UDP_CONNRESET` | Disable it on long-lived UDP sockets. |
| MTU | 1400 inner; 1280 fallback; no inner fragmentation. Test PMTU. |
| Windows Firewall prompts | Do not silently add broad rules; scope and record them. |
| Wintun signature | Verify Authenticode and pinned SHA-256; do not load from a user-writable path. |
| Rust toolchain | `cl.exe` must be available in the Developer PowerShell; a plain PowerShell may not find it. |
| M2 MTU floor | `MIN_INNER_MTU = 576`; MTU below 576 is rejected in handshake/`PATH_HELLO`/`PATH_ACK`. Outer IPv4 MTU 1280 yields effective inner MTU **1202** (IPv6 outer 1280 -> 1182). Do not mix up 1202 with the 1400 default or 1280 configured fallback. |
| M2 handshake rules | `key_id` is only a lookup hint; always verify the authenticated client static key against the allowlist after Noise. `session_id == 0` is rejected; version must be 1; ±120 s timestamp tolerance is inclusive against caller-supplied `now_us`. Fixed-ephemeral helper is test-only. |
| M2 replay/AEAD order | Commit sequence to replay window only after AEAD success; malformed inner data after valid AEAD still consumes the sequence; outer/inner type mismatch is rejected. Failed AEAD never advances window or increments `received`. |
| M2 PONG feedback | Delivery rate sampled only when echoed `rx_bytes` increased (zero delta = no sample); loss is interval delta of `(path_seq, rx_lost)` with cumulative fallback; reset baselines on reconnect. Sampling 0 bps every idle PONG starves recovering paths (ADR-0034). |
| M2 reorder timer | Single gap deadline resets per gap, so hold latency compounds under many gaps: SIM-007 default seed p95 2,123,152 us, peak 4096 packets / 5,734,400 B. Memory is bounded; latency claim is not proven. Tracked future controls cap at 4096 (evict highest). See ADR-0035. |
| M2 simulator labels/accounting | Every result must be labeled **simulated**. Run-wide fields (`protocol_overhead_bytes`, `original_data_datagrams`, `protocol_payload_bytes`, `delivered_*`, per-path `scheduled_*` accumulated via `prior_scheduled`) persist across reconnect; `handshake`/`reorder`/`scheduler`/`client_transport`/`server_transport` reset on reconnect. SIM-009 scheduled totals sum across sessions. |
| M2 NFR caveats | SIM-006 protocol overhead 39,936 ppm vs wire overhead (outer IPv4+UDP) 60,937 ppm at MTU 1202 (>5%; at 1400: 34,482 vs 52,774 ppm). SIM-003 last-PONG-to-Suspect 2,979,222 us (>2 s literal NFR-004) while outage-to-Suspect is exactly 2,000,000 us. SIM-002/SIM-010 ratio >100% is an accounting convention, not a throughput claim. Keep warnings visible (ADR-0036). |
| M2 key handling | Partial zeroization (ADR-0040): `PrivateKey`/`Psk`/`StaticKeypair`/config fields wipe on drop via `zeroize` 1.9.2 and temporary keygen/PSK copies are wiped; `snow 0.10.3` internal `HandshakeState`/`TransportState` state is opaque with no Drop/zeroize API and remains in memory. No mlock/crash-dump protection or DPAPI/Linux secret storage. Do not claim production-hardened crypto or full secret wiping. |
| Cargo benchmark invocation | Use `cargo bench -p multilink-proto --bench proto_bench -- ...`; running `cargo bench -p multilink-proto -- --sample-size ...` passes args to lib unit tests and exits 101. Reruns on this 2-core laptop vary under CPU contention; canonical baseline is in `TEST_STRATEGY.md` §0.1. |
| M2/M3 dependency/license changes | Any dependency change requires `Cargo.lock`, `THIRD_PARTY_NOTICES.md` and `scripts/check-licenses.ps1` update. Script inventories target-selected `x86_64-pc-windows-msvc` normal/build/dev graph (**96 resolved / 91 third-party**; M2 baseline 87/83; `multilink-engine` is a workspace package); allowlist includes BSD-2-Clause/BSD-3-Clause. Dev profile optimizes dependencies (`opt-level = 2`), not workspace crates; cold build ~2 min. |
| M3 engine/UDP slice | `multilink-engine` core (`ClientEngine`/`ServerEngine`/`SessionCore`) is I/O-free; `UdpClient`/`UdpServer` use nonblocking `std::net::UdpSocket`. Real UDP loopback tests bind only `127.0.0.1:0` and use virtual timestamps; they are **local loopback**, not WSL2/TUN/field evidence. Redundant copies send one ciphertext/seq across paths and rely on replay-window deduplication. No interface binding/TUN/Wintun/Tokio/JSON logs yet. See ADR-0041. |
| CLI test temp dir | `crates/multilink-cli/tests/cli.rs` writes temp configs under Cargo's `CARGO_TARGET_TMPDIR` (git-ignored `target/tmp`), not `%TEMP%`; this avoids permission failures in restricted local sandboxes and keeps plain `cargo test --workspace` working. |
| M2 property tests | Defaults are fixed seed `0x4D756C74694C696E`, 64 cases, bounded inputs and `failure_persistence = None`; `PROPTEST_CASES`/`PROPTEST_RNG_SEED` override them. `PROP-SCHED-001` is restricted to Balanced/Throughput with static Ready paths (other policies prefer subsets/cap copies); do not weaken it to claim failover/latency behavior. Property tests are sampled, not fuzzing; fuzz smoke is still missing. |
| CI dependency policy | `cargo-deny` runs in hosted CI (green on `def2ad7`); it is not installed locally. `deny.toml` keeps `wildcards = "deny"`, so workspace path deps must keep `version` alongside `path` in root `Cargo.toml`. `serde_json` must stay ≥1.0.157 (RUSTSEC-2026-0649/0650/0659). Repo is currently private; review privacy before making it public. |

---

## 10. How to update the project state

After each work session:

1. Update [PROJECT_STATE.md](PROJECT_STATE.md) with what changed, commands run, and what is still unverified.
2. Update [DECISIONS.md](DECISIONS.md) if a decision changed.
3. Update [docs/PROTOCOL.md](docs/PROTOCOL.md) if the wire format changed.
4. Update [MILESTONES.md](MILESTONES.md) checkboxes and evidence links.
5. Do not mark a milestone complete without evidence.

---

## 11. Approval checklist

Before asking the user for approval, prepare:

- [ ] What will change (exact commands/API calls).
- [ ] Why it is needed.
- [ ] What could go wrong.
- [ ] How to roll back.
- [ ] What evidence will be collected.
- [ ] Whether a reboot is required.
- [ ] Whether the change is reversible without a reinstall.

G0 was approved on 2026-11-24. Recorded confirmations:

- [x] The architecture direction (custom UDP multipath + Wintun + Linux TUN/NAT).
- [x] The license: MIT OR Apache-2.0; Wintun prebuilt terms.
- [x] CLI-first, service at M4, UI at M6.
- [x] The milestone plan and estimates.
- [x] G2 read-only discovery completed 2026-11-24; no system changes.
- [x] G1 toolchain install approved and completed/verified 2026-11-27 (exact plan in §6.1).
- [ ] M1 review/closure (non-hardware implementation locally verified and committed 2026-12-22; formal closure pending two-phone characterization; see §7).
- [ ] M2 review/closure (protocol core + simulator + property tests + partial zeroization locally verified 2026-12-29; hosted CI green 2026-12-29; fuzz smoke/Linux/full-zeroization pass pending; see §7).
- [ ] IPv6 policy: proposed IPv4-first with IPv6 blocked at v1; confirm at M4.
- [ ] Any changes to the remaining open decisions.

The remaining open decisions are listed in [DECISIONS.md](DECISIONS.md). G0 does not approve G3/G4/G5 or any privileged operation.

---

## 12. Security contact

Placeholder: `security@example.invalid` — **must be replaced before any public release**. See [SECURITY.md](SECURITY.md).

---

## 13. Document map

| Need | Document |
|---|---|
| What/why | [PROJECT_VISION.md](PROJECT_VISION.md) |
| Requirements | [REQUIREMENTS.md](REQUIREMENTS.md) |
| Architecture | [ARCHITECTURE.md](ARCHITECTURE.md) |
| Protocol | [docs/PROTOCOL.md](docs/PROTOCOL.md) |
| Research | [NETWORKING_RESEARCH.md](NETWORKING_RESEARCH.md) |
| Stack/licenses | [TECH_STACK.md](TECH_STACK.md) |
| Threats | [THREAT_MODEL.md](THREAT_MODEL.md) |
| Security policy | [SECURITY.md](SECURITY.md) |
| Tasks/estimates | [IMPLEMENTATION_PLAN.md](IMPLEMENTATION_PLAN.md) |
| Milestones | [MILESTONES.md](MILESTONES.md) |
| Tests | [TEST_STRATEGY.md](TEST_STRATEGY.md) |
| Decisions | [DECISIONS.md](DECISIONS.md) |
| Environment | [PROJECT_STATE.md](PROJECT_STATE.md) |
| Resume | This document |

---

## 14. Bottom line

Where things stand:

- The architecture is documented and feasible.
- G0 is approved, G2 is complete, and G1 is complete/verified.
- The read-only M1 discovery/doctor/probe implementation is committed on `main` after `bcc910a` and passes 46 tests, including PnP evidence, read-only config/CLI manual overrides, CI/license tooling and live Wi-Fi probes for both families (with one transient external IPv6 timeout recorded). Latest live discovery reported 24 adapters, 56 routes and PnP evidence on 16 adapters.
- M1 remains **open for formal closure** only because two phones have not been characterized (the implementation/CI/license gaps are closed in code/tooling; hosted GitHub Actions CI passes on `def2ad7`, though `cargo-deny` is not installed locally).
- M2 protocol core (`multilink-proto`), deterministic simulator (`multilink-sim`), property tests and partial secret zeroization are implemented and locally verified (2026-12-29) on branch `agent/opencode-core`: 80 proto unit + 15 proto property + 2 config property + 18 sim + 16 engine + 1 Noise vector tests (**178 workspace total**), 12/12 **simulated** scenarios and 92/92 checks for default seed and seeds 1–12, 12 Criterion benchmarks, license/notices at 96 resolved packages / 91 third-party, docs/ADRs updated (ADR-0033–0043). **M2 is not formally complete:** fuzz smoke and full `snow` internal-state zeroization/secret storage are missing, tests have not run on Linux/WSL2, and full independent MultiLink wrapper/wire interop remains open (Noise cipher-suite vector verified per ADR-0043); NFR-003/NFR-004/reorder/redundant decisions are resolved in ADR-0042. Hosted CI (Windows fmt/clippy/test + license script/`cargo-deny`) is green on `def2ad7` (run `52515115405`); branch changes after that are local until pushed. Repository: private `https://github.com/Twinion16/MultiLink`.
- M3 first slice (`multilink-engine` portable session engine + nonblocking real UDP wrappers) is implemented and locally verified with 16 tests including real `127.0.0.1` UDP loopback handshake/multi-path/data/heartbeat/disconnect. **Local loopback only:** no Linux TUN/NAT server, interface-bound sockets, Wintun, async runtime, JSON logs or independent-path/field tests yet; WSL2/Kali and nightly/cargo-fuzz plans await approval in `docs/APPROVAL_PLANS.md`.
- Nothing has been installed or changed on the local network/system side since the approved G1 toolchain install; no Wintun adapter, routes, DNS, firewall or service changes; M3 loopback tests used only ephemeral `127.0.0.1` sockets. External action: private GitHub repo created and pushed (user-authorized).
- The risky parts remain identified: Windows per-path binding, duplicate tether subnets, DNS/IPv6 leaks, reordering hold behavior, path-feedback correctness and crash-safe rollback.

Next action (2026-12-30): decide ADR-0044, ADR-0046 and ADR-0048. ADR-0045 is accepted, but must be implemented before any public server. Earlier plan: obtain approval for environment plans (`docs/APPROVAL_PLANS.md`), then continue M3 vertical slices (Linux TUN/nftables server, client/platform socket binding, config/secret loading, JSON metrics/logging) and close/waive M2 fuzz-smoke/full-zeroization/Linux gaps. Execute the pending two-phone plan when phones are available to record/close the M1 field gap. Do not start privileged M4 work before M3 works and G3 is approved.
