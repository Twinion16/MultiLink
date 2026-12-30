# PROJECT_STATE — MultiLink

> **Update 2026-12-30:** all backend and desktop pull requests, including the fixes from the independent review, are merged into `main`. [PROGRESS.md](PROGRESS.md) has the current status, the fixed bugs and the known limits. Older branch names, commits and test counts below are history.
>
> **M3 Linux server (2026-12-30):** built and tested in WSL2 (**local**, [docs/M3_LOCAL_TEST_REPORT.md](docs/M3_LOCAL_TEST_REPORT.md)). Plan A was carried out with a new Debian 13 distro, `multilink-dev`, stored in `E:\WSL\multilink-dev`, because this machine had only the `docker-desktop` distro and no Kali. Installed inside it: `build-essential pkg-config libssl-dev nftables iproute2 tcpdump iperf3 curl git ca-certificates iputils-ping` and Rust 1.100.0. Docker stays the default distro. No Windows network setting changed. `wsl --unregister multilink-dev` removes everything.

**Status:** **G0 approved**; **G2 complete**; **G1 complete**; M1 non-hardware implementation complete and locally verified (two-phone field characterization pending); M2 protocol core, deterministic simulation and property tests implemented and locally verified; partial secret zeroization added (our secret types wipe; `snow 0.10.3` internal state does not); **M3 first portable engine + real UDP loopback slice implemented and locally verified**; hosted GitHub Actions CI green on `def2ad7` and draft PR #1 (`52a10ed`, run `52535872854`); review gaps: fuzz smoke/Linux/full zeroization, environment approval plans pending
**Last updated:** 2026-12-29
**Snapshot type:** read-only inspection and non-privileged M1/M2 verification plus private GitHub remote/CI; no local network/system configuration changes
**Purpose:** Record what is actually verified on this machine, what is only documented, and what remains unknown. If this file disagrees with another document, this file wins for environment facts.

---

## 0. Evidence labels

| Label | Meaning |
|---|---|
| **[V]** | Verified on this machine (during M0/M1/M2 as noted below), with the command or observation recorded below. |
| **[D]** | Documented design decision or external fact with a source; not verified on this machine. |
| **[U]** | Unverified. Must not be presented as working. |

No keys, PSKs, tokens, SSIDs, MAC addresses, packet captures or credentials are recorded in this file.

---

## 1. Bottom line

- Milestone 0 research and architecture are **approved at G0 (2026-11-24)**, including the MIT OR Apache-2.0 license choice. **G2 read-only discovery is complete (2026-11-24). G1 toolchain installation is complete (2026-11-27) and verified. M1 non-hardware implementation is complete and locally verified (2026-12-22); formal M1 closure is pending two-phone USB-tether characterization.** **M2 protocol core, deterministic simulation and property tests are implemented and locally verified (2026-12-26)**; partial secret zeroization was added on 2026-12-29 (ADR-0040: our own `PrivateKey`/`Psk`/config types wipe on drop; `snow 0.10.3` internal state is not wiped). M2 review gaps remain (fuzz smoke, full secret wiping, Linux/WSL2 run). GitHub Actions CI is green on `def2ad7` (2026-12-29), including `cargo-deny`. **[V]**
- **G1 installed (authorized):** VS Build Tools 2022 17.14.45, MSVC 14.44.35207 (cl 19.44.35230), Windows SDK 10.0.26100.0, Rustup 1.29.3, Rust 1.100.0 (x86_64-pc-windows-msvc), cargo 1.100.0, rustfmt 1.11.0-stable, clippy 0.1.100. Smoke test passed. **[V]**
- **No network/system-boundary changes were made.** No Wintun adapter, route, DNS, firewall, driver, service, proxy, or Wi-Fi/Ethernet configuration change during M0, G1, M1 or M2 verification. G1 installed only the approved toolchain; M1/M2 ran read-only or local CPU-only tests/simulation as a standard user. **[V]**
- **Repository and licenses:** Git repository initialized 2026-11-27; `.gitignore`, `LICENSE-MIT` and `LICENSE-APACHE` committed in initial commit `bcc910a`. License: **MIT OR Apache-2.0**; copyright holder recorded as **MultiLink contributors (provisional)** in both LICENSE files and workspace metadata. Confirm the final legal holder/name before public release. `.github/workflows/ci.yml`, `deny.toml`, `THIRD_PARTY_NOTICES.md` and `scripts/check-licenses.ps1` were added with M1 (then 31 resolved packages, 29 third-party) and updated with M2 and the property-test follow-up: **94 resolved packages, 90 third-party** (M2 baseline commit was 87 resolved / 83 third-party), all allowlisted and inventoried in `THIRD_PARTY_NOTICES.md`. **[V]**
- **M1 implementation complete and locally verified (2026-12-22):** native Win32 discovery (`GetAdaptersAddresses`, `GetIfEntry2`, `GetIpForwardTable2`), evidence-bearing classification with PnP bus/service/parent evidence (`pnp_bus`, `pnp_service`, `pnp_parent_chain`), read-only JSON config plus repeatable CLI `--override` manual overrides, `doctor`, and interface-bound IPv4/IPv6 TCP probes (`IP_UNICAST_IF`/`IPV6_UNICAST_IF`). `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` and `pwsh -NoProfile -File scripts/check-licenses.ps1` all exit `0`; **46 M1 tests pass**. Latest live discovery (16:07Z) found 24 adapters (9 up, 15 down), 56 routes (29 IPv4/27 IPv6), 2 default routes, 0 warnings, and PnP evidence on 16 adapters; Wi-Fi probes succeeded 2/2 for both families at 3000 ms. Changes are committed on `main` after `bcc910a`. **[V]**
- **M2 protocol core and simulation complete locally (2026-12-26, baseline commit `1e599b0`):** `multilink-proto` (wire codec, `snow` `IKpsk2` handshake wrapper, 1024-bit replay window, session transport, bounded reorder buffer, WDRR scheduler; **79 unit tests**) and `multilink-sim` (deterministic virtual-clock simulator with 12 scenarios; **18 tests**). At that commit workspace **143 tests passed**; fmt, strict clippy, tests and license script exited `0`, with **87 resolved / 83 third-party** packages. Simulator: **12/12 scenarios, 92/92 checks** for default seed `0x4D756C74694C696E` (`5581486560434219374`) and seeds `1..=12`; all results **simulated** (`simulated=true`), never internet measurements. 12 Criterion benchmarks recorded (baseline in `TEST_STRATEGY.md` §0.1). Committed on `main` after M1. Simulator caveats retained as warnings: NFR-003 wire overhead >5% when outer IPv4+UDP headers are counted, NFR-004 last-PONG-to-Suspect 2,979,222 us (outage-to-Suspect exactly 2,000,000 us), SIM-007 reorder hold p95 ~2.12 s. **[V]** (simulated results only) / **[D]**
- **M2 property-test follow-up (2026-12-26):** dev-only `proptest` 1.12.0; **17 property tests** added (15 in `crates/multilink-proto/tests/property.rs`, 2 in `crates/multilink-core/tests/config_property.rs`) covering all eight `TEST_STRATEGY.md` §5 IDs. Workspace **160 tests pass** (46 M1 + 2 config property + 79 proto unit + 15 proto property + 18 sim); fmt, strict clippy, tests, license script and simulator `run-all` all exit `0`; license inventory **94 resolved packages, 90 third-party**. Defaults fixed to seed `0x4D756C74694C696E`, 64 cases, bounded inputs, `failure_persistence = None`; `PROPTEST_CASES`/`PROPTEST_RNG_SEED` env override verified. Committed on `main` after `1e599b0`; see §9.4.1 and ADR-0038. **Still not verified/pending:** fuzz targets and smoke run, key zeroization on drop, Linux/WSL2 compilation/tests, and any real UDP/TUN/client/server integration (CI now covers fmt/clippy/tests/license/cargo-deny). **[V]**
- **M2 partial-zeroization follow-up (2026-12-29):** added runtime `zeroize` 1.9.2 (`default-features = false`) to `multilink-proto`; `PrivateKey` and `Psk` implement `Zeroize` + `Drop` + `ZeroizeOnDrop`, and `StaticKeypair`/`InitiatorConfig`/`ResponderConfig` implement `Zeroize` + `ZeroizeOnDrop`; temporary keygen/PSK buffers are wiped. New unit test verifies byte clearing and marker traits. Workspace **161 tests pass** (46 M1 + 2 config property + 80 proto unit + 15 proto property + 18 sim); fmt, strict clippy, tests and license script exit `0`; inventory **95 resolved / 91 third-party**. **Limit:** `snow 0.10.3` internal handshake/transport state is opaque with no Drop/zeroize API and remains in memory; no mlock/DPAPI/Linux secret storage yet. Also changed `crates/multilink-cli/tests/cli.rs` temp config helper to `CARGO_TARGET_TMPDIR` (under git-ignored `target/`) so tests work in restricted local sandboxes. See §9.4.3 and ADR-0040. **[V]**
- **M3 first slice — portable session engine + real UDP loopback (2026-12-29, branch `agent/opencode-core`):** new workspace crate `multilink-engine` implements portable client/server session state machines (handshake orchestration, scheduler/reorder integration, `PATH_HELLO`/`PATH_ACK`, heartbeat PING/PONG feedback, health, reconnect, limits/rate-limiting, redundant same-seq copies, events/metrics) plus nonblocking `std::net::UdpSocket` wrappers (`UdpClient`/`UdpServer`). **Real UDP loopback tests** (kernel loopback, virtual timestamps, no wall-clock sleeps) verify handshake, two independently bound client sockets observed by server, encrypted data both ways, heartbeat exchange and disconnect. Workspace **178 tests pass** (46 M1 + 2 config property + 80 proto unit + 15 proto property + 18 sim + **16 engine** + 1 independent Noise vector: 3 engine unit + 11 engine + 2 UDP loopback; see §9.5/§9.5.1); fmt, strict clippy, tests, license script (**96 resolved / 91 third-party**; added workspace package, third-party unchanged) and simulator `run-all` exit `0`. **Local loopback only:** no WSL2/Linux TUN/NAT server, no Windows Wintun/routes/DNS, no platform interface-bound sockets, no Tokio/async runtime, no persistent config/JSON logs yet. **Environment approval plans prepared but not executed:** `docs/APPROVAL_PLANS.md` (WSL2 Kali toolchain/networking setup Plan A; Rust nightly + cargo-fuzz Plan B). See §9.5, ADR-0041/0042. **[V]**
- **GitHub remote and CI (2026-12-29):** private repository created at https://github.com/Twinion16/MultiLink (`main` tracks `origin/main`; private at first; public since the decision of 2026-12-30). First push `a1fd001` ran CI run `52513654709`: Windows fmt/clippy/test passed, dependency-policy job failed on `serde_json` 1.0.154 advisories (RUSTSEC-2026-0649/0650/0659), yanked `serde` 1.0.229 and cargo-deny wildcard-path errors. Fixed in `def2ad7` by updating `serde_json` to 1.0.157 / `serde` to 1.0.230 and adding `version = "0.1.0"` to workspace path deps; CI run `52515115405` on `def2ad7` passed both jobs (Windows fmt/clippy/test; license script + `cargo-deny`). `cargo-deny` is not installed locally; its check is verified through CI only. See §9.4.2 and ADR-0039. **[V]**
- The only active internet path observed during M0/G2, M1 and M2 was Wi-Fi. Both IPv4 and IPv6 were reachable. No phone tethering was available during inspection; two-phone characterization is **pending** (plan: [docs/M1_PHONE_TEST_PLAN.md](docs/M1_PHONE_TEST_PLAN.md)). **[V]**
- **IPv6 is active and reachable (G2/M1).** An IPv4-only tunnel would leave IPv6 traffic outside the tunnel unless it is explicitly blocked. This confirms a real leak risk; it is not yet a tested tunnel behavior. **[V]**
- **Remaining M1 gap:** two-phone USB-tether characterization is pending. PnP evidence, read-only config/CLI overrides, CI/license tooling and config/error handling are implemented and locally tested; GitHub Actions CI now runs on push and passes on `def2ad7`, while `cargo-deny` is still not installed locally. Do not claim real USB-tether behavior, internet aggregation, a working tunnel, server, Wintun adapter or service yet. **[V]**
- **Remaining M2 gaps:** fuzz targets/smoke run are not implemented (M2 exit criterion on fuzz smoke unmet; Plan B in `docs/APPROVAL_PLANS.md` prepared, awaiting approval); secret handling is only **partially** zeroized (our `PrivateKey`/`Psk`/config types wipe on drop via `zeroize`, ADR-0040, but `snow 0.10.3` internal `HandshakeState`/`TransportState` secrets remain in memory and there is no mlock/DPAPI/Linux secret storage); no real client/server feedback loop on independent paths; M2/M3 tests have not run on Linux/WSL2 (Plan A prepared, awaiting approval). **M3 progress:** portable engine + real UDP loopback slice implemented/tested locally (§9.5); Linux TUN/NAT server, Windows Wintun/interface binding, persistent config/JSON metrics and independent-path field tests remain. Property tests are implemented and locally passing (17 tests; §9.4.1), and GitHub Actions CI (including `cargo-deny`) passes on `def2ad7` (§9.4.2). See §9.4–§9.5 and §10.5–§10.6. **[V]**

---

## 2. Machine and operating system

| Item | Value | Evidence |
|---|---|---|
| Manufacturer / model | LENOVO 20K6000NUS | [V] `Win32_ComputerSystem` |
| OS | Microsoft Windows 11 Pro | [V] `Win32_OperatingSystem` |
| Version | 10.0.26200 | [V] |
| Build / UBR | 26200 / 9974 | [V] `Win32_OperatingSystem`, registry `UBR` |
| Architecture | 64-bit | [V] |
| CPU | Intel Core i7-6600U @ 2.60 GHz | [V] `Win32_Processor` |
| Cores / threads | 2 physical / 4 logical | [V] |
| RAM | 7.8 GB usable | [V] `Win32_ComputerSystem.TotalPhysicalMemory` |
| Time zone | India Standard Time (UTC+05:30) | [V] `Get-TimeZone` |
| Current user privilege | Standard user; **not administrator** | [V] `WindowsPrincipal.IsInRole(Administrator)` |

**Note:** the CPU is a 2015-era dual-core part and the machine has 8 GB of RAM. It is adequate for development and protocol testing, but builds, WSL2, Docker and a Windows VM should not be expected to run comfortably at the same time. This is a development constraint, not a product requirement.

---

## 3. Storage

| Item | Value | Evidence |
|---|---|---|
| System volume | `C:` NTFS, 234.6 GB total | [V] `Get-Volume`, `Win32_LogicalDisk` |
| Free space before G1 | 73.9 GB (≈31%) | [V] pre-G1 snapshot |
| Free space after G1 (2026-11-27) | 64.8 GB | [V] `Get-Volume` post-install |
| Current free space (2026-12-22 21:44 IST) | **43.6 GiB** (~46.8 GB decimal) of 234.5 GiB | [V] `Get-PSDrive C` |
| Current free space (2026-12-26) | **40.5 GiB** (43,510,640,640 bytes) of 234.5 GiB; used 208,234,627,072 bytes | [V] `Get-PSDrive C` |
| Health | Healthy | [V] `Get-Volume` |

G1 consumed roughly ~9.1 GB from the pre-G1 baseline. By 2026-12-22 21:44 IST, C: had 43.6 GiB free (`Get-PSDrive C`), reflecting toolchain, dependency/build and workspace use. By 2026-12-26, C: had 40.5 GiB free (43,510,640,640 bytes) after M2 dependency/build/benchmark artifacts. Packet captures and VM snapshots must be kept out of the repository and cleaned up.

---

## 4. Network snapshot

Captured 2026-11-24 16:27 IST; refreshed by G2 at 16:59–17:00 IST. Addresses are DHCP and may change. MAC addresses, SSIDs and full IPv6 global addresses are deliberately omitted.

| Adapter | ifIndex | Status | IPv4 | Gateway | DNS | Notes |
|---|---:|---|---|---|---|---|
| Wi-Fi (Intel Dual Band Wireless-AC 8260) | 9 | Up, 780 Mbps | `192.168.29.130/24` | `192.168.29.1` | `1.1.1.1`, `1.0.0.1` | Only active internet path; IPv4 metric 35; 2 global IPv6 addresses |
| Ethernet (Intel I219-LM) | 12 | Disconnected, 0 bps | `169.254.179.231/16` (APIPA) | — | `8.8.8.8`, `4.2.2.2` (configured, inactive) | Cable not connected |
| Bluetooth PAN | 8 | Disconnected | `169.254.130.227/16` (APIPA) | — | — | Inactive |
| vEthernet (WSL (Hyper-V firewall)) | 52 | Up, 10 Gbps | `172.21.80.1/20` | — | — | WSL2 virtual switch |
| vEthernet (Default Switch) | 24 | Up, 10 Gbps | `172.30.192.1/20` | — | — | Hyper-V default switch |
| Local Area Connection* 1 / * 2 | — | Inactive | `169.254.x.x/16` (APIPA) | — | — | Virtual adapters; purpose not verified |

**Default route:** `0.0.0.0/0` via `192.168.29.1` on Wi-Fi only, route metric 0, interface metric 35. **[V]**

**IPv6 state (verified 16:59 IST):**

- Wi-Fi has **two global IPv6 addresses** in an ISP-assigned `/64`, plus one link-local address. The global addresses are deliberately not recorded here. **[V]**
- The IPv6 default route `::/0` goes via an on-link link-local gateway on Wi-Fi, route metric 16, interface metric 35. **[V]**
- The Wi-Fi resolver list contains an on-link IPv6 DNS server in the same `/64` (duplicated entry). **[V]**
- No other adapter showed a global IPv6 address or IPv6 default route in the G2 output; they carry link-local IPv6 only. **[V]**
- IPv6 reachability: `ping -6 2606:4700:4700::1111` succeeded 2/2, average 31 ms; `curl -6 -I https://example.com` returned `200 OK`; AAAA resolution succeeded. **[V]**
- **Leak implication:** an IPv4-only tunnel would leave this IPv6 path outside the tunnel unless it is explicitly blocked. The proposed v1 policy is IPv4-first with IPv6 blocked; this must be tested with a capture at M4/G3. **[V]/[D]**

**IPv4 and DNS reachability (verified 16:59–17:00 IST):**

- Gateway `192.168.29.1`: 4/4, average 3 ms. `1.1.1.1`: 4/4, average 30 ms. `8.8.8.8`: 4/4, average 29 ms. `1.0.0.1`: 2/2, average 29 ms. **[V]**
- TCP 443 to `1.1.1.1` succeeded; `curl -4 -I https://example.com` returned `200 OK`. **[V]**
- A and AAAA resolution succeeded through the current resolvers and through `1.1.1.1`, `1.0.0.1`, `8.8.8.8` and the on-link IPv6 resolver. **[V]**
- `Test-NetConnection 1.1.1.1` reported `PingSucceeded: False` while direct `ping` succeeded and `TcpTestSucceeded: True`. Treat the ICMP field as a tool inconsistency; the direct probe is authoritative. **[V]**

**Security posture (read-only):**

- Wi-Fi network profile is **Public**; IPv4 and IPv6 connectivity both report **Internet**. **[V]**
- Windows Firewall is enabled on Domain, Private and Public profiles; default inbound and outbound actions are `NotConfigured`. **[V]**
- No user proxy is configured (`ProxyEnable 0`); WinHTTP is direct. **[V]**
- No UDP or TCP listener exists on port `51820`. **[V]**
- No Wintun, MultiLink, VPN, RNDIS or USB-tether adapter is present; no `10.77.0.0/24` route and no `10.77.0.2` address exists. **[V]**

**Observations:**

- No Wintun or MultiLink adapter is present. **[V]**
- No USB tethering adapter is present; both phones were disconnected during inspection. **[V]**
- No USB Ethernet adapter is present. **[V]**
- The Ethernet adapter has public DNS servers configured even while disconnected; they are not in use. This is user configuration and was not changed. **[V]**
- WSL2 and Hyper-V virtual adapters are present but carry no default route. **[V]**

**M1 native discovery verification (2026-12-22, read-only, standard user):**

- Native discovery (`discover --json`, 2026-12-22T16:07:33.213Z, exit `0`) returned **24 real adapters** (9 `up`, 15 `down`) after excluding NDIS filter pseudo-interfaces via `FilterInterface` (`0x02`), with 0 warnings. Adapter classes: `bluetooth=1`, `ethernet=2`, `loopback=1`, `tunnel=7`, `virtual=12`, `wifi=1`. **16 adapters** carried all three PnP evidence kinds (`pnp_bus`, `pnp_service`, `pnp_parent_chain`). **[V]**
- Routes: **56** total (29 IPv4, 27 IPv6), 2 default routes. Default routes: IPv4 via Wi-Fi ifIndex **10**, route metric **0**, interface metric **35**; IPv6 via Wi-Fi ifIndex **10**, route metric **16**, interface metric **35**. **[V]**
- Wi-Fi at this snapshot: alias `WiFi`, ifIndex **10**, IPv6 ifIndex **10**, LUID `0x0047008000000000`, status up, class `wifi`, confidence `high`; PnP evidence `pnp_bus=PCI`, `pnp_service=Netwtw06`, `pnp_parent_chain=PCI > ACPI > ACPI_HAL > ROOT > HTREE`. No MAC/address values are repeated here. **[V]**
- Probe (`--interface WiFi --timeout-ms 3000 --json`, 2026-12-22T16:07:35.027Z, exit `0`): **2/2 succeeded**; IPv4 `25281 us`, IPv6 `28380 us`. **[V]**
- Manual override check (`discover --override WiFi=tunnel --json`, 2026-12-22T16:07:35.470Z, exit `0`): Wi-Fi reported class `tunnel`, confidence `manual`, evidence `selector 'WiFi' -> tunnel`, warnings=1 (active tunnel adapter). In-memory only; no config file written. **[V]**
- `doctor` (2026-12-22T16:07:34.541Z, exit `0`): `ok=true`, 13 checks, 0 failed; warnings for `tunnel_adapters` (tunnel-class adapters present) and `usb_tether` (0 detected). Warnings do not make `doctor` fail. **[V]**
- Safety recheck: standard user; no MultiLink/Wintun adapter; no `10.77.0.0/24` route or `10.77.0.2` address; no TCP/UDP 51820 listener; user proxy off; WinHTTP direct; Windows Firewall profiles unchanged; Wi-Fi profile Public with IPv4 and IPv6 Internet connectivity. Raw JSON stayed under `%TEMP%` and was deleted. **[V]**
- An earlier 15:37Z run recorded 22 adapters/48 routes and one transient IPv6 1000 ms probe timeout; the timeout was retried successfully and is documented in §9.3. The 16:07Z snapshot above is authoritative for current counts. **[V]**

**Privacy note:** this section records local network details for engineering purposes. Review it before publishing the repository; do not add MAC addresses, SSIDs, public IPs, or provider account details.

---

## 5. Toolchain

### 5.1 Installed by G1 (2026-11-27, verified)

| Tool | Actual installed | Evidence |
|---|---|---|
| Visual Studio Build Tools 2022 | **17.14.45+37906.3** (instance `5dcd68ca`, `isRebootRequired: false`) | [V] `vswhere -products * -format json` |
| MSVC toolset | **14.44.35207** (dir) | [V] `VC\Tools\MSVC` |
| `cl` (MSVC compiler) | **19.44.35230** for x64 | [V] `VsDevCmd.bat -arch=amd64 && cl` |
| Windows SDK | **10.0.26100.0** (`ProductVersion 10.0.26100`) | [V] `HKLM\...\Windows Kits\Installed Roots`, Include dir |
| Rustup | **1.29.3 (edbc831ce 2026-11-02)** | [V] `rustup --version` |
| `rustc` | **1.100.0 (0ef1bc386 2026-11-09)**, host `x86_64-pc-windows-msvc`, LLVM 23.1.5 | [V] `rustc -Vv` |
| `cargo` | **1.100.0 (3acc79c0c 2026-11-05)** | [V] `cargo -V` |
| `rustfmt` | **1.11.0-stable (0ef1bc3860 2026-11-09)** | [V] `rustfmt -V` |
| `clippy` | **0.1.100 (0ef1bc3860 2026-11-09)** | [V] `cargo clippy -V` |
| Rust components | cargo, clippy, llvm-tools, rust-std, rustc, rustfmt (x86_64-pc-windows-msvc) | [V] `rustup component list --installed` |

**G1 smoke test:** `cargo new`/`cargo build`/run of `ml-g1-smoke` outside the project directory succeeded; output `Hello, world!`. **[V]**

### 5.2 Other tools (pre-existing)

| Tool | Result | Evidence |
|---|---|---|
| Node.js | v26.3.0 | [V] `node -v` (pre-G1) |
| npm | 12.0.1 | [V] `npm -v` (pre-G1) |
| Git | 2.56.1.windows.1 | [V] `git --version` (pre-G1) |
| Python | 3.12.10 | [V] `python --version` (pre-G1) |
| winget | v1.29.380 | [V] `winget --version` (pre-G1) |
| Docker CLI | 29.8.2, build 7fc2dff | [V] `docker --version` (pre-G1) |
| Docker daemon | **stopped**; `com.docker.service` Manual/Stopped | [V] `Get-Service` (pre-G1) |
| WSL | 2.7.10.0 | [V] `wsl --version` (pre-G1) |

### 5.3 Workspace dependencies (M1 2026-12-22; M2/property 2026-12-26; zeroization + M3 engine 2026-12-29)

M1 used the pinned toolchain above and a small read-only dependency set in the Cargo workspace: `windows-sys` 0.61.2 (Win32 features: Foundation, IpHelper, Ndis, WinSock, SystemInformation, Registry, DeviceAndDriverInstallation), `anyhow` 1.0.105, `clap` 4.6.10 with `derive`, `serde` (currently resolved **1.0.230** with `derive`; was 1.0.229 at M1), and `serde_json` (currently resolved **1.0.157**; was 1.0.154 at M1). At M1 completion `Cargo.lock` resolved 31 packages (29 third-party). `serde`/`serde_json` were updated on 2026-12-29 to clear RUSTSEC-2026-0649/0650/0659 (`serde_json` ≥1.0.157) and a yanked `serde` warning.

M2 adds: **`snow` 0.10.3** (`default-features = false`; features `std`, `use-chacha20poly1305`, `use-blake2`, `use-curve25519`, `use-getrandom`) for Noise `IKpsk2`; **`sha2` 0.11.3** (`default-features = false`) for the `key_id` hint; **`getrandom` 0.4** (resolved **0.4.4**; `getrandom` 0.2.17 is also present transitively via `snow`); **`zeroize` 1.9.2** (`default-features = false`, Apache-2.0 OR MIT) for partial secret wiping (ADR-0040); and dev-only **`criterion` 0.8.2** (`default-features = false`, `cargo_bench_support`) for microbenchmarks. The property-test follow-up adds dev-only **`proptest` 1.12.0** (`default-features = false`, feature `std`) for `multilink-proto` and `multilink-core`. M3 adds workspace package **`multilink-engine` 0.1.0** (members: core, cli, engine, proto, sim), depending only on `multilink-proto` + `getrandom`; **no new third-party crate** was added for this slice. `Cargo.lock` currently resolves **96 packages (91 third-party)** for the Windows target graph (M2 baseline commit: 87/83; property follow-up 94/90; zeroization 95/91; +1 workspace package `multilink-engine`; latest added third-party package remains `zeroize` 1.9.2). The root `Cargo.toml` uses `resolver = "2"` and adds `[profile.dev.package."*"] opt-level = 2` so crypto dependencies are optimized in dev/test builds while workspace crates remain unoptimized (cold build ~2 min on this laptop). `secrecy` (if later needed), `tokio`, `socket2` and `cargo-fuzz` are **not** dependencies yet.

`.github/workflows/ci.yml`, `deny.toml`, `THIRD_PARTY_NOTICES.md` and `scripts/check-licenses.ps1` are present. The license script inventories the target-selected normal/build/dev graph via `cargo tree --workspace --locked --target x86_64-pc-windows-msvc --edges normal,build,dev --prefix none --format '{p}|{l}'`; allowlist is MIT, Apache-2.0, Unlicense, Unicode-3.0, BSD-2-Clause, BSD-3-Clause (unchanged by `proptest`/`zeroize`; `deny.toml` unchanged). Local fmt/strict-clippy/test/license-script checks pass (2026-12-29, **95 resolved / 91 third-party**). GitHub Actions CI (including the `cargo-deny` job) passed on `def2ad7` (run `52515115405`, 2026-12-29); the `cargo-deny` binary is still not installed locally. See §9.4.2/§9.4.3 and ADR-0039/ADR-0040.

---

## 6. WSL2

| Item | Value | Evidence |
|---|---|---|
| WSL version | 2.7.10.0 | [V] `wsl --version` |
| WSL kernel | 6.18.33.2-2 | [V] `wsl --version` |
| WSLg | 1.0.73.2 | [V] |
| Default distro | `docker-desktop` — **Stopped** | [V] `wsl -l -v` |
| Second distro | `kali-linux` — **Stopped** | [V] `wsl -l -v` |
| Kali kernel (when started) | `6.18.33.2-microsoft-standard-WSL2` | [V] earlier M0 session |
| `/dev/net/tun` | present; `TUN_OK` | [V] earlier M0 session |
| TUN/TAP create/delete | `TUNTAP_OK`; transient `mltest0` created and deleted | [V] earlier M0 session |
| MPTCP | **absent** in the Kali kernel | [V] earlier M0 session |

**WSL networking:** the Windows side has `vEthernet (WSL (Hyper-V firewall))` at `172.21.80.1/20`. The Kali VM gets an address in that subnet when started; it is not recorded while the distro is stopped. Use `wsl -d kali-linux hostname -I` rather than assuming an address.

**UDP caveat:** WSL2 `localhost` forwarding is reliable for TCP but **not guaranteed for UDP**. For local tunnel tests, use the VM's IP or configure mirrored networking and verify with a capture. **[D]**

**Shared uplink:** every WSL2 path uses the Windows host's Wi-Fi uplink. Local tests validate protocol logic, NAT, reordering and failover — **not** real internet aggregation. Results must be labeled **local/simulated**. **[D]**

**Current state:** both distros are stopped. The transient `mltest0` device was deleted; no residual interface is expected. **[V]**

---

## 7. Wintun artifact

Downloaded during M0 to a temporary folder. It is **not** installed, registered or loaded, and no adapter was created.

| Item | Value | Evidence |
|---|---|---|
| Distribution | `https://www.wintun.net/` (official site named in the archive README; exact download URL not recorded) | [D] |
| Archive | `...\Temp\opencode\wintun\wintun.zip`, 750,540 bytes | [V] |
| Archive SHA-256 | `07C256185D6EE3652E09FA55C0B673E2624B565E02C4B9091C79CA7D2F24EF51` | [V] `Get-FileHash` |
| File | `...\Temp\opencode\wintun\x\wintun\bin\amd64\wintun.dll` | [V] |
| Size | 427,552 bytes | [V] |
| File version | 0.14.1 | [V] `VersionInfo` |
| Company | WireGuard LLC | [V] |
| SHA-256 | `E5DA8447DC2C320EDC0FC52FA01885C103DE8C118481F683643CACC3220DAFCE` | [V] `Get-FileHash` |
| Authenticode | **Valid**; "Signature verified." | [V] `Get-AuthenticodeSignature` |
| Signer | `CN=WireGuard LLC, O=WireGuard LLC, ...` | [V] |
| Signer certificate validity | ended 2021-12-14 | [V] |
| License file | `...\wintun\LICENSE.txt`, 5,431 bytes | [V] |
| License SHA-256 | `183ADAC21E7D96C508C8FD34D394B7B6708BC81564AD1BAD61AB66143A008CD2` | [V] |

**Signature nuance:** the signing certificate has expired, but the signature carries a trusted timestamp and Windows reports it **Valid** today. Re-verify the hash and signature at build time; do not assume future acceptance forever.

**OS support nuance:** the Wintun README lists Windows 7, 8, 8.1 and 10. Windows 11 compatibility is used by WireGuard and expected here, but this project has **not** independently verified it on build 26200. Treat that as **[U]** until the M4 integration test.

**Packaging rules:**

- Keep the DLL **unmodified** and include WireGuard LLC's license text in `THIRD_PARTY_NOTICES.md` when vendored (the current notices cover Cargo dependencies only). Wintun source is GPL-2.0; this project uses only the prebuilt DLL, not the source.
- Vendor the DLL into a protected, absolute application directory; do not load it from a user-writable temp path.
- Pin the SHA-256 in the build and verify it before loading.
- `wintun-bindings` 0.7.40 loads an externally supplied DLL and exposes `verify_binary_signature`; this still needs an integration test under **G3**.

---

## 8. Repository and deliverables

**Repository state (2026-12-26):** Git repository initialized 2026-11-27 with initial commit `bcc910a` ("M0 docs, G1 toolchain record, M1 discovery CLI first pass"). `.gitignore`, `LICENSE-MIT` and `LICENSE-APACHE` are committed; the license is **MIT OR Apache-2.0** and both license files name **MultiLink contributors** as the provisional 2026 copyright holder. The M1 implementation (native discovery/PnP/overrides, probes, tests, CI/license tooling and docs) and the M2 protocol core and deterministic simulator (`crates/multilink-proto`, `crates/multilink-sim`, expanded notices/license policy and refreshed docs) are committed on `main` after `bcc910a` (no raw JSON, secrets or temp artifacts are tracked). `.github/workflows/ci.yml`, `deny.toml`, `THIRD_PARTY_NOTICES.md` and `scripts/check-licenses.ps1` are committed; there is still no installer, real UDP/TUN client/server code, or Wintun DLL vendored in the repository. **[V]**

All required Milestone 0 documents exist, and M1 added the discovery guide and pending phone test plan. Document status below reflects the 2026-12-26 records:

| Document | Status |
|---|---|
| [README.md](README.md) | Complete; M1/M2 status and commands refreshed |
| [PROJECT_VISION.md](PROJECT_VISION.md) | Complete |
| [REQUIREMENTS.md](REQUIREMENTS.md) | Complete; living (M1/M2 status notes) |
| [ARCHITECTURE.md](ARCHITECTURE.md) | Complete; living (M1/M2 implementation notes) |
| [TECH_STACK.md](TECH_STACK.md) | Complete; living (M2 dependencies, dev profile, license facts refreshed) |
| [NETWORKING_RESEARCH.md](NETWORKING_RESEARCH.md) | Complete |
| [THREAT_MODEL.md](THREAT_MODEL.md) | Complete; living (M1 scope note) |
| [SECURITY.md](SECURITY.md) | Complete; living policy (M2 scope note; zeroization pending) |
| [IMPLEMENTATION_PLAN.md](IMPLEMENTATION_PLAN.md) | Complete; living (M2 status/exit evidence refreshed) |
| [MILESTONES.md](MILESTONES.md) | Complete; living (M2 status/evidence refreshed) |
| [TEST_STRATEGY.md](TEST_STRATEGY.md) | Complete; living (M2 executed verification §0.1 recorded) |
| [DECISIONS.md](DECISIONS.md) | Complete; living (M1 ADRs 0029–0032 and M2 ADRs 0033–0037) |
| **PROJECT_STATE.md** | This file |
| [HANDOVER.md](HANDOVER.md) | Complete; resume state refreshed for M2 |
| [docs/PROTOCOL.md](docs/PROTOCOL.md) | Complete draft; M2 implementation notes added |
| [docs/M1_DISCOVERY.md](docs/M1_DISCOVERY.md) | Complete; M1 non-hardware implementation verified locally, formal closure pending phones |
| [docs/M1_PHONE_TEST_PLAN.md](docs/M1_PHONE_TEST_PLAN.md) | Complete plan; **pending execution** (no phones connected) |

**Canonical design values cross-checked across documents:**

| Fact | Value | Consistent? |
|---|---|---|
| Server inner address | `10.77.0.1/24` | Yes |
| Client inner address | `10.77.0.2/24` | Yes |
| UDP port | `51820` | Yes |
| Default inner MTU | `1400`; fallback `1280`; minimum encodable `576` | Yes |
| Effective inner MTU, outer IPv4 path MTU 1280 | `1202` (`1280 - 78`); outer IPv6 path 1280 -> `1182` | Yes (PROTOCOL §10, ADR-0033) |
| Protocol overhead per DATA datagram | `50` bytes (4 prefix + 16 clear header + 14 inner header + 16 AEAD tag); 78 with outer IPv4+UDP | Yes (PROTOCOL §4.3/§10, ADR-0033) |
| Fixed control payloads | `PING` 56, `PONG` 72, `PATH_ACK` 30 bytes; labels max 64 UTF-8 bytes; text max 256 UTF-8 bytes | Yes (codec/ADR-0033) |
| Maximum paths | 8 | Yes |
| Heartbeat | 1 s; `Suspect` at 2 misses; `Dead` at 3; recover after 2 successes | Yes |
| Replay window | 1024 packets | Yes |
| Reorder buffer | 5 ms default, 64 ms max; 4096 packets / 32 MB | Yes |
| Handshake cryptography | `Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s` via `snow` 0.10.3; required 32-byte PSK | Yes |
| M2 evidence | 79 proto + 18 sim tests; 12/12 scenarios, 92/92 checks (simulated, default seed and seeds 1–12) | Yes (all labeled simulated) |
| Estimate | 58–92 engineer-days | Yes |

The documents are internally consistent on these design values. That is a documentation check, **not** an implementation test. M1 read-only behavior is covered separately in §9.3, M2 protocol/simulator evidence in §9.4 and [docs/M1_DISCOVERY.md](docs/M1_DISCOVERY.md).

---

## 9. Verification log

**Session:** 2026-11-24, approximately 15:45–16:27 IST.
**Mode:** read-only inspection. No elevation. No installs. No adapter, route, DNS or firewall changes. (Pre-G1)

Commands used (representative):

```powershell
Get-CimInstance Win32_OperatingSystem
Get-CimInstance Win32_ComputerSystem
Get-CimInstance Win32_Processor
Get-PSDrive C
Get-Volume -DriveLetter C
Get-NetAdapter
Get-NetIPAddress -AddressFamily IPv4
Get-NetRoute -AddressFamily IPv4 -DestinationPrefix '0.0.0.0/0'
Get-DnsClientServerAddress -AddressFamily IPv4
Get-Command rustc,cargo,cl,node,npm,git,python,winget,docker,wsl
node -v; npm -v; git --version; python --version; winget --version; docker --version
wsl --version
wsl -l -v
Get-FileHash <wintun.dll> -Algorithm SHA256
Get-AuthenticodeSignature <wintun.dll>
(Get-Item <wintun.dll>).VersionInfo
```

Earlier WSL verification (Kali was started for this, then stopped):

```bash
uname -srm
test -c /dev/net/tun && echo TUN_OK
ip tuntap add dev mltest0 mode tun && ip link del mltest0 && echo TUNTAP_OK
# MPTCP check: no MPTCP support in the running kernel
```

Results are recorded in sections 2–7. No privileged command was executed on Windows.

### 9.1 G2 read-only discovery

**Session:** 2026-11-24, 16:59–17:00 IST.
**Mode:** standard user (`IsAdmin: False`); read-only. No elevation, installs, or adapter/route/DNS/firewall changes.

Commands used (representative):

```powershell
Get-NetAdapter
Get-NetIPAddress -AddressFamily IPv4
Get-NetIPAddress -AddressFamily IPv6
Get-NetIPInterface -AddressFamily IPv4
Get-NetIPInterface -AddressFamily IPv6
Get-NetRoute -AddressFamily IPv4
Get-NetRoute -AddressFamily IPv6
Find-NetRoute -RemoteIPAddress 1.1.1.1
Find-NetRoute -RemoteIPAddress 2606:4700:4700::1111
Get-DnsClientServerAddress -AddressFamily IPv4
Get-DnsClientServerAddress -AddressFamily IPv6
Get-DnsClientGlobalSetting
Get-NetConnectionProfile
Get-NetFirewallProfile
Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Internet Settings'
netsh winhttp show proxy
ping -n 4 192.168.29.1
ping -n 4 1.1.1.1
ping -n 4 8.8.8.8
ping -6 -n 2 -w 1000 2606:4700:4700::1111
Resolve-DnsName example.com -Type A
Resolve-DnsName example.com -Type AAAA
Resolve-DnsName example.com -Server 1.1.1.1 -Type A
Resolve-DnsName example.com -Server 8.8.8.8 -Type A
curl.exe -4 -I --max-time 10 https://example.com
curl.exe -6 -I --max-time 10 https://example.com
Test-NetConnection -ComputerName 1.1.1.1 -Port 443 -InformationLevel Detailed
Get-NetUDPEndpoint -LocalPort 51820
Get-NetTCPConnection -LocalPort 51820
Get-NetRoute -AddressFamily IPv4 -DestinationPrefix '10.77.0.0/24'
Get-NetIPAddress -AddressFamily IPv4 -IPAddress '10.77.0.2'
```

Results are recorded in section 4. No privileged command was executed and no persistent state was changed.

### 9.2 G1 toolchain installation and verification

**Session:** 2026-11-27 15:14–16:10 IST (approx).
**Mode:** user-approved G1. VS Build Tools was installed by the user with the approved elevated command; agent verified actual installed versions, then installed Rustup/Rust/components in user scope (no elevation). No network configuration, Wintun, adapter, route, DNS, firewall, proxy, or service changes.

Commands used (representative):

```powershell
# pre-check
Get-Volume -DriveLetter C
[Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)

# VS verification
& "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -products * -format json
Get-ChildItem "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\MSVC"
Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\Include"
cmd /c '"...\VsDevCmd.bat" -arch=amd64 -host_arch=amd64 >nul && cl'

# rustup install (checksum verified)
curl.exe -L --fail --retry 3 --output $env:TEMP\rustup-init-1.29.3.exe https://static.rust-lang.org/rustup/archive/1.29.3/x86_64-pc-windows-msvc/rustup-init.exe
Get-FileHash $env:TEMP\rustup-init-1.29.3.exe -Algorithm SHA256  # 38027D51...
& $env:TEMP\rustup-init-1.29.3.exe -y --default-host x86_64-pc-windows-msvc --profile minimal --default-toolchain 1.100.0
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
rustup component add rustfmt clippy llvm-tools-preview

# verification
rustup --version; rustc -Vv; cargo -V; rustfmt -V; cargo clippy -V
rustup show; rustup component list --installed

# smoke test outside repo
cargo new $env:TEMP\ml-g1-smoke --bin --vcs none
cargo build --manifest-path $env:TEMP\ml-g1-smoke\Cargo.toml
& $env:TEMP\ml-g1-smoke\target\debug\ml-g1-smoke.exe  # Hello, world!
```

Results: all verifications passed. See sections 5.1 and 11.

### 9.3 M1 implementation and verification

**Session:** 2026-12-22, approximately 20:40–21:45 IST (latest live pass 16:07Z).

**Mode:** standard user (`IsAdmin=False`); read-only discovery and non-privileged interface-bound TCP probes. No elevation, installs, Wintun, or adapter/route/DNS/firewall/proxy/service changes.

Representative commands:

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pwsh -NoProfile -File scripts/check-licenses.ps1
cargo run -p multilink-cli -- discover --json
cargo run -p multilink-cli -- doctor --json
cargo run -p multilink-cli -- probe --interface WiFi --timeout-ms 3000 --json
cargo run -p multilink-cli -- discover --override WiFi=tunnel --json
Get-NetUDPEndpoint -LocalPort 51820
Get-NetTCPConnection -LocalPort 51820
```

**Automated checks (all exit 0):**

- `cargo fmt --all -- --check`: clean.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean (no warnings).
- `cargo test --workspace`: **46 passed, 0 failed** — 33 unit tests in `multilink-core` (7 config/selector/override, 16 discovery/classification/PnP/evidence/formatting, 1 doctor, 9 probe); 3 native discovery integration tests; 3 interface probe integration tests; 7 CLI integration tests.
- `scripts/check-licenses.ps1`: 31 resolved packages (29 third-party), all licenses allowlisted and all listed in `THIRD_PARTY_NOTICES.md`. `cargo-deny` and GitHub Actions were not executed locally.

**Live native discovery (2026-12-22T16:07:33.213Z, exit 0):**

- `os=windows`, 24 adapters (9 up, 15 down), 56 routes (29 IPv4 / 27 IPv6), 2 default routes, 0 warnings.
- Adapter classes: `bluetooth=1`, `ethernet=2`, `loopback=1`, `tunnel=7`, `virtual=12`, `wifi=1`.
- PnP evidence on 16 adapters: all three of `pnp_bus`, `pnp_service`, `pnp_parent_chain`.
- Wi-Fi: ifIndex 10, LUID `0x0047008000000000`, up, class `wifi`, confidence `high`; PnP `pnp_bus=PCI`, `pnp_service=Netwtw06`, `pnp_parent_chain=PCI > ACPI > ACPI_HAL > ROOT > HTREE`.
- Default routes: IPv4 via Wi-Fi ifIndex 10, route metric 0, interface metric 35; IPv6 via Wi-Fi ifIndex 10, route metric 16, interface metric 35.
- Discovery skips `MIB_IF_ROW2.InterfaceAndOperStatusFlags` bit `0x02` (`FilterInterface`), excluding NDIS filter pseudo-interfaces.

**Doctor (2026-12-22T16:07:34.541Z, exit 0):** `ok=true`, 13 checks, 0 failed. Warnings: `tunnel_adapters` (tunnel-class adapters present) and `usb_tether` (0 detected). Warnings do not fail `doctor`.

**Interface-bound probe (2026-12-22T16:07:35.027Z, exit 0):** `--interface WiFi --timeout-ms 3000` succeeded 2/2; IPv4 latency `25281 us`, IPv6 latency `28380 us`.

**Manual override (2026-12-22T16:07:35.470Z, exit 0):** `discover --override WiFi=tunnel --json` reported Wi-Fi class `tunnel`, confidence `manual`, evidence `selector 'WiFi' -> tunnel`, warnings=1 (active tunnel adapter). No config file was written. Unit and CLI tests additionally cover read-only JSON config, selector matching (alias/ifIndex/full LUID), precedence, probe propagation, unmatched-selector warnings and invalid config/override exit codes.

**Earlier observation (2026-12-22T15:37:35Z):** a 1000 ms IPv6 probe timed out once (exit `2`); an immediate `ping -6` succeeded and retries at 1000, 3000 and 5000 ms succeeded for both families. Recorded as an external network timeout, not hidden.

**Safety and cleanup:** standard user; no MultiLink/Wintun adapter; no `10.77.0.0/24` route or `10.77.0.2` address; no TCP/UDP 51820 listener; proxy off; WinHTTP direct; Windows Firewall profiles unchanged; Wi-Fi profile Public with IPv4/IPv6 Internet connectivity. Raw discovery/probe JSON existed only under `%TEMP%` and was deleted after extracting redacted summaries. Branch `main`; M1 changes committed after `bcc910a`.

### 9.4 M2 implementation and verification

**Baseline note:** This subsection records the committed M2 baseline (`1e599b0`): 143 tests and 87/83 packages. The property-test follow-up is in §9.4.1 (current: 160 tests and 94/90 packages).

**Session:** 2026-12-26.
**Mode:** standard user (`IsAdmin=False`); CPU-only unit tests, virtual-clock simulation and microbenchmarks. No real UDP sockets, TUN device, client/server engine, Wintun, route, DNS, firewall, proxy or service changes; no external network measurement.

Representative commands (exit codes checked explicitly via `$LASTEXITCODE`):

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pwsh -NoProfile -File scripts/check-licenses.ps1
cargo run -q -p multilink-sim -- run-all
cargo run -q -p multilink-sim -- run-all --json
cargo bench -p multilink-proto --bench proto_bench
```

**Automated checks (all exit 0):**

- `cargo fmt --all -- --check`: clean.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean (no warnings hidden or allowed; fixed collapsed nested `if let` in `engine.rs`, a `&mut [u64]` latency-report signature, manual checked division in `scenarios.rs`, and a bool `assert_eq!` in simulator CLI tests).
- `cargo test --workspace`: **143 passed, 0 failed** — 46 M1 tests (33 `multilink-core` unit + 3 native discovery + 3 interface probe + 7 CLI) plus **79 `multilink-proto` unit tests** (codec 13, handshake 16, replay 7, transport 14, reorder 15, scheduler 14) plus **18 `multilink-sim` tests** (CLI 9, simulator/scenario 9).
- `scripts/check-licenses.ps1`: **87 resolved packages, 83 third-party**, all licenses allowlisted and all listed in `THIRD_PARTY_NOTICES.md` (83 rows). Allowlist now MIT, Apache-2.0, Unlicense, Unicode-3.0, BSD-2-Clause, BSD-3-Clause. `cargo-deny` and GitHub Actions were still not executed locally.

**Deterministic simulator (SIMULATED; virtual clock, no wall-clock sleeps):**

Default seed `0x4D756C74694C696E` = `5581486560434219374`: `run-all` reported `SUMMARY (simulated): 12/12 scenarios passed, 92/92 checks passed`; every JSON report had `simulated=true` and `label="simulated"`. Seed sweep `1..=12` also passed 12/12 scenarios and 92/92 checks for every seed. Full per-scenario table and caveats are in `TEST_STRATEGY.md` §0.1; key default-seed results:

| Scenario | Checks | Key simulated results (default seed) |
|---|---:|---|
| SIM-001 | 7/7 | Two equal 10 Mbps paths: 19,986,400 bps window, 999,320 ppm of sum, 9,180 delivered, 0 skipped, 1,981 queue drops |
| SIM-002 | 8/8 | 50+5 Mbps asymmetric: 55,661,200 bps, paths scheduled 22,555 vs 2,251 packets, ratio 1,012,021 ppm (accounting caveat), 0 skipped |
| SIM-003 | 8/8 | Path 0 outage at 5,000,000 us -> Suspect 7,000,000, Dead 8,000,000; 1 session survives; warning last-PONG-to-Suspect 2,979,222 us |
| SIM-004 | 7/7 | Flapping path: Suspect at 5,000,000/11,000,000 us, Dead at 6,000,000/12,000,000 us; 3 hello/ack re-registrations; 1 session |
| SIM-005 | 8/8 | 5% loss + 1% reorder: 4,578 recv, 4,540 delivered, 38 late, 262 gaps skipped (277 seq skipped), path 0 Suspect at 3,000,000 us |
| SIM-006 | 8/8 | Outer MTU 1280 -> effective inner MTU 1202; 1/1 oversize probe dropped; 0 fragmentation; protocol overhead 39,936 ppm, wire 60,937 ppm (warning) |
| SIM-007 | 9/9 | 8 paths: path 5 Degraded, path 6 Dead 4,000,000 us, backup path 7 scheduled 0; reorder peak 4096 pkt/5,734,400 B, hold p95 2,123,152 us, 990 timeout + 71 overflow skips |
| SIM-008 | 7/7 | Zero healthy paths: both Suspect 3,000,000 / Dead 4,000,000, recovered 6,020,103 us; queue peak 256 pkt/358,400 B; 3,281 drop-oldest |
| SIM-009 | 9/9 | Server restart: 2 sessions, 3 attempts/2 failed, backoff 500,000/1,000,000 us, success 7,500,000 us; path scheduled 2,609+2,605 = 5,214 |
| SIM-010 | 7/7 | High BDP (100 ms, 100 Mbps): 100,004,800 bps, ratio 1,000,048 ppm (accounting caveat), server received 20,185, 3,224 queue drops |
| SIM-011 | 7/7 | Redundant: 65 duplicate copies, 65 replay duplicates rejected server-side, 1,429 delivered, paths scheduled 715/714 |
| SIM-012 | 7/7 | Interleaved controls: 22 processed, max control delay 0 us, 11 recorded/advanced/0 evicted; 2,853 delivered, hold p95 5,000 us |

**Run-wide vs session-scoped report semantics:** `protocol_overhead_bytes`, `original_data_datagrams`, `protocol_payload_bytes`, `delivered_*`, per-path model/delivery totals and per-path `scheduled_*` accumulate across reconnects; `handshake`, `reorder`, `scheduler`, `client_transport` and `server_transport` reset on reconnect (ADR-0036).

**Benchmark baseline (PERF-001 partial; criterion 0.8.2, `bench` profile, 20 samples, 1 s measurement, ~21 s):** measured on the 2-core/4-thread i7-6600U laptop; microbenchmarks are order-of-magnitude baselines, not network throughput, and reruns vary under CPU contention.

| Benchmark | Criterion 95% interval |
|---|---|
| Codec inner DATA 1400 round trip | `[331.60, 339.34, 350.49] ns` |
| Codec outer DATA datagram round trip | `[236.01, 243.24, 251.76] ns` |
| Full `IKpsk2` handshake | `[817.50, 842.26, 870.66] µs` |
| Transport send DATA 1400 | `[3.5354, 3.7669, 4.1123] µs` |
| Transport receive DATA 1400 | `[4.2256, 4.2912, 4.3534] µs` |
| Replay sequential accept | `[29.160, 30.308, 31.485] ns` |
| Replay out-of-order accept | `[35.846, 36.497, 37.177] ns` |
| Replay duplicate check | `[1.7227, 1.7623, 1.8092] ns` |
| Reorder in-order push | `[202.73, 207.10, 212.05] ns` |
| Reorder swapped pair | `[467.66, 484.47, 500.71] ns` |
| Scheduler, 4 paths | `[1.2316, 1.2576, 1.2867] µs` |
| Feedback metrics + heartbeat, 8 paths | `[62.483, 63.726, 64.852] ns` |

**Safety and cleanup:** standard user; only local build/test/simulator/benchmark artifacts under `target/` (build output is git-ignored, including `target/criterion`); no sockets bound, no listeners, no adapters/routes/DNS/firewall/service changes, no secrets or raw artifacts committed. Branch `main`; M2 changes committed after the M1 commit.

**Not executed for the M2 baseline:** property tests, fuzz targets/smoke run, key zeroization tests, Linux/WSL2 compile/run, `cargo-deny`, GitHub Actions, any real network/server/Windows-privileged test. Property tests are recorded in §9.4.1; the rest remain pending (see §10.5).

### 9.4.1 Property-test follow-up (2026-12-26, after M2 commit `1e599b0`)

**Session:** 2026-12-26.
**Mode:** standard user; CPU-only local tests; no network/system changes and no real UDP/TUN/Wintun activity.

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

**Automated checks (all exit 0):**

- `cargo test -p multilink-proto --test property`: **15 passed, 0 failed** (property tests for `PROP-PROTO-001` 7 tests, `PROP-PROTO-002` 3, `PROP-REPLAY-001` 1, `PROP-REORDER-001` 1, `PROP-REORDER-002` 1, `PROP-SCHED-001` 1, `PROP-SCHED-002` 1).
- `cargo test -p multilink-core --test config_property`: **2 passed, 0 failed** (`PROP-CONFIG-001`).
- Env-override sanity run (`PROPTEST_CASES=8`, `PROPTEST_RNG_SEED=42`): 15/15 protocol property tests passed.
- `cargo fmt --all -- --check`: clean.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean (test-only collapsible-`if` lint in the new property file fixed; no warnings hidden).
- `cargo test --workspace`: **160 passed, 0 failed** — 46 M1 tests (33 `multilink-core` unit + 3 native discovery + 3 interface probe + 7 CLI) + 2 config property tests + 79 `multilink-proto` unit tests + 15 protocol property tests + 18 `multilink-sim` tests.
- `scripts/check-licenses.ps1`: **94 resolved packages, 90 third-party**, all licenses allowlisted and all listed in `THIRD_PARTY_NOTICES.md`; 7 added dev-only packages (`proptest` 1.12.0, `bitflags` 2.13.2, `core_detect` 1.0.0, `rand` 0.10.5, `rand_core` 0.10.1, `rand_xorshift` 0.5.0, `unarray` 0.1.4); allowlist and `deny.toml` unchanged.
- `cargo run -q -p multilink-sim -- run-all`: **12/12 scenarios, 92/92 checks passed** (**simulated**; simulator code unchanged from `1e599b0`; seed sweep from §9.4 still applies).

**Defaults and caveats:** fixed seed `0x4D756C74694C696E`, 64 cases per property, bounded input sizes, `failure_persistence = None` (no `proptest-regressions/` files left in the tree); `PROPTEST_CASES`/`PROPTEST_RNG_SEED` override defaults. `PROP-SCHED-001` covers `Balanced`/`Throughput` with static `Ready` paths; `PROP-SCHED-002` covers all five policies with static metrics; property tests are sampled, not exhaustive, and do not replace the still-missing fuzz targets/smoke run (ADR-0038). Test files: `crates/multilink-proto/tests/property.rs`, `crates/multilink-core/tests/config_property.rs`.

**Not executed / pending after this follow-up:** fuzz targets/smoke run, key zeroization on drop tests, Linux/WSL2 compile/run, any real network/server/Windows-privileged test. GitHub Actions CI (including `cargo-deny`) is recorded in §9.4.2. See §10.5.

### 9.4.2 Hosted CI and dependency-policy repair (2026-12-29)

**Mode:** user-authorized creation of a private GitHub repository (`Twinion16/MultiLink`) and push of `main`; GitHub Actions run remotely on GitHub-hosted runners. No local network/system configuration change.

- **Commit `a1fd001`** (property-test follow-up): push triggered CI run `52513654709`. `Windows fmt, clippy, test` **passed** (fmt, clippy, 160 tests). `License and dependency policy` **failed** at `cargo-deny check`: `serde_json` 1.0.154 flagged by RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659; warning that `serde` 1.0.229 is yanked; bans flagged `multilink-core.workspace = true` / `multilink-proto.workspace = true` as wildcard dependencies because workspace path deps had no `version`.
- **Commit `def2ad7`** (fix): `cargo update -p serde_json` -> **1.0.157**; `cargo update -p serde` -> **1.0.230** (`serde_core`/`serde_derive` 1.0.230); added `version = "0.1.0"` alongside `path` for workspace `multilink-core`/`multilink-proto`; synced `THIRD_PARTY_NOTICES.md` and docs. `deny.toml` unchanged (`wildcards = "deny"` preserved). Local verification on 2026-12-29: `cargo fmt --all -- --check` exit `0`; strict `cargo clippy --workspace --all-targets -- -D warnings` exit `0`; `cargo test --workspace` **160 passed, 0 failed**; `scripts/check-licenses.ps1` **94 resolved / 90 third-party** exit `0`.
- **CI run `52515115405` on `def2ad7`** (https://github.com/Twinion16/MultiLink/actions/runs/52515115405): **both jobs passed** — `Windows fmt, clippy, test` (3m41s) and `License and dependency policy` (1m20s: license script + `cargo-deny check`). Non-fatal GitHub annotation: Node.js 20 deprecation for `actions/checkout@v4`. `cargo-deny` remains uninstalled locally; its pass is verified via CI. See ADR-0039.

### 9.4.3 Partial secret zeroization follow-up (2026-12-29, branch `agent/opencode-core`)

**Mode:** local CPU-only implementation/tests as standard user; no network/system changes, no WSL/Docker start, no dependency/toolchain installation.

- **Dependency:** added runtime `zeroize` **1.9.2** (`default-features = false`; Apache-2.0 OR MIT) to `multilink-proto` (workspace + crate dependency); `Cargo.lock`, `THIRD_PARTY_NOTICES.md` updated. Inventory **95 resolved packages / 91 third-party**; allowlist and `deny.toml` unchanged. `snow 0.10.3` API checked (Context7/crate source): `HandshakeState`/`TransportState` are opaque with no Drop/zeroize/clear API.
- **Code:** `PrivateKey` and `Psk` implement `Zeroize` + `Drop` + `ZeroizeOnDrop`; `StaticKeypair`, `InitiatorConfig`, `ResponderConfig` implement `Zeroize` + `ZeroizeOnDrop` (secret fields wipe on drop; public keys unchanged). Temporary `snow::Keypair.private` Vec and generate temporaries are wiped. New unit test `handshake::tests::own_secret_types_zeroize_and_mark_zeroize_on_drop` verifies marker traits and byte clearing.
- **Test harness fix:** `crates/multilink-cli/tests/cli.rs` temp config helper now uses `CARGO_TARGET_TMPDIR` under git-ignored `target/tmp` instead of the shared user temp directory. Reason: in this local restricted shell sandbox, freshly built test executables under `target/` received `PermissionDenied` writing `%TEMP%` (reproduced with an isolated Rust probe and with `TEMP`/`TMP` overridden); writing under the project worked and the plain `cargo test --workspace` now passes without env overrides.
- **Verification (all exit 0):** `cargo fmt --all -- --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test --workspace` **161 passed, 0 failed** (46 M1 + 2 config property + 80 protocol unit + 15 protocol property + 18 simulator); `scripts/check-licenses.ps1` **95/91**; `cargo run -q -p multilink-sim -- run-all` **12/12 scenarios, 92/92 checks (simulated)**.
- **Known limitation:** our own secret wrappers/configs wipe on drop, but `snow 0.10.3` internal handshake/transport state (ephemeral/static copies, PSK copies, derived cipher keys) remains in ordinary memory; no mlock/crash-dump protection or DPAPI/Linux secret storage yet. Do not claim full zeroization or production-hardened crypto. See ADR-0040.

### 9.5 M3 first slice: portable engine and real UDP loopback (2026-12-29, branch `agent/opencode-core`)

**Mode:** local CPU-only tests as standard user. Real UDP tests bind only ephemeral `127.0.0.1` loopback sockets and close them with the test process; no non-loopback listeners, firewall changes, Wintun/TUN, WSL/Docker startup or external network traffic. **Results are local loopback, not WSL2/TUN/shared-uplink or internet measurements.**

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
| Real UDP loopback tests | `crates/multilink-engine/tests/udp_loopback.rs` | 2 passed |
| Independent Noise vector | `crates/multilink-proto/tests/noise_vector.rs` | 1 passed |
| **M3 slice + vector subtotal** | | **17 passed, 0 failed** |
| **Workspace total** (46 M1 + 2 config property + 80 proto unit + 15 proto property + 18 sim + 16 engine + 1 noise vector) | | **178 passed, 0 failed** |

- **Implemented:** workspace crate `multilink-engine` (depends only on `multilink-proto` + `getrandom`; no OS I/O in Client/Server/SessionCore): handshake orchestration, session install/reset, scheduler/reorder integration, `PATH_HELLO`/`PATH_ACK` with observed endpoint and path/MTU rejection, PING/PONG feedback (ADR-0034), health transitions, dead-path reconnect backoff to restarted server, session/path caps and handshake rate limiting, graceful close, redundant same-seq copies (first copy delivered, duplicates rejected by replay window), structured events and metrics snapshots. `UdpClient`/`UdpServer` wrap nonblocking `std::net::UdpSocket` (one client socket per configured path, one server socket; `from_sockets`/`from_socket` for future platform-bound sockets; loopback helpers).
- **Real UDP loopback test coverage:** handshake and setup over kernel loopback; two independently bound client path sockets observed by server with matching observed ports; encrypted data both directions using both paths; heartbeat exchange with successes on both sides; disconnect removes server session.
- **Verification:** `scripts/check-licenses.ps1` **96 resolved / 91 third-party** (new workspace package only; allowlist/notices/dependency list unchanged); simulator `run-all` **12/12 scenarios, 92/92 checks (simulated)**; property suites unchanged.
- **Noise vector follow-up (§9.5.1):** `crates/multilink-proto/tests/noise_vector.rs` verifies `snow` `Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s` against a published Cacophony handshake+transport vector; workspace total **178 tests**. Full MultiLink wrapper/wire independent interop still pending (ADR-0043).
- **Hosted CI on draft PR #1:** GitHub Actions run `52535872854` on commit `52a10ed` (PR https://github.com/Twinion16/MultiLink/pull/1, base `main`, head `agent/opencode-core`) passed both jobs: Windows fmt/clippy/test (**178 tests**) and license script + `cargo-deny` (96 resolved/91 third-party). PR remains draft and unmerged; `main` stays at `8178518`.
- **Not in this slice / pending:** Linux TUN/nftables server (`multilink-server`), WSL2/Linux compile+test (Plan A awaiting approval), Windows interface-bound UDP sockets/Wintun (G3), Tokio/async runtime, persistent config/secret loading, JSON status/structured logs (M3-T6), PMTU probing, real per-path capacity estimation, interface binding, independent paths/field evidence. See §10.6, ADR-0041/0042/0043 and `docs/APPROVAL_PLANS.md`.

### 9.5.1 Independent Noise vector follow-up (2026-12-29)

- Added `crates/multilink-proto/tests/noise_vector.rs` (1 test) using `snow` with the published Cacophony `Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s` vector from snow's test corpus (`tests/vectors/cacophony.txt`, MIT OR Apache-2.0): prologue `"John Galt"`, PSK at location 2, fixed static/ephemeral keys, exact handshake ciphertexts, handshake hash and all four transport ciphertexts matched; full workspace **178 passed**; fmt/clippy/license/sim green. This verifies the Noise cipher-suite configuration, not independent MultiLink wrapper/wire interop (ADR-0043).

---

## 10. What is not verified

Everything below is **[U]** until a recorded test says otherwise.

### 10.1 Windows and tethering

- Detection of two Android phones over USB tethering, including RNDIS naming (`#2`, `#3`). PnP enumerator/service/parent evidence, description/media/if_type evidence, read-only config and CLI manual overrides are implemented and locally tested, but real phone service names and field classification remain **unverified**. Two-phone characterization is pending ([docs/M1_PHONE_TEST_PLAN.md](docs/M1_PHONE_TEST_PLAN.md)).
- Whether both phones can tether simultaneously on this machine and how Windows orders their routes.
- Whether interface-bound probes work on real tether adapters for both families and whether `IP_UNICAST_IF` / `IPV6_UNICAST_IF` behave as expected with multiple RNDIS adapters (including the byte-order difference).
- Duplicate `192.168.42.0/24` subnets from two phones; whether binding plus host routes is sufficient.
- OEM behavior that disables Wi-Fi while tethering; carrier tethering restrictions and CGNAT.
- USB re-enumeration, cable pull, phone reboot and driver recovery behavior.
- Windows 10 compatibility (not tested; v1 target is Windows 11).

### 10.2 Wintun and privileged integration

- Adapter creation, stable GUID/LUID assignment, MTU change, DNS change and cleanup.
- Whether `WintunCloseAdapter` removes all traces or leaves DNS/firewall state behind.
- Route changes for `0.0.0.0/1` + `128.0.0.0/1`, metric selection and rollback after a crash.
- Windows Firewall prompts and rule scoping.
- Service installation, LocalSystem privilege, IPC hardening and crash recovery.
- Driver signing and installer behavior on a clean machine.

### 10.3 Server and networking

- TUN creation and nftables NAT in Kali/WSL2 (only TUN/TAP capability was tested).
- Docker image with `NET_ADMIN` and `/dev/net/tun`; daemon is stopped.
- WSL2 UDP forwarding to the VM; mirrored networking.
- PMTU discovery, DF behavior, MSS clamping and MTU black holes.
- IPv6 and DNS leak behavior through a MultiLink tunnel. G2 confirmed IPv6 is active and reachable outside any tunnel, but no capture has been taken and no tunnel exists yet.
- Real aggregation over independent carriers; no VPS, no phones, no field test.
- Throughput, latency, jitter, loss, reordering and failover on real paths.
- Replay-window sufficiency on high-BDP paths.
- Behavior behind CGNAT, carrier firewalls that block UDP, and captive portals.

### 10.4 Project and release

- Rust/MSVC/Windows SDK build reproducibility on other machines (this machine's toolchain is verified).
- Wintun DLL long-term hosting, hash pinning and license notice.
- Code signing certificate, installer, auto-update and release pipeline.
- Final copyright holder/legal name confirmation (LICENSE files currently use provisional **MultiLink contributors**) and Wintun DLL license addition to `THIRD_PARTY_NOTICES.md` when vendored.
- Hosted CI and `cargo-deny`: GitHub Actions workflow ran on push (run `52515115405` on `def2ad7` passed both jobs, 2026-12-29); `cargo-deny` is still not installed locally, and Linux CI/coverage/advisory jobs beyond the current two jobs are not configured.
- Repository visibility: decided. The repository is public by decision of the owners (2026-12-30) and stays public until release. Everything committed can be read by anyone, so never commit secrets, captures or raw discovery data.
- Security contact and private disclosure channel.
- Performance on the 2-core/8 GB development machine.

### 10.5 M2 protocol core and simulation

- Any real UDP transport, socket binding, TIMESTAMP/ECN, NAT rebinding, TUN device, client engine, aggregation server, Wintun adapter, service or UI. M2 is a CPU-only protocol library and virtual-clock simulator.
- Key zeroization on drop: our own `PrivateKey`, `Psk`, `StaticKeypair`, `InitiatorConfig` and `ResponderConfig` wipe on drop via `zeroize` (ADR-0040; 2026-12-29), and temporary keygen/PSK copies we control are wiped. **Not zeroized:** `snow 0.10.3` internal `HandshakeState`/`TransportState` secrets (ephemeral/static copies, PSK copies, derived transport keys) because `snow` has no Drop/zeroize API; those remain in ordinary memory. No mlock/crash-dump protection or DPAPI/secret-file storage or rotation has been implemented or tested.
- Fuzz targets/smoke runs (`cargo-fuzz`; `FUZZ-PKT-001`, `FUZZ-HS-001`, etc.) are not implemented or executed; the M2 fuzz-smoke exit criterion is unmet. Property tests exist (17 tests, §9.4.1, ADR-0038) but are bounded and sampled, not coverage-guided fuzzing or exhaustive proof.
- Independent-implementation interoperability and fixed official Noise test vectors; the handshake is only tested against itself with synthetic keys and a test-only fixed-ephemeral helper.
- Linux/WSL2 compilation and test execution of `multilink-proto`/`multilink-sim`; only Windows was run. The license inventory/script audits the `x86_64-pc-windows-msvc` target graph only, not a Linux dependency graph.
- Real path feedback: PONG-driven rate/loss/queue-delay handling exists only inside the simulator; no real server echoes counters or queue delay yet, and the scheduler uses synthetic metrics.
- Simulator realism and tuning: all throughput/overhead/reorder results are simulated (virtual clock, seeded path models), not internet measurements. Documented caveats: SIM-003 last-PONG-to-Suspect 2,979,222 us exceeds a literal 2 s NFR-004 reading (outage-to-Suspect is exactly 2,000,000 us); SIM-006 protocol overhead is 39,936 ppm while wire overhead including outer IPv4+UDP is 60,937 ppm (>5%; default 1400 payload: 34,482 ppm protocol vs 52,774 ppm wire) pending NFR-003 denominator clarification; SIM-002/SIM-010 throughput ratios slightly exceed 100% because path serialization counts inner payload bytes while overhead is reported separately; SIM-007 reorder hold reaches p95 2,123,152 us and the 4096-packet cap due to sequential gap deadlines under mixed health. NFR-003/004 wording and reorder-timer tuning remain open (ADR-0035/0036).
- Line-rate/memory targets (PERF-005/006/008) and 200 Mbps-class performance on real paths; the laptop microbenchmarks in §9.4 are primitive-level baselines only and vary under CPU contention.
- Local `cargo-deny` binary and Linux/WSL2 test run: `cargo-deny check` passed in hosted CI (run `52515115405`), but is not installed locally; `nextest`, coverage, Linux CI job and `cargo audit` are not configured/run.

### 10.6 M3 real networking (current slice limits)

- **Update 2026-12-30:** the Linux server, its configuration, logs and status file exist; see [docs/M3_LOCAL_TEST_REPORT.md](docs/M3_LOCAL_TEST_REPORT.md). The points below are from 2026-12-29.
- **Linux aggregation server / TUN / NAT:** no `multilink-server` binary, Linux TUN `multilink0`, forwarding/nftables script or WSL2 integration exists yet; platform-independent engine + UDP loopback are tested on Windows only. WSL2 Kali setup is planned in `docs/APPROVAL_PLANS.md` Plan A and not executed.
- **Real interface-bound paths:** client paths are separate loopback UDP sockets in tests; Windows/Linux interface binding (`IP_UNICAST_IF`/`IPV6_UNICAST_IF`, `SO_BINDTODEVICE`/bind-to-interface), real multi-adapter routing and Wintun packet I/O do not exist. Wintun/routes/DNS/firewall remain behind G3.
- **Async/runtime and persistence:** wrappers use nonblocking std UDP sockets driven by callers; no Tokio/async runtime, no persistent config/secret loader, no JSON status/structured logging/UI contract serialization yet (metrics are Rust structs/events only). Engine server scheduler uses configurable default capacity/RTT until real feedback.
- **M2 closure still open:** fuzz targets/smoke run (Plan B awaiting approval; new dependency `libfuzzer-sys` would require NCSA allowlist review + notices), full `snow 0.10.3` internal-state zeroization, Linux/WSL2 test run, full independent MultiLink protocol interop (Noise cipher-suite vector verified in ADR-0043), and M3/M5 failover/reorder/field measurements following ADR-0042.

---

## 11. System changes statement

**Milestone 0 / G2:** no persistent system changes were made during Milestone 0 or the G2 discovery pass (2026-11-24). No Wintun adapter, route, DNS, firewall, driver, service, proxy, or Wi-Fi/Ethernet configuration change.

**G1 (2026-11-27, user-approved):** the approved toolchain was installed. This is an authorized system change.

- **VS Build Tools 2022 17.14.45** installed by user via approved elevated winget command (VCTools workload, `VC.Tools.x86.x64`, `Windows11SDK.26100`). **[V]**
- **Rustup 1.29.3 / Rust 1.100.0 / rustfmt / clippy / llvm-tools-preview** installed in user scope (`%USERPROFILE%\.cargo`, `%USERPROFILE%\.rustup`) after SHA-256 verification of `rustup-init`. **[V]**
- **No Wintun adapter, route, DNS, firewall, driver, service, proxy, or Wi-Fi/Ethernet configuration was changed.** **[V]**
- **After G1 verification (authorized):** git repository initialized and initial commit `bcc910a` created containing `.gitignore`, `LICENSE-MIT`/`LICENSE-APACHE` (copyright **MultiLink contributors**, provisional), project docs, and the M1 first-pass workspace/code/tests. These are project files; no network/system configuration was changed. **[V]**
- **M1 implementation session (2026-12-22, no new system change):** native Win32 discovery, PnP evidence, read-only config/CLI overrides, interface-bound probes, tests, CI/license tooling and documentation updates were made as project files on top of `bcc910a` and committed on `main`. No Wintun, routes, DNS, firewall, proxy, adapter, service or driver change was made. Raw discovery/probe JSON was written only to `%TEMP%` and deleted. **[V]**
- **M2 implementation session (2026-12-26, no new system change):** `multilink-proto`, `multilink-sim`, benchmark, dependency/lockfile, license/notices/deny/script, and documentation updates were made as project files on `main`. Only local CPU-only builds, tests, simulator runs and microbenchmarks were executed as a standard user; no listeners, real UDP traffic, Wintun adapter, routes, DNS, firewall, proxy, adapter, service or driver changes. No secrets or raw discovery JSON were committed; build/benchmark outputs remain under git-ignored `target/`. **[V]**
- **M2 property-test follow-up (2026-12-26, no new system change):** added dev-only `proptest` and 17 property tests as project files on `main`; only local CPU-only test/fmt/clippy/license-script runs and a simulator `run-all` re-run were executed as a standard user. No network/system changes, listeners, adapters, routes, DNS, firewall or service changes. **[V]**
- **GitHub publish and CI hardening (2026-12-29, user-authorized external action; no local network/system change):** created private GitHub repository `Twinion16/MultiLink` with `gh repo create --private --source . --remote origin --push`; pushed `a1fd001` and `def2ad7` to `main`. GitHub Actions ran remotely: run `52513654709` exposed `serde_json` advisories and cargo-deny wildcard errors; run `52515115405` on `def2ad7` passed both jobs. Updated `serde_json`/`serde` in `Cargo.lock`, added versions to workspace path deps, and synced notices/docs. No local listeners, adapters, routes, DNS, firewall, driver or service changes. Rollback: `git remote remove origin` and delete the private GitHub repo via GitHub settings/`gh repo delete Twinion16/MultiLink --yes` if ever required. **[V]**
- **Multi-agent workflow + M3 portable engine slice (2026-12-29, no local network/system change):** created backend branch `agent/opencode-core` and sibling UI worktree `MultiLink-UI` on `agent/antigravity-ui`; committed shared `AGENTS.md` + 7 skills (`c4ebfe9`), partial zeroization (`3fe3ff7`), and `multilink-engine` with real loopback UDP tests. Only local CPU builds/tests and ephemeral `127.0.0.1` loopback UDP sockets in tests were used; no non-loopback listeners, adapters, routes, DNS, firewall, drivers or services changed. Environment setup plans (`docs/APPROVAL_PLANS.md`) are unexecuted pending approval. **[V]**

Transient actions during M0/planning:

1. Wintun 0.14.1 DLL downloaded to temp for inspection; not loaded/installed.
2. Kali WSL started for TUN/TAP test; transient `mltest0` created and deleted; distros stopped.
3. Rust stable channel manifest (894 KB) downloaded to `%TEMP%` on 2026-11-24 for G1 planning.

If a future session changes any of this, append the exact commands, results and rollback steps here.

---

## 12. Constraints and risks

| Constraint / risk | Impact | Mitigation |
|---|---|---|
| No administrator rights in the current session | Cannot install toolchain or create adapters | G1 complete; G3 approval required for Wintun/routes; no elevation in M1 |
| Toolchain | Resolved by G1 (2026-11-27) | `cl`, `rustc`, `cargo`, `rustfmt`, `clippy` verified; M1 build/test clean |
| 2 cores / 4 threads, 7.8 GB RAM | Slow builds; WSL2 + Docker + VS cannot all run comfortably | Build one target at a time; avoid VMs during builds |
| 40.5 GiB free (2026-12-26) | Toolchain, SDK, target builds, M2 deps and benchmarks consume space | Clean captures and build caches; monitor free space |
| M2 verification is simulated only | No real UDP/TUN/server/Wintun path exists; simulator outputs must never be presented as internet measurements | Keep **simulated** labels; complete M3 local integration and M5 field evidence before throughput claims |
| M2 gaps: no fuzz smoke, only partial key zeroization; property tests bounded | M2 exit criterion/hardening incomplete; secret lifetime partially mitigated and parser coverage is sampled | Add fuzz targets/smoke; decide full `snow` zeroization approach (upstream/fork/wrapper) and add secret storage/mlock in M3/M4; keep property tests bounded and extend via env vars; do not claim hardened crypto or full zeroization |
| NFR-003 wire overhead >5% when outer headers counted; NFR-004 last-PONG reading | Potential requirement mismatch/overclaim | Resolve definitions; report protocol vs wire ratios and retain SIM-003 warning; clarify before release |
| Reorder hold latency compounds under many gaps (SIM-007 p95 ~2.12 s) | Latency target risk despite bounded memory | Tune timer/reorder strategy with M3/M5 data; consider per-gap deadlines or flow affinity |
| No phones connected | Two-phone USB-tether characterization pending | Execute [docs/M1_PHONE_TEST_PLAN.md](docs/M1_PHONE_TEST_PLAN.md); keep M1 formal closure open and label unverified |
| Real phone USB-tether behavior unverified | PnP/manual override are tested locally but not on phone hardware | Keep field characterization pending; use read-only `--override` fallback in the field plan; do not claim verification |
| IPv6 active on Wi-Fi | An IPv4-only tunnel would leak IPv6 traffic unless blocked | Block IPv6 at v1; verify with a capture at M4/G3; disclose until tested |
| No VPS | No real internet aggregation test | Defer to M5/G4; use local tests for logic only |
| WSL2 shares the Windows uplink | Local tests can look like aggregation but are not | Label results local/simulated; require field evidence |
| Wintun signing certificate expired (timestamp valid) | Future signature acceptance is not guaranteed | Pin hash; re-verify at build; vendor unmodified DLL |
| Windows 11 on 2015-era hardware | Not a representative release machine | Test release on a current supported machine before v1.0 |
| Provisional copyright holder | Release/legal records may need correction | Confirm final holder/legal name before public release; update LICENSE files |
| Local network details in this file | Privacy risk if published carelessly | Review before publishing; no MACs/SSIDs/secrets |
| GitHub repo is public | Docs show some private IP ranges and local paths | Accepted by the owners (2026-12-30). Check every diff for secrets and personal data before pushing |

---

## 13. Approval gates and next action

| Gate | Scope | Status |
|---|---|---|
| **G0** | Architecture, protocol direction, license, milestone plan | **Approved 2026-11-24** |
| **G1** | Install Rust, VS Build Tools 2022, Windows SDK (administrator) | **Complete 2026-11-27** (sections 5.1, 9.2, 11) |
| **G2** | Read-only adapter/route/DNS discovery and probes | **Complete 2026-11-24** (sections 4 and 9.1) |
| **G3** | Wintun adapter, route/DNS/firewall changes (privileged) | Pending M4 |
| **G4** | VPS spend, public UDP exposure, two-phone field test | Pending M5 |
| **G5** | Release artifacts and public distribution | Pending M7 |

**Immediate next action (2026-12-30):** Decide ADR-0044, ADR-0046 and ADR-0048. ADR-0045 is accepted, but must be implemented before any public server. **Earlier plan:** continue M3 vertical slices on a new branch from `main` while awaiting explicit approval for environment plans in `docs/APPROVAL_PLANS.md`: Plan A (WSL2 Kali Rust 1.100.0 + build/nftables/iperf3/tcpdump toolchain) for Linux server/TUN integration and Linux test pass; Plan B (Rust nightly + cargo-fuzz 0.13.2; NCSA license review for `libfuzzer-sys`) for fuzz smoke. Remaining M2 closure items: fuzz smoke, full `snow 0.10.3` zeroization/secret storage, full independent MultiLink protocol/wire interop (Noise cipher-suite vector done in ADR-0043), Linux/WSL2 run. Next platform-independent work: JSON/status + structured diagnostics (M3-T6/UI contract mapping, coordinate with Antigravity-owned `docs/UI_BACKEND_CONTRACT.md`), client/server crate scaffolding and Linux TUN/nftables implementation plan; no Wintun/routes/DNS/firewall/service work before M3 works and G3 approval. Execute the pending two-phone plan when phones are available to close the M1 field gap. M1 formal closure remains pending that field evidence.

Do not start M4 (Wintun/routes/DNS) before M3 works and G3 is approved. Do not deploy to a VPS or claim internet aggregation before G4/M5.

---

## 14. How to refresh this document

After each work session:

1. Update the date and snapshot type at the top.
2. Re-run the read-only commands in section 9 if the environment changed.
3. Move items from section 10 to verified only when there is a command output, capture or test report.
4. Append any system change to section 11 with exact commands and rollback.
5. Update [MILESTONES.md](MILESTONES.md) checkboxes only when the evidence exists.
6. Do not record secrets, MAC addresses, SSIDs or packet payloads.

---

## 15. Document control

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
| Environment | This document |
| Resume | [HANDOVER.md](HANDOVER.md) |
