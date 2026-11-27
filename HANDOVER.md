# HANDOVER — MultiLink

**Status:** M1 in progress — G0 approved; G2 complete; G1 complete
**Last updated:** 2026-11-27
**Audience:** The next engineer or AI agent resuming this project.

This document tells you where the project is, what is safe to do, what requires approval, and how to reproduce the environment. **No implementation code exists yet.** No privileged system changes have been made.

---

## 1. Current state in one paragraph

Milestone 0 is approved (G0). **G2 read-only discovery is complete (2026-11-24)** and **G1 toolchain installation is complete and verified (2026-11-27)**. M1 (Windows network discovery CLI) is in progress. The design remains a Windows userspace multipath UDP tunnel using Wintun, Noise `IKpsk2`, per-path interface binding, and a Linux TUN/NAT aggregation server. G1 installed only the approved toolchain; no Wintun, network configuration, routes, DNS, firewall, proxy, or service changes were made.

---

## 2. Read order

1. [README.md](README.md) — overview and status.
2. [PROJECT_STATE.md](PROJECT_STATE.md) — verified environment and what is not verified.
3. [DECISIONS.md](DECISIONS.md) — accepted/proposed/rejected decisions.
4. [ARCHITECTURE.md](ARCHITECTURE.md) — components, data flow, Windows integration.
5. [docs/PROTOCOL.md](docs/PROTOCOL.md) — wire format, handshake, replay/reorder.
6. [REQUIREMENTS.md](REQUIREMENTS.md) — FR/NFR IDs and acceptance criteria.
7. [IMPLEMENTATION_PLAN.md](IMPLEMENTATION_PLAN.md) — tasks, estimates, gates.
8. [MILESTONES.md](MILESTONES.md) — exit criteria and release gates.
9. [TEST_STRATEGY.md](TEST_STRATEGY.md) — how evidence is produced.
10. [THREAT_MODEL.md](THREAT_MODEL.md) and [SECURITY.md](SECURITY.md) — threats and controls.
11. [TECH_STACK.md](TECH_STACK.md) and [NETWORKING_RESEARCH.md](NETWORKING_RESEARCH.md) — technologies and sources.

If you only read one file before touching the machine, read `PROJECT_STATE.md` and this one.

---

## 3. What is done

- Environment inspection (OS, tools, network, WSL2, Wintun artifact).
- **G2 read-only discovery (2026-11-24):** adapters, IPv4/IPv6 addresses, routes, DNS, firewall/proxy state, listeners and limited reachability. No changes; evidence in [PROJECT_STATE.md](PROJECT_STATE.md) §4 and §9.1.
- **G1 toolchain plan prepared (not executed):** exact components, measured Rust download sizes, administrator/reboot requirements and rollback in §6.1–6.2.
- Research on Wintun, WireGuard, MPTCP, MP-QUIC, Plexo, OpenMPTCProuter, ZeroTier, glorytun/mud, MLVPN, Windows socket binding, Android tethering.
- Architecture, protocol draft, requirements, threat model, security policy, tech stack, test strategy, milestones, implementation plan, decisions.
- Wintun 0.14.1 DLL downloaded to a temp folder, hash and signature verified.
- WSL2 Kali TUN capability verified.

## 4. What is not done

- M1 first pass implemented: Cargo workspace, `multilink discover --json`, `multilink doctor`, tests, docs. Remaining: Win32 GetAdaptersAddresses/GetIfEntry2 implementation, per-interface bind probes, phone characterization.
- No Wintun adapter created.
- No routes, DNS, firewall, proxy, or drivers changed.
- No server deployed, no VPS, no phones connected.
- No installer or release.
- No performance measurement on real internet paths.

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

## 6. Environment setup (not executed)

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

### 6.3 Initialize the repository (local, non-destructive)

The workspace is not a git repository. When work resumes (after G1 approval):

```powershell
git init -b main
```

Create a `.gitignore` that excludes at least:

```text
/target/
**/*.rs.bk
*.pdb
*.log
.env
/secrets/
/tests/field/**/captures/*.pcap
```

Do not commit keys, PSKs, config with real endpoints, or packet captures with personal data.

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

## 7. First tasks after G1 approval

Follow [IMPLEMENTATION_PLAN.md](IMPLEMENTATION_PLAN.md), M1:

1. **M1-T1:** Cargo workspace, `rust-toolchain.toml`, CI skeleton, `cargo-deny`.
2. **M1-T2:** Adapter enumeration with `GetAdaptersAddresses` + `GetIfEntry2`.
3. **M1-T3:** Route/DNS enumeration and default-route analysis.
4. **M1-T4:** Classification with evidence plus per-interface probes.
5. **M1-T5:** `discover --json`, human output, `doctor`.
6. **M1-T6:** Tests, fixtures, docs, phone characterization.

Do not start M4 (Wintun/routes/DNS) before M3 is working and G3 is approved.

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
| `IP_UNICAST_IF` byte order | IPv4 input is **network byte order**; IPv6 input is **host byte order**. Test both. |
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
- [ ] G1 toolchain install approved (exact plan in §6.1).
- [ ] IPv6 policy: proposed IPv4-first with IPv6 blocked at v1; confirm at M4.
- [ ] Any changes to the remaining open decisions.

The remaining open decisions are listed in [DECISIONS.md](DECISIONS.md). G0 does not approve G1 or any privileged operation.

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

The project is at a clean decision point:

- The architecture is feasible and documented.
- The risky parts are identified: Windows per-path binding, duplicate tether subnets, DNS/IPv6 leaks, reordering, and crash-safe rollback.
- G2 confirmed IPv6 is active, so the IPv6 leak risk is real and must be tested at M4.
- Nothing has been installed or changed.
- G0 is approved and G2 is complete. The next action is **G1 approval**, not code.

Do not start implementation until the user approves G1.
