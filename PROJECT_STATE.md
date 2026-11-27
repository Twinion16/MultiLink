# PROJECT_STATE — MultiLink

**Status:** Milestone 0 — **G0 approved**; **G2 complete**; **G1 complete**; M1 in progress
**Last updated:** 2026-11-27 16:10 IST
**Snapshot type:** read-only inspection; no implementation
**Purpose:** Record what is actually verified on this machine, what is only documented, and what remains unknown. If this file disagrees with another document, this file wins for environment facts.

---

## 0. Evidence labels

| Label | Meaning |
|---|---|
| **[V]** | Verified on this machine during Milestone 0, with the command or observation recorded below. |
| **[D]** | Documented design decision or external fact with a source; not verified on this machine. |
| **[U]** | Unverified. Must not be presented as working. |

No keys, PSKs, tokens, SSIDs, MAC addresses, packet captures or credentials are recorded in this file.

---

## 1. Bottom line

- Milestone 0 research and architecture are **approved at G0 (2026-11-24)**, including the MIT OR Apache-2.0 license choice. **G2 read-only discovery is complete (2026-11-24). G1 toolchain installation is complete (2026-11-27) and verified. M1 is in progress.**
- **G1 installed (authorized):** VS Build Tools 2022 17.14.45, MSVC 14.44.35207 (cl 19.44.35230), Windows SDK 10.0.26100.0, Rustup 1.29.3, Rust 1.100.0 (x86_64-pc-windows-msvc), cargo 1.100.0, rustfmt 1.11.0-stable, clippy 0.1.100. Smoke test passed. **[V]**
- **No network/system-boundary changes were made.** No Wintun adapter, route, DNS, firewall, driver, service, proxy, or Wi-Fi/Ethernet configuration change. G1 installed only the approved toolchain. **[V]**
- Git repository initialized on 2026-11-27; `.gitignore` and MIT/Apache-2.0 license files added. M1 first-pass implementation exists (`discover --json`, `doctor`, tests, docs). **[V]**
- The only active internet path observed during G2 was Wi-Fi. Both IPv4 and IPv6 were reachable at G2. No phone tethering was available during inspection. **[V, G2 snapshot]**
- **IPv6 is active and reachable (G2).** An IPv4-only tunnel would leave IPv6 traffic outside the tunnel unless it is explicitly blocked. This confirms a real leak risk; it is not yet a tested tunnel behavior. **[V]**
- M1 first pass is implemented: `multilink discover --json` and `multilink doctor` work read-only on this machine; `cargo fmt/clippy/test` pass. Remaining M1 gaps: Win32 `GetAdaptersAddresses`/`GetIfEntry2` path, per-interface bind probes, and two-phone characterization. No network configuration changes were made.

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
| Health | Healthy | [V] `Get-Volume` |

G1 consumed roughly ~9.1 GB from the pre-G1 baseline (also accounting for normal system drift). 64.8 GB remains. Packet captures and VM snapshots must be kept out of the repository and cleaned up.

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

- Keep the DLL **unmodified** and include WireGuard LLC's license text in `THIRD_PARTY_NOTICES.md` (not created yet). Wintun source is GPL-2.0; this project uses only the prebuilt DLL, not the source.
- Vendor the DLL into a protected, absolute application directory; do not load it from a user-writable temp path.
- Pin the SHA-256 in the build and verify it before loading.
- `wintun-bindings` 0.7.40 loads an externally supplied DLL and exposes `verify_binary_signature`; this still needs an integration test under **G3**.

---

## 8. Repository and deliverables

**Repository state:** not a git repository; no commits; no `.gitignore`; no `LICENSE` files yet; no CI; no installer; no `THIRD_PARTY_NOTICES.md`. The license is selected as **MIT OR Apache-2.0**; the copyright holder and LICENSE file wording still need to be added. **[V]**

All 15 required Milestone 0 documents now exist. "Complete" below means the document is written; G0 approval is recorded in section 13.

| Document | Size | Status |
|---|---:|---|
| [README.md](README.md) | 5.2 KB | Complete |
| [PROJECT_VISION.md](PROJECT_VISION.md) | 6.7 KB | Complete |
| [REQUIREMENTS.md](REQUIREMENTS.md) | 17.2 KB | Complete |
| [ARCHITECTURE.md](ARCHITECTURE.md) | 24.3 KB | Complete |
| [TECH_STACK.md](TECH_STACK.md) | 25.6 KB | Complete |
| [NETWORKING_RESEARCH.md](NETWORKING_RESEARCH.md) | 45.8 KB | Complete |
| [THREAT_MODEL.md](THREAT_MODEL.md) | 32.9 KB | Complete |
| [SECURITY.md](SECURITY.md) | 27.9 KB | Complete |
| [IMPLEMENTATION_PLAN.md](IMPLEMENTATION_PLAN.md) | 23.5 KB | Complete |
| [MILESTONES.md](MILESTONES.md) | 18.1 KB | Complete |
| [TEST_STRATEGY.md](TEST_STRATEGY.md) | 22.4 KB | Complete |
| [DECISIONS.md](DECISIONS.md) | 26.3 KB | Complete |
| **PROJECT_STATE.md** | this file | Complete |
| [HANDOVER.md](HANDOVER.md) | 13.0 KB | Complete |
| [docs/PROTOCOL.md](docs/PROTOCOL.md) | 22.1 KB | Complete |

**Canonical design values cross-checked across documents:**

| Fact | Value | Consistent? |
|---|---|---|
| Server inner address | `10.77.0.1/24` | Yes |
| Client inner address | `10.77.0.2/24` | Yes |
| UDP port | `51820` | Yes |
| Default inner MTU | `1400`; fallback `1280` | Yes |
| Maximum paths | 8 | Yes |
| Heartbeat | 1 s; `Suspect` at 2 misses; `Dead` at 3; recover after 2 successes | Yes |
| Replay window | 1024 packets | Yes |
| Reorder buffer | 5 ms default, 64 ms max | Yes |
| Estimate | 58–92 engineer-days | Yes |

The documents are internally consistent on these values. That is a documentation check, **not** an implementation test.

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

---

## 10. What is not verified

Everything below is **[U]** until a recorded test says otherwise.

### 10.1 Windows and tethering

- Detection of two Android phones over USB tethering, including RNDIS naming (`#2`, `#3`).
- Whether both phones can tether simultaneously on this machine and how Windows orders their routes.
- `IP_UNICAST_IF` / `IPV6_UNICAST_IF` behavior with multiple RNDIS adapters, including the documented byte-order difference.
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

- Rust/MSVC/Windows SDK installation and build reproducibility on this machine.
- Wintun DLL long-term hosting, hash pinning and license notice.
- Code signing certificate, installer, auto-update and release pipeline.
- LICENSE files and copyright holder (license selected: MIT OR Apache-2.0 at G0).
- Security contact and private disclosure channel.
- Performance on the 2-core/8 GB development machine.

---

## 11. System changes statement

**Milestone 0 / G2:** no persistent system changes were made during Milestone 0 or the G2 discovery pass (2026-11-24). No Wintun adapter, route, DNS, firewall, driver, service, proxy, or Wi-Fi/Ethernet configuration change.

**G1 (2026-11-27, user-approved):** the approved toolchain was installed. This is an authorized system change.

- **VS Build Tools 2022 17.14.45** installed by user via approved elevated winget command (VCTools workload, `VC.Tools.x86.x64`, `Windows11SDK.26100`). **[V]**
- **Rustup 1.29.3 / Rust 1.100.0 / rustfmt / clippy / llvm-tools-preview** installed in user scope (`%USERPROFILE%\.cargo`, `%USERPROFILE%\.rustup`) after SHA-256 verification of `rustup-init`. **[V]**
- **No Wintun adapter, route, DNS, firewall, driver, service, proxy, or Wi-Fi/Ethernet configuration was changed.** **[V]**
- **After G1 verification (authorized):** git repository initialized, `.gitignore` and `LICENSE-MIT`/`LICENSE-APACHE` added, and M1 first-pass code/docs/tests created in the workspace. These are project files; no network/system configuration was changed.

Transient actions during M0/planning:

1. Wintun 0.14.1 DLL downloaded to temp for inspection; not loaded/installed.
2. Kali WSL started for TUN/TAP test; transient `mltest0` created and deleted; distros stopped.
3. Rust stable channel manifest (894 KB) downloaded to `%TEMP%` on 2026-11-24 for G1 planning.

If a future session changes any of this, append the exact commands, results and rollback steps here.

---

## 12. Constraints and risks

| Constraint / risk | Impact | Mitigation |
|---|---|---|
| No administrator rights in the current session | Cannot install toolchain or create adapters | G1/G3 approval; user elevates explicitly |
| No Rust/MSVC/SDK | M1 blocked | Install after G1; verify `cl`, `rustc`, `cargo` |
| 2 cores / 4 threads, 7.8 GB RAM | Slow builds; WSL2 + Docker + VS cannot all run comfortably | Build one target at a time; avoid VMs during builds |
| 73.9 GB free | Toolchain, SDK and artifacts consume space | Clean captures and build caches; monitor free space |
| Wi-Fi only; no phones connected | No multipath characterization | Connect both phones for M1; record per-phone behavior |
| IPv6 active on Wi-Fi | An IPv4-only tunnel would leak IPv6 traffic unless blocked | Block IPv6 at v1; verify with a capture at M4/G3; disclose until tested |
| No VPS | No real internet aggregation test | Defer to M5/G4; use WSL2 for local logic tests |
| WSL2 shares the Windows uplink | Local tests can look like aggregation but are not | Label results local/simulated; require field evidence |
| No git repository | Work is not under version control and easy to lose | `git init` before code; commit docs first |
| Wintun signing certificate expired (timestamp valid) | Future signature acceptance is not guaranteed | Pin hash; re-verify at build; vendor unmodified DLL |
| Windows 11 on 2015-era hardware | Not a representative release machine | Test release on a current supported machine before v1.0 |
| Local network details in this file | Privacy risk if published carelessly | Review before publishing; no MACs/SSIDs/secrets |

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

**Immediate next action:** complete **M1** (Windows network discovery CLI: `discover --json`, `doctor`, tests, docs) with no network configuration changes. Then connect phones for characterization when convenient.

Do not start M4 (Wintun/routes/DNS) before M3 works and G3 is approved.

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
