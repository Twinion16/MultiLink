# NETWORKING RESEARCH — MultiLink

**Status:** Milestone 0 approved (G0); research record
**Last updated:** 2026-11-24
**Purpose:** Answer the ten research questions that determine whether a Windows-first multipath bonding product is feasible, which technologies to use, and which to reject.

---

## 1. Evidence standard

Research claims are labeled so a reader can tell what was actually verified:

| Label | Meaning |
|---|---|
| **[D]** | Primary documentation or specification was read (Microsoft Learn, IETF RFC, project documentation, license text). |
| **[R]** | Source code or repository metadata was inspected. |
| **[V]** | Verified on the development machine during Milestone 0. |
| **[U]** | Unverified; requires a field test or a build that does not exist yet. |

No performance number in this document is a real internet measurement. All throughput, latency and failover targets are acceptance criteria, not results.

---

## 2. Executive conclusion

**A Windows-first, system-wide bonding product is feasible without a custom kernel driver.** The practical design is:

1. A **Wintun Layer-3 adapter** gives Windows one interface for all system traffic.
2. A **userspace Rust client** reads IP packets from Wintun, encrypts them with **Noise**, assigns a global session sequence number, and schedules them over **one UDP socket per physical path**.
3. Each socket is bound to its physical interface with `IP_UNICAST_IF` / `IPV6_UNICAST_IF`, so the packet leaves through the intended Wi-Fi or USB-tether link.
4. A **Linux aggregation server** receives the packets, authenticates and reorders them, writes them to a **TUN** interface, and **NATs** them to the internet.
5. Return traffic is scheduled back over the same session's paths and written to Wintun.

The two hard problems are **not** encryption or tunneling. They are:

- **Windows path selection:** making sure each UDP socket actually leaves through the intended adapter, especially when two Android phones expose duplicate private subnets.
- **Scheduling and reordering:** distributing packets across paths with different RTT, loss and capacity without making TCP slower through excessive reordering.

Existing projects solve parts of the problem but none meets the full requirement:

- **Plexo** is application-level download acceleration, not a system-wide tunnel.
- **OpenMPTCProuter** is an OpenWrt/MPTCP router image, not a Windows client.
- **WireGuard** has excellent cryptography but no multipath.
- **MPTCP** has no native Windows stack.
- **MP-QUIC** is standardized as of November 2026 but has no mature Rust implementation and is stream-oriented.
- **ZeroTier** is an overlay network with a mixed license, not a simple NAT gateway.
- **glorytun/mud/MLVPN** are valuable POSIX reference designs, not Windows products.

The recommended architecture is documented in [ARCHITECTURE.md](ARCHITECTURE.md); the wire format is in [docs/PROTOCOL.md](docs/PROTOCOL.md).

---

## 3. The ten research questions

| # | Question | Short answer |
|---|---|---|
| RQ1 | Does Windows 11 provide a native, system-wide way to bond independent WAN links? | **No.** NIC teaming is Layer 2 on the same switch; route metrics pick one path; there is no native MPTCP. |
| RQ2 | What is the best virtual interface for a Windows client? | **Wintun**, a signed Layer-3 TUN driver with a permissive prebuilt-binary license and a Rust binding. |
| RQ3 | Can WireGuard provide multipath bonding without a custom transport? | **No.** WireGuard is single-path. Multiple tunnels need external policy routing, a scheduler and reordering. |
| RQ4 | Is MPTCP viable end-to-end for Windows? | **No.** Linux supports it; Windows does not. WSL2 is a VM, not a system-wide Windows stack. |
| RQ5 | Is multipath QUIC (RFC 10069) viable for v1? | **No.** The RFC is new (Nov 2026), Rust support is immature, and QUIC's stream reliability is a poor fit for an IP tunnel. |
| RQ6 | Can a Windows userspace process force each path out of a specific interface? | **Yes, with caveats.** Bind the source address and set `IP_UNICAST_IF`/`IPV6_UNICAST_IF`; duplicate subnets remain a field-test risk. |
| RQ7 | What are the real constraints of Android USB tethering? | **Device- and carrier-dependent.** RNDIS/NCM enumeration, duplicate subnets, concurrent Wi-Fi restrictions and tethering policy must be tested. |
| RQ8 | Can an existing project be used as the base? | **No.** Plexo, OpenMPTCProuter, ZeroTier, glorytun/mud and MLVPN are references, not drop-in bases. |
| RQ9 | What server architecture works locally and on a VPS without redesign? | **Linux TUN + UDP + NAT (nftables)**, one Rust binary, same config in WSL2/Docker/VPS. |
| RQ10 | What security, privacy and licensing constraints shape the design? | **Noise + PSK + allowlist + rate limits; DNS/IPv6 leaks are release blockers; permissive licenses only; Wintun prebuilt terms must be followed.** |

---

### RQ1 — Does Windows 11 provide a native, system-wide way to bond independent WAN links?

**Answer: No.** Windows can use multiple adapters, but it does not aggregate independent WAN links into one logical connection for all applications.

Evidence and reasoning:

- **NIC teaming / LBFO** is a Layer-2 technology for ports connected to the same switch or Layer-2 domain. It does not combine a Wi-Fi WAN and a cellular WAN with different public IPs. [D]
- **Network bridging** merges Layer-2 segments. It does not add WAN capacity or provide per-packet scheduling across unrelated uplinks. [D]
- **Route metrics** choose one route for a given destination/flow. They can provide failover, not aggregation. [D]
- **Windows TCP/IP has no MPTCP stack.** MPTCP is a Linux kernel feature; Windows neither ships it nor exposes a supported pluggable transport for it. [D][U]
- **Windows HTTP/application APIs** can open multiple connections, but that helps only applications that implement it (download managers, browsers). It is not system-wide and does not help UDP or arbitrary TCP flows.
- **VPN clients** normally select one underlying route. A VPN client could open multiple tunnels, but Windows still needs a scheduler and virtual interface to combine them.

**Consequence:** MultiLink must provide the bonding logic in userspace and present a single virtual interface to Windows. This is the core architectural decision.

**Confidence:** High. The absence of a native feature is documented by the capabilities that do exist (teaming, bridging, metrics) and by the lack of a Windows MPTCP stack.

---

### RQ2 — What is the best virtual interface for a Windows client?

**Answer: Wintun.** It is a Layer-3 TUN driver designed for userspace VPNs, distributed as a signed DLL by WireGuard LLC, with a Rust binding (`wintun-bindings`, MIT). [D][R][V]

Comparison:

| Option | Layer | Driver model | License / distribution | Verdict |
|---|---|---|---|---|
| **Wintun** | L3 | Signed kernel driver, userspace DLL API | Prebuilt DLL under WireGuard LLC's permissive binary license; source GPL-2.0 | **Chosen.** No custom driver, official signed binary, stable API, used by WireGuard. |
| TAP-Windows6 | L2 | Signed kernel driver | GPL-2.0 (OpenVPN) | Rejected: Layer 2, GPL obligations, more complex bridging. |
| WinDivert | L3/L4 interception | Signed kernel driver | LGPL-3.0 / commercial | Rejected: packet interception and reinjection is a different model; LGPL obligations; not a clean virtual adapter. |
| Windows Filtering Platform (WFP) callout | Any | Kernel callout driver | Custom driver, Microsoft signing | Rejected: custom kernel driver, high complexity and signing burden. |
| NDIS lightweight filter | L2 | Kernel driver | Custom driver, Microsoft signing | Rejected: custom kernel driver; L2 semantics. |
| SOCKS/HTTP proxy | L7 | Userspace | N/A | Rejected: not system-wide; applications must opt in; no UDP. |
| Raw sockets / WinPcap | L2/L3 | Userspace + driver | Npcap proprietary/OEM | Rejected: interception, not a virtual interface; licensing. |

Wintun specifics verified during Milestone 0:

- Official release **0.14.1**, amd64 DLL.
- SHA-256 `E5DA8447DC2C320EDC0FC52FA01885C103DE8C118481F683643CACC3220DAFCE`.
- Authenticode status **Valid**, signer `CN=WireGuard LLC`.
- `WintunCreateAdapter` takes a name, tunnel type and requested GUID; `WintunCloseAdapter` removes an adapter created by `WintunCreateAdapter`. [D][V]
- The README lists Windows 7–10; Windows 11 compatibility is used by WireGuard but **has not been verified by this project on build 26200**. [D][U]

**Consequence:** Use Wintun with a stable GUID, the official DLL, and a startup reconciliation step. Do not modify or reverse engineer the DLL. Verify adapter creation/removal on this machine in M4.

**Confidence:** High for the choice; medium for build-26200 behavior until M4.

---

### RQ3 — Can WireGuard provide multipath bonding without a custom transport?

**Answer: No.** WireGuard is deliberately a single-path tunnel. It has one peer endpoint per interface and no notion of multiple paths, path IDs, global sequence numbers, or reordering across paths. [D]

WireGuard's strengths:

- Modern, audited cryptography based on Noise (`IKpsk2`-style handshake with X25519, ChaCha20-Poly1305, BLAKE2s).
- Small, clean protocol and implementations (`boringtun` in Rust, `wireguard-go`, kernel drivers).
- Excellent roaming and rekeying behavior for a single path.

Why it is not enough:

- Running N WireGuard interfaces (one per physical path) creates N independent tunnels. Each has its own handshake, keys, counters and endpoint. To bond them you still need:
  - a policy router that chooses an interface per packet,
  - a global sequence number and reorder buffer above the tunnels,
  - a scheduler and health measurement across tunnels,
  - a way to reassemble at the server.
- That is more moving parts than a single multipath session with one handshake and one crypto context.
- WireGuard's kernel implementation is GPL-2.0; the userspace implementations have different licenses. None provides multipath.
- WireGuard's transport is reliable only in the sense that it is a UDP tunnel; it does not retransmit inner IP packets. That part matches our design, but the multipath layer is missing.

**Consequence:** Use the **Noise `IKpsk2` pattern** and standard primitives through `snow`, but implement MultiLink's own multipath session, sequence, replay, reorder and scheduler. Do not wrap N WireGuard tunnels.

**Confidence:** High.

---

### RQ4 — Is MPTCP viable end-to-end for Windows?

**Answer: No, not for a system-wide Windows client in v1.**

MPTCP (RFC 8684) extends TCP with multiple subflows. It is mature on Linux and can aggregate paths when both endpoints support it. [D]

Why it does not fit:

- **No native Windows stack.** Windows TCP/IP does not implement MPTCP. A Windows application cannot create MPTCP subflows through the standard socket API. [D][U]
- **WSL2 is a VM.** Running an MPTCP-enabled Linux kernel in WSL2 gives MPTCP only to processes inside that VM. It does not make arbitrary Windows applications multipath. A proxy could bridge Windows TCP to the VM, but then you have a userspace proxy and still no system-wide UDP support.
- **TCP-only.** MPTCP carries TCP. It does not bond UDP, QUIC, DNS or arbitrary IP traffic. MultiLink's product boundary is a Layer-3 interface, so MPTCP alone is insufficient.
- **Server-side MPTCP is possible.** A Linux aggregation server can use MPTCP to its upstream, but the client still needs multiple subflows from the Windows host. Without a Windows MPTCP stack, the client cannot create them.
- **MPTCP proxies** exist (including OpenMPTCProuter's approach), but they typically require a Linux router/VM at the client edge or an application-level proxy. They do not give a native Windows virtual adapter.
- **Path management and scheduling** are still needed. MPTCP's path manager chooses subflows; it does not solve per-packet scheduling for arbitrary IP traffic.

**Consequence:** Reject MPTCP as the v1 transport. Revisit if Microsoft ships a supported MPTCP stack or if a future client runs on Linux. The server design does not depend on MPTCP, so this is not a dead end.

**Confidence:** High for Windows; high for TCP-only scope.

---

### RQ5 — Is multipath QUIC (RFC 10069) viable for v1?

**Answer: No.** It is promising long-term, but not for v1.

RFC 10069, *Managing Multiple Paths for a QUIC Connection*, was published in **November 2026**. It defines path IDs, per-path packet number spaces, `PATH_ACK`, `PATH_ABANDON`, path status, and related frames. It explicitly **does not specify scheduling**; implementations must choose how to use paths. [D]

Why not v1:

- **Immaturity.** The RFC is weeks old at the time of this research. There is no mature Rust implementation with RFC 10069 path management. `quinn` 0.11.12 is a solid single-path QUIC stack; its public API and README do not expose MP-QUIC path management. [R][U]
- **Stream semantics.** QUIC provides reliable, ordered streams. Tunneling IP packets over QUIC streams creates TCP-over-TCP-like head-of-line blocking and double retransmission. QUIC datagrams (RFC 9221) avoid that, but then you are building a datagram tunnel on top of QUIC and still need a scheduler.
- **Complexity.** Path validation, connection ID management, per-path congestion control, key phases, and NAT rebinding are substantial. Implementing them correctly is a multi-month project by itself.
- **No scheduling standard.** Even with MP-QUIC, MultiLink would still need its own scheduler and reorder logic.
- **Interop.** A custom QUIC-based tunnel would need both client and server implementations; debugging is harder than a small UDP protocol.

**Consequence:** Do not use QUIC in v1. Keep the protocol IP-version agnostic and monitor `quinn`/RFC 10069 implementations. A future v2 could carry the same inner packets over MP-QUIC if it matures and if the scheduling trade-offs are acceptable.

**Confidence:** High that it is not v1-ready; medium on future viability.

---

### RQ6 — Can a Windows userspace process force each path out of a specific interface?

**Answer: Yes, with documented socket options and a significant duplicate-subnet caveat.**

The design uses one UDP socket per path:

1. Bind the socket to the path's local IPv4 address (or `0.0.0.0` if the address is not yet known).
2. Set `IP_UNICAST_IF` to the interface index for IPv4. Microsoft documents the input as a 4-byte IPv4 address / interface index in **network byte order**; the getter returns **host byte order**. [D]
3. Set `IPV6_UNICAST_IF` for IPv6 in **host byte order**. [D]
4. Set `IP_DONTFRAGMENT` / `IPV6_DONTFRAG` for PMTU probes. [D]
5. Disable `SIO_UDP_CONNRESET` so ICMP port-unreachable does not kill the socket. [D]
6. Connect the socket to the server endpoint so the kernel caches the route and ICMP errors are visible.
7. Use `GetBestInterfaceEx` to verify the route Windows would choose, and log the evidence. [D]

Why binding alone is not always enough:

- Windows' default host model is source-address-sensitive: the route lookup is constrained by the bound source address. This is often described as a **strong host** model. [D][U]
- If the socket is bound to `0.0.0.0`, the source address may be chosen later, and the route may not be the intended path. `IP_UNICAST_IF` makes the intent explicit.
- Two Android phones may both expose `192.168.42.0/24` (or another duplicate private subnet). Windows then has two interfaces with overlapping connected routes and possibly identical or similar source addresses. `IP_UNICAST_IF` should force egress, but neighbor discovery, source address selection and ARP behavior can still be ambiguous. [U]
- Some adapters report an interface index that changes after reconnect; the client must re-resolve it and re-bind.
- VPNs, Hyper-V virtual switches, and Windows Filtering Platform filters can override or interfere with interface selection. [U]

Mitigations:

- Bind to the interface address and set `IP_UNICAST_IF`; verify with `GetBestInterfaceEx`.
- Add a `/32` host route to the server via each physical gateway, so the tunnel transport never follows a stale default route.
- Expose the chosen interface and evidence in `discover --json` and `status`.
- Test with both phones, including the duplicate-subnet case, before claiming support.
- If Windows cannot disambiguate duplicate subnets, document the limitation and recommend one phone use a Wi-Fi hotspot or a different tethering subnet (if the device allows it).

**Consequence:** Per-path binding is feasible and is the right primitive. It is also the highest-risk Windows integration point; it must be tested with real phones, not assumed from API docs.

**Confidence:** High that the APIs work; medium that duplicate subnets work reliably.

---

### RQ7 — What are the real constraints of Android USB tethering?

**Answer: Device-, OEM- and carrier-dependent. USB tethering is usable in principle, but it must be characterized with the user's two phones.**

What is known:

- Android supports sharing its connection over USB; the phone exposes a USB network function (commonly RNDIS or NCM) and the host sees a new network adapter. [D]
- Windows 11 usually has inbox RNDIS/NCM drivers, but some devices require an OEM driver or a specific cable/mode. [D][U]
- Multiple tethered phones appear as multiple adapters. Windows may number them `Remote NDIS based Internet Sharing Device`, `...#2`, `...#3`. [U]
- Tethering subnets are often private and may collide. AOSP-based devices commonly use `192.168.42.0/24`; Windows ICS commonly uses `192.168.137.0/24`; OEMs vary. Two phones using the same subnet is a real risk. [D][U]
- Some phones disable Wi-Fi when USB tethering is enabled, or restrict concurrent Wi-Fi + mobile data, depending on OEM firmware and carrier configuration. [U]
- Carriers may restrict tethering, count it differently, inspect TTL/DF, or block it. MultiLink must not bypass these restrictions; users are responsible for their carrier terms. [D][U]
- USB power, cable quality, phone sleep behavior and driver crashes can drop a path. The client must treat each path independently and recover. [U]
- Android may change the tethering interface's MAC/IP after reconnect, requiring re-discovery. [U]

What must be tested in M1/M5:

1. Both phones enumerate as adapters with stable names and interface indices.
2. Each adapter has a default route/gateway and can reach the internet independently.
3. Both phones can be tethered simultaneously.
4. Whether the phones use duplicate subnets.
5. Whether Wi-Fi on the laptop and USB tethering on both phones can coexist.
6. Whether the phone's Wi-Fi can stay on while USB tethering is active (if the user wants that topology).
7. Throughput, latency, jitter and loss per phone.
8. Behavior on unplug/replug, phone reboot, sleep/resume, and USB port change.
9. Whether the carrier blocks or throttles tethering (without attempting to bypass it).

**Consequence:** Android USB tethering is a supported target, but not a guaranteed one. The product must show clear diagnostics when a phone's tethering is unusable, and it must not claim support until the field test passes.

**Confidence:** Medium. The mechanism is standard; the specific devices and carrier are unknown.

---

### RQ8 — Can an existing project be used as the base?

**Answer: No. Each project is useful as a reference, but none meets the Windows system-wide, multipath, permissive-license requirement.**

| Project | What it is | License | Why it is not the base |
|---|---|---|---|
| **Plexo** | Application-level download acceleration across multiple connections (TypeScript) | MIT [R] | Not system-wide; no virtual adapter; no UDP; no server-side IP aggregation. Useful UI/binding reference. |
| **OpenMPTCProuter** | OpenWrt router image with MPTCP proxy/VPN | GPL-3.0 [R] | Requires OpenWrt router/VM; GPLv3; TCP/MPTCP-centric; not a Windows client. Useful server/failover reference. |
| **WireGuard** | Single-path encrypted UDP tunnel | GPL-2.0 kernel; MIT userspace variants [R] | No multipath; N tunnels still need a scheduler and reorder layer. Crypto reference only. |
| **glorytun** | Multipath UDP tunnel (C, POSIX) | BSD-2-Clause [R] | Linux/POSIX; no Windows client; reference for sequence/reorder/scheduler design. |
| **mud** | Multipath UDP library (C) | BSD-2-Clause [R] | Library, POSIX; reference only. |
| **MLVPN** | Multi-link VPN (C) | BSD-2-Clause [R] | Older, Linux-oriented; no Windows system-wide client. |
| **ZeroTier** | L2 overlay network with a controller | MPL-2.0 + nonfree source-available portions [R] | Overlay addressing, controller dependency, mixed license; not a simple NAT gateway. |
| **Speedify** | Commercial channel-bonding product | Proprietary | No source; reference for UX and feature expectations only. |
| **Shadowsocks-rust** | Proxy with per-interface outbound binding | MIT [R] | Not a multipath tunnel; useful reference for Windows/Linux interface binding. |

**Consequence:** Build our own protocol and client, borrow design ideas and small permissively licensed patterns, and do not copy GPL/MPL/nonfree code. The license audit in [TECH_STACK.md](TECH_STACK.md) records the details.

**Confidence:** High.

---

### RQ9 — What server architecture works locally and on a VPS without redesign?

**Answer: A Linux userspace daemon using TUN + UDP + nftables NAT, with the same binary and config in WSL2, Docker and a VPS.**

Design:

- UDP listener on `0.0.0.0:51820` (configurable).
- Session manager: Noise handshake, client allowlist, PSK, session table, path registry.
- Per-session replay window, reorder buffer, scheduler.
- TUN device `multilink0`, `10.77.0.1/24`, MTU 1400.
- nftables: IPv4 forwarding, masquerade on the egress interface, MSS clamping, no inbound forwarding to the tunnel.
- systemd unit with a restricted capability set.
- Metrics on `127.0.0.1:9100`; structured logs to journald.
- No custom kernel, no MPTCP, no OpenWrt.

Why this works locally:

- WSL2 Kali has `/dev/net/tun` and `ip tuntap` works (verified). The server can create a TUN device and NAT inside the WSL2 VM.
- The Windows client can reach the WSL2 VM over its virtual network. All paths share the Windows host's uplink, so local tests validate protocol, scheduling, reordering and NAT — **not** real path independence.
- Docker can run the same binary with `--cap-add=NET_ADMIN --device /dev/net/tun`.

Why it works on a VPS:

- A standard Linux VPS with a public IPv4, TUN and nftables is sufficient.
- The server's uplink is the aggregate bottleneck; capacity planning is a deployment concern, not an architecture change.
- The same config keys are used; only the endpoint, keys, interface names and firewall rules change.

**Consequence:** Build the server first in WSL2, then deploy the same artifact to a VPS in M5. Do not design around a router image or a custom kernel.

**Confidence:** High for the architecture; VPS behavior is unverified until M5.

---

### RQ10 — What security, privacy and licensing constraints shape the design?

**Answer: Use standard cryptography with mutual authentication and a required PSK; treat DNS/IPv6 leaks as release blockers; be explicit that the server sees plaintext; use only permissive licenses and follow Wintun's prebuilt-binary terms.**

Security:

- **Noise `IKpsk2`** gives mutual authentication, forward secrecy and identity hiding. The client pins the server static key; the server allowlists the client static key; a 32-byte PSK is required in v1. [D]
- **Replay protection** is mandatory: a 1024-bit sliding window, with the window updated only after successful AEAD decryption. [D]
- **Handshake DoS** is a real risk on a public UDP port. Rate-limit per source and globally, cap sessions/paths, and consider a stateless cookie in a future version. [D]
- **Server compromise** exposes plaintext, because the server is the tunnel exit. Minimize retention, do not log payloads, harden the host, and state this in the privacy documentation. [D]
- **Local key theft** is possible for an administrator or malware running as SYSTEM. DPAPI and ACLs raise the bar; they do not make the key unextractable. [D]
- **DNS leaks** are likely if the client only changes the Wintun DNS server. Windows may still use physical-interface DNS. A tunnel DNS proxy plus a firewall/NRPT/WFP rule is needed for strict no-leak behavior. [D][U]
- **IPv6 leaks** are likely if IPv6 is not carried and physical interfaces retain IPv6. v1 must either carry IPv6 or block it for tunneled traffic with explicit user consent. [D][U]
- **Traffic analysis** remains possible: the ISP sees UDP volumes/timing to the server; the server sees destinations and timing. MultiLink is not an anonymity network. [D]

Privacy:

- The server operator can see decrypted traffic, like a VPN exit. This must be disclosed before connection.
- Default logging must exclude payloads, keys, PSKs, DNS query contents and full private IPs where practical.
- Diagnostic bundles must be redacted and reviewed before sharing.
- No telemetry, no analytics, no account system in v1.

Licensing:

- Own code: **MIT OR Apache-2.0** (approved at G0).
- Wintun prebuilt DLL: custom permissive binary license; bundle unmodified, include the license, use only through the permitted API, do not reverse engineer or redistribute standalone.
- Wintun source: GPL-2.0; not used.
- Dependencies: MIT/Apache-2.0/BSD/ISC/WTFPL; no GPL-only linkage.
- OpenMPTCProuter (GPL-3.0), ZeroTier (MPL + nonfree), and other copyleft/nonfree code are references only.

**Consequence:** The security model is a conventional VPN exit plus multipath, not an anonymity system. The engineering effort goes into authenticated paths, replay/reorder safety, leak prevention and honest disclosure.

**Confidence:** High on the crypto and licensing direction; DNS/IPv6 leak behavior is unverified until M4.

---

## 4. Technology comparison

| Technology | Layer / model | Multipath | Windows client | Server | License | Maturity | Verdict |
|---|---|---|---|---|---|---|---|
| **MultiLink (proposed)** | L3 UDP tunnel + Wintun | Yes, per-packet | Native Rust | Linux TUN/NAT | MIT OR Apache-2.0 (selected at G0) | Does not exist yet | **Build** |
| WireGuard | L3 UDP tunnel | No | Yes | Yes | GPL-2.0 kernel; MIT userspace | Mature | Crypto reference; not multipath |
| MPTCP | L4 TCP extension | Yes, per-subflow | No native stack | Linux | GPL-2.0 kernel | Mature on Linux | Reject for Windows v1 |
| MP-QUIC (RFC 10069) | L4 QUIC extension | Yes, per-path | Possible via Rust | Possible via Rust | Permissive implementations | Very new | Reject for v1; monitor |
| SCTP-CMT | L4 SCTP extension | Yes | No practical stack | Linux | Varies | Niche | Reject |
| Plexo | L7 download acceleration | Multiple connections | Yes (app) | No | MIT | Active | Reference only |
| OpenMPTCProuter | OpenWrt + MPTCP proxy | Yes | No (router/VM) | Yes (router) | GPL-3.0 | Mature | Reference only |
| glorytun / mud | L3 UDP multipath | Yes | No | POSIX | BSD-2-Clause | Maintained | Reference design |
| MLVPN | L3 multi-link VPN | Yes | No | POSIX | BSD-2-Clause | Older | Reference only |
| ZeroTier | L2 overlay | Partial / resilience | Yes | Controller | MPL-2.0 + nonfree | Mature | Reject: overlay + license |
| Speedify | Commercial bonding | Yes | Yes | Commercial | Proprietary | Mature | Reference UX only |
| Windows NIC teaming | L2 | Same L2 only | Yes | N/A | Built-in | Mature | Not applicable |
| Windows route metrics | L3 | No | Yes | N/A | Built-in | Mature | Not applicable |
| SOCKS/HTTP proxy | L7 | No | Yes | Yes | Varies | Mature | Not system-wide |

---

## 5. Deep dives

### 5.1 Windows networking and per-path binding

**Adapter and route discovery.** `GetAdaptersAddresses` returns the adapter list with friendly name, description, interface type, operational status, addresses, gateways, DNS servers, interface metric and MTU. `GetIfEntry2` adds media connect state, link speed and byte/packet counters. `GetIpForwardTable2` returns the route table. `NotifyIpInterfaceChange` and `NotifyRouteChange2` provide change notifications. [D]

**Route selection.** Windows chooses a route using the destination, the source address (if bound), interface metrics and policy. A userspace process cannot simply "send via adapter 2" without either binding to an address on that adapter or setting an interface option. The documented `IP_UNICAST_IF` option exists specifically for multihomed computers. [D]

**Byte order trap.** `IP_UNICAST_IF` expects the interface index in **network byte order** when setting, but returns it in **host byte order** when getting. `IPV6_UNICAST_IF` uses host byte order both ways. Getting this wrong silently sends traffic out the wrong interface or fails with `WSAEINVAL`. [D]

**UDP ICMP behavior.** On Windows, a UDP socket can receive `WSAECONNRESET` when an ICMP port-unreachable arrives. For a long-lived tunnel socket, this is undesirable; `SIO_UDP_CONNRESET` is set to `FALSE`. [D]

**DNS.** `SetInterfaceDnsSettings` (Windows 10 build 19041+) can set per-interface DNS servers. It does not guarantee that all applications use them. Strict leak prevention needs a name resolution policy (NRPT) or a WFP/firewall rule. [D][U]

**Routing loop avoidance.** The tunnel's own UDP packets must not be routed into the tunnel. The design adds `/32` host routes to the server via each physical gateway, and binds each path socket to its physical interface. The `/1` routes (`0.0.0.0/1`, `128.0.0.0/1`) cover the rest of IPv4 without deleting the user's default route. [D]

**Crash cleanup.** Wintun removes an adapter created by `WintunCreateAdapter` when the last handle closes. That should remove routes on that interface, but DNS and firewall changes may persist. A journal plus startup reconciliation is required. [D][U]

**Strong host model caveat.** The exact interaction between overlapping private subnets, source address selection and `IP_UNICAST_IF` is not fully specified for every Windows build. It must be tested with the user's phones. This is the top Windows integration risk.

### 5.2 Wintun

- Layer 3 only. It carries IP packets, not Ethernet frames.
- The adapter has a name, a tunnel type and an optional requested GUID. A stable GUID avoids duplicate network location awareness entries. [D]
- `WintunCreateAdapter` requires administrator privileges. `WintunOpenAdapter` can open an existing adapter.
- `WintunStartSession` creates a ring buffer for packet I/O; capacity must be a power of two within documented bounds. [D]
- `WintunCloseAdapter` releases resources and removes an adapter created by `WintunCreateAdapter`. [D]
- The DLL is signed by WireGuard LLC. The prebuilt license permits distribution alongside software that uses only the permitted API; it prohibits modification, reverse engineering and standalone redistribution. [D]
- Wintun's README lists Windows 7–10. Windows 11 is not explicitly listed, but Wintun is the adapter used by WireGuard for Windows. This project must verify creation, packet I/O and removal on Windows 11 build 26200. [D][U]

### 5.3 WireGuard and Noise

WireGuard's handshake is based on Noise `IKpsk2` with X25519, ChaCha20-Poly1305 and BLAKE2s. It provides mutual authentication, forward secrecy and optional PSK. Its transport is a single UDP path with a fixed peer endpoint. [D]

MultiLink uses the same Noise pattern through `snow` because:

- It is a standard, well-reviewed construction.
- It supports a PSK, which is required in v1.
- `snow` exposes `set_receiving_nonce`, which allows the receiver to decrypt packets that arrive out of order. This is essential for multipath.
- It avoids inventing a handshake or a key schedule.

Differences from WireGuard:

- MultiLink has a session with multiple paths, not one peer endpoint.
- Every data packet carries a global session sequence number used for replay and reordering.
- Control messages (`PING`, `PATH_HELLO`, etc.) are inside the encrypted transport.
- The server has a session table and per-path state; WireGuard has a single peer state per interface.
- MultiLink does not implement WireGuard's cookie mechanism, timer state machine or allowed-IP routing. It has its own rate limits and path validation.

### 5.4 MPTCP

MPTCP (RFC 8684) adds multiple subflows to a TCP connection. Linux has a mature implementation with path managers and schedulers. It is excellent for TCP-only aggregation when both endpoints are Linux.

It does not solve MultiLink's problem because:

- Windows has no MPTCP stack.
- It is TCP-only; UDP and arbitrary IP traffic are not carried.
- A Windows client would need a kernel driver, a proxy, or a VM, each with major drawbacks.
- A proxy that terminates MPTCP at a Linux gateway still requires the Windows host to open multiple TCP connections over different interfaces, which is application-level, not system-wide.

MPTCP remains a useful comparison for path management and scheduler ideas, and the server could optionally use MPTCP to its upstream in a future version. It is not the v1 transport.

### 5.5 MP-QUIC

RFC 10069 defines multipath for QUIC with explicit path IDs, per-path packet number spaces and path management frames. It is a significant piece of engineering. The RFC does not define a scheduler; applications must choose how to distribute traffic. [D]

Why it is not v1:

- No mature Rust implementation with RFC 10069 support at research time. `quinn` is a strong single-path QUIC implementation; its public API does not expose multipath path management. [R][U]
- QUIC streams are reliable and ordered; an IP tunnel over streams would suffer head-of-line blocking and double retransmission. QUIC datagrams avoid that but add another layer and still need scheduling.
- Path validation, connection ID management, key phases and per-path congestion control are complex and easy to get wrong.
- The protocol would be harder to debug than a compact UDP header with a Noise payload.

Monitor: `quinn` releases, RFC 10069 interop events, and any production multipath QUIC deployment. Revisit for v2, not v1.

### 5.6 Multipath UDP designs: glorytun, mud, MLVPN

These projects validate the core design:

- Multiple UDP paths, one session.
- A global sequence number for reordering and loss measurement.
- A scheduler that distributes packets by path health/capacity.
- A bounded reorder buffer with a timeout.
- No tunnel-level retransmission for inner IP packets.

They are POSIX/C and do not provide a Windows client, Wintun integration, Noise handshake, or the UX/orchestration required here. Their code is not copied; their design lessons are.

Key lesson: **reordering is the enemy of TCP throughput.** A naive round-robin scheduler across paths with different RTTs causes spurious retransmits and collapses single-flow throughput. The scheduler must account for path delay and in-flight bytes, and the reorder timeout must be adaptive enough to avoid waiting for a lost packet but short enough to avoid adding latency.

### 5.7 Android USB tethering

Android USB tethering exposes a network function over USB. On Windows, the phone typically appears as an RNDIS or NCM adapter. [D][U]

Practical issues:

- **Duplicate subnets.** Two phones may both use `192.168.42.0/24`. Windows then has overlapping connected routes. Binding and `IP_UNICAST_IF` may resolve it, but this is not guaranteed. Field test required.
- **Concurrent Wi-Fi.** Some phones disable Wi-Fi when USB tethering is active, or the OEM/carrier restricts it. The user's desired topology (Wi-Fi + two USB tethers) depends on the phones.
- **Carrier policy.** Tethering may be blocked, throttled, or billed differently. MultiLink does not bypass this.
- **Driver stability.** RNDIS drivers can hang or reset; the client must treat the path as unreliable and recover.
- **Power and thermals.** Two phones charging and transmitting can throttle. Field tests should record battery/thermal behavior.
- **Address changes.** Reconnect may change the phone's tethering subnet or the host's interface index. Discovery must refresh.

### 5.8 Server design

The server is deliberately conventional:

- Linux TUN device, UDP socket, session/path manager, replay/reorder, scheduler, NAT.
- No custom kernel module, no MPTCP, no DPDK, no eBPF requirement.
- nftables for NAT and forwarding; systemd for supervision.
- Prometheus metrics on localhost; JSON status for the CLI.
- Same binary in WSL2, Docker and VPS.

The main performance questions are:

- Can one Tokio task/UDP socket handle the target throughput? If not, use multiple sockets/worker threads or `recvmmsg`.
- Is ChaCha20-Poly1305 fast enough at 200 Mbps? Almost certainly on modern x86_64, but measure.
- Does the TUN read/write path add unacceptable latency? Measure with `iperf3` and packet captures.
- Is the server's uplink the bottleneck? In real deployments, usually yes.

### 5.9 Security, privacy and legal constraints

- **Trust model:** the server is a trusted exit. It decrypts traffic and forwards it. It can see destinations, ports, timing and payloads. This is the same trust model as a VPN provider.
- **No anonymity:** MultiLink does not hide the client's IP from the server, does not mix traffic, and does not provide censorship circumvention. The ISP can see UDP traffic to the server; DPI may identify it.
- **Key protection:** client private key with DPAPI; server private key with `0600` permissions and disk encryption; PSK distributed out of band; no keys in logs.
- **Leak prevention:** DNS and IPv6 are the two classic leaks. v1 must either carry them or block them, and must test the behavior.
- **Rate limits:** public UDP services are scanned and abused. Handshake rate limits, session caps, path caps and idle timeouts are mandatory.
- **Legal:** carrier tethering terms, server jurisdiction, export controls, and privacy law. The documentation must not promise anonymity or legality in restricted jurisdictions.

### 5.10 Licensing

The selected permissive license (MIT OR Apache-2.0) is compatible with the chosen dependencies and the Wintun prebuilt-binary license. The main constraints:

- Wintun DLL: unmodified, bundled with license, used only through the permitted API, no standalone redistribution.
- No GPL-only linkage. OpenMPTCProuter (GPL-3.0) and the WireGuard kernel driver (GPL-2.0) are not linked.
- ZeroTier's nonfree portions and MPL-2.0 core are not used.
- `tun` is WTFPL; permissive but unusual, so it is recorded in the license audit.
- A `THIRD_PARTY_NOTICES.md` and `cargo-deny` allowlist are required before release.

---

## 6. What we will reuse, and what we will not

| Source | Reuse | Do not reuse |
|---|---|---|
| Wintun | Official signed DLL, documented API, adapter lifecycle | Source code (GPL-2.0), modifications, reverse engineering |
| `wintun-bindings` | MIT Rust wrapper, signature-verification feature | Any assumption that it handles routing/DNS |
| Noise / `snow` | Standard handshake and transport primitives | Custom crypto, ad-hoc handshake |
| WireGuard paper | Noise pattern, PSK rationale, timer/keepalive lessons | Single-path transport, kernel code |
| glorytun / mud | Sequence/reorder/scheduler design lessons | C code, POSIX assumptions |
| MPTCP / MP-QUIC RFCs | Path management and validation lessons | v1 transport |
| Plexo | Windows interface binding/UI reference | Application-level download model |
| OpenMPTCProuter | Deployment/failover lessons | OpenWrt/GPLv3 code |
| ZeroTier | Overlay/control-plane lessons | License, overlay architecture |
| shadowsocks-rust | Per-interface binding reference | Proxy architecture |

---

## 7. Risks identified by research

| Risk | Likelihood | Impact | Mitigation | Verification |
|---|---|---|---|---|
| Duplicate Android tether subnets break per-path routing | Medium | High | Bind + `IP_UNICAST_IF` + host routes; test both phones; document limitation | M1/M5 field test |
| Windows 11 build 26200 Wintun incompatibility | Low | High | Use official signed DLL; test create/close/packet I/O early in M4 | M4 privileged test |
| DNS leaks around the tunnel | High if not addressed | High (privacy) | Tunnel DNS proxy + NRPT/firewall/WFP; test with local resolver and packet capture | M4 |
| IPv6 leaks around an IPv4-only tunnel | High if not addressed | High (privacy) | Carry IPv6 later or block it with consent; test `curl -6` and capture | M4 |
| Reordering collapses TCP throughput | Medium | High | Delay-aware WDRR, in-flight caps, bounded reorder timeout, flow affinity later | M2/M3 simulation, M5 field |
| Server uplink is the bottleneck | High in real life | Medium | Document capacity; choose VPS with enough bandwidth; measure | M5 |
| Handshake DoS on public UDP | Medium | Medium | Rate limits, session caps, future cookie | M3/M7 security tests |
| Carrier blocks tethering | Medium | High for affected users | Detect and report; do not bypass; document unsupported cases | M5 |
| Wintun cleanup leaves broken routes/DNS | Medium | High | Journal + startup reconciliation + crash tests | M4 |
| License incompatibility discovered late | Low | High | `cargo-deny` from day one; license audit; Wintun terms review | CI |
| No real VPS/independent paths in M0–M4 | Certain | Medium | Label local tests as simulated/shared-uplink; defer real claims to M5 | M5 |

---

## 8. Open research questions

1. Do the user's two phones expose duplicate tethering subnets, and can Windows route to both simultaneously with `IP_UNICAST_IF`?
2. Does Wintun 0.14.1 create, pass packets and remove cleanly on Windows 11 build 26200?
3. Is a tunnel DNS proxy plus interface DNS sufficient, or is an NRPT/WFP rule required for no-leak behavior?
4. What is the best IPv6 v1 policy: carry it, block it, or document it as unsupported?
5. How much does per-packet scheduling hurt single-flow TCP on 5G paths with 50–150 ms RTT?
6. Is flow affinity required in v1, or can delay-aware WDRR meet the throughput target?
7. What is the real throughput ceiling of one Tokio UDP socket + TUN on the target VPS?
8. Does the server need multiple UDP sockets/worker threads to scale beyond 200 Mbps?
9. Can the two phones sustain simultaneous USB tethering without thermal/power throttling?
10. What is the actual carrier/VPS cost and bandwidth budget for M5?

---

## 9. Sources

All sources accessed **2026-11-24**.

### Microsoft / Windows

- `GetAdaptersAddresses`: <https://learn.microsoft.com/en-us/windows/win32/api/iphlpapi/nf-iphlpapi-getadaptersaddresses>
- `GetIfEntry2`: <https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-getifentry2>
- `GetIpForwardTable2`: <https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-getipforwardtable2>
- `CreateIpForwardEntry2`: <https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-createipforwardentry2>
- `NotifyIpInterfaceChange`: <https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-notifyipinterfacechange>
- `NotifyRouteChange2`: <https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-notifyroutechange2>
- `SetInterfaceDnsSettings`: <https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-setinterfacednssettings>
- IPPROTO_IP socket options (`IP_UNICAST_IF`, `IP_DONTFRAGMENT`): <https://learn.microsoft.com/en-us/windows/win32/winsock/ipproto-ip-socket-options>
- IPPROTO_IPV6 socket options (`IPV6_UNICAST_IF`, `IPV6_DONTFRAG`): <https://learn.microsoft.com/en-us/windows/win32/winsock/ipproto-ipv6-socket-options>
- Winsock IOCTLs (`SIO_UDP_CONNRESET`): <https://learn.microsoft.com/en-us/windows/win32/winsock/winsock-ioctls>
- Wintun: <https://www.wintun.net/>
- Wintun source mirror: <https://github.com/WireGuard/wintun>
- `wintun-bindings`: <https://github.com/tun2proxy/wintun-bindings>
- WireGuard for Windows: <https://github.com/WireGuard/wireguard-windows>

### Specifications and cryptography

- Noise Protocol Framework: <https://noiseprotocol.org/noise.html>
- WireGuard paper: <https://www.wireguard.com/papers/wireguard.pdf>
- `snow`: <https://github.com/mcginty/snow>
- MPTCP RFC 8684: <https://www.rfc-editor.org/rfc/rfc8684.html>
- MP-QUIC RFC 10069: <https://www.rfc-editor.org/rfc/rfc10069.html>
- QUIC datagrams RFC 9221: <https://www.rfc-editor.org/rfc/rfc9221.html>

### Projects and licenses

- Plexo: <https://github.com/anmolkapil/plexo>
- OpenMPTCProuter: <https://github.com/Ysurac/openmptcprouter>
- glorytun: <https://github.com/angt/glorytun>
- mud: <https://github.com/angt/mud>
- MLVPN: <https://github.com/zehome/MLVPN>
- ZeroTier One: <https://github.com/zerotier/ZeroTierOne>
- Shadowsocks-rust: <https://github.com/shadowsocks/shadowsocks-rust>
- Quinn: <https://github.com/quinn-rs/quinn>
- boringtun: <https://github.com/cloudflare/boringtun>
- Speedify (commercial reference): <https://speedify.com/>

### Android

- Google Android Help, "Share a mobile connection by hotspot or tethering": <https://support.google.com/android/answer/9059108>

---

## 10. What remains unverified

The following are explicitly **not** verified and must not be presented as working features:

- Wintun adapter creation, packet I/O and removal on Windows 11 build 26200.
- Per-path UDP egress through two Android USB tethers, especially with duplicate subnets.
- Android OEM/carrier behavior for simultaneous Wi-Fi + USB tethering.
- DNS and IPv6 leak behavior under the planned client.
- Real internet aggregation throughput, latency and failover with independent paths.
- VPS deployment, firewall behavior and server capacity.
- Any performance number beyond API documentation and design targets.

These are tracked in [PROJECT_STATE.md](PROJECT_STATE.md) and become milestone exit criteria in [MILESTONES.md](MILESTONES.md).
