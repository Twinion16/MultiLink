# THREAT MODEL — MultiLink

**Status:** Milestone 0 approved (G0); living document
**Last updated:** 2026-12-22
**Method:** Asset/trust-boundary analysis plus a STRIDE-style threat catalog.
**Important:** As of 2026-12-22 only the read-only M1 discovery/doctor/probe implementation exists; the tunnel, Wintun integration, service, server and UI do not. Every mitigation below is a **design requirement**, not a verified control, unless a test/evidence reference says otherwise. The threat model must be revisited after each milestone.

---

## 1. Scope and assumptions

### 1.1 In scope

- The Windows client: discovery, Wintun adapter, route/DNS changes, service, CLI, desktop UI, local IPC, key storage.
- The MultiLink protocol: handshake, transport encryption, replay protection, reordering, path management, scheduling.
- The Linux aggregation server: UDP listener, TUN, NAT, session/path management, metrics, logs, deployment.
- The build and release pipeline: dependencies, Wintun DLL, installers, update path.
- The user's network configuration and availability.

### 1.2 Out of scope

- Security of the user's applications, operating system, phone firmware, USB drivers or carrier network.
- Anonymity, censorship circumvention, or resistance to a global adversary.
- Protection against a compromised server operator who is determined to surveil users. The server is a trusted exit by design.
- Multi-tenant isolation in v1 (the server is single-tenant by default; multi-tenant is a later decision).
- Legal compliance in every jurisdiction. The documentation states constraints; it is not legal advice.
- Denial of service by an adversary with enough bandwidth to saturate the user's links or the server's uplink.

### 1.3 Assumptions

1. The user's Windows installation is not already compromised by malware running as SYSTEM.
2. The user obtains the client binary and Wintun DLL from a trusted release channel.
3. The server host is administered by the user or a trusted operator, with SSH key-only access and timely updates.
4. The server's static private key and the PSK are generated with a CSPRNG and distributed out of band.
5. The client's clock is within ±120 seconds of real time for handshake freshness. Established sessions use monotonic timers.
6. The user understands that the server can see decrypted traffic, like a VPN exit.
7. The user has the right to use the connections and tethering features involved.

---

## 2. System model and trust boundaries

```mermaid
flowchart TB
  subgraph HOST["Windows 11 host"]
    APP["Applications"] -->|IP packets| TUN["Wintun adapter"]
    TUN --> CORE["multilink client core"]
    UI["Desktop UI / CLI<br/>standard user"] -->|named pipe| SVC["multilinkd<br/>LocalSystem"]
    SVC --> CORE
    CFG["Config + DPAPI secrets<br/>ACL-protected"] --> SVC
    CORE -->|UDP path 0| NIC0["Wi-Fi"]
    CORE -->|UDP path 1| NIC1["USB tether A"]
    CORE -->|UDP path 2| NIC2["USB tether B"]
  end

  NIC0 --> NET["Untrusted internet"]
  NIC1 --> NET
  NIC2 --> NET
  NET -->|UDP 51820| SRV["Linux aggregation server<br/>trusted exit"]
  SRV --> TUNS["TUN multilink0"]
  TUNS --> NAT["nftables NAT"]
  NAT --> NET2["Internet"]
  SRV --> LOG["Logs / metrics<br/>localhost by default"]

  BROWSER["Build + release pipeline<br/>dependencies, Wintun DLL"] -.->|supply chain| HOST
  BROWSER -.->|supply chain| SRV

  classDef untrusted fill:#fee,stroke:#c00;
  class NET,NET2 untrusted;
```

### 2.1 Trust boundaries

| Boundary | What crosses it | Trust assumption |
|---|---|---|
| B1: Application ↔ Wintun | Arbitrary IP packets | Applications are untrusted; the client must parse defensively. |
| B2: Client ↔ Internet | Encrypted UDP datagrams | The network is untrusted; packets can be read, dropped, reordered, duplicated or injected. |
| B3: Internet ↔ Server | Encrypted UDP datagrams | Same as B2; the server is publicly reachable. |
| B4: Server ↔ Internet | Decrypted IP packets after NAT | The server is a trusted exit; the upstream is untrusted. |
| B5: UI/CLI ↔ Service | Control commands, status, logs | The UI is unprivileged; the IPC endpoint must be ACL-restricted and validate every command. |
| B6: Config/secrets ↔ Service | Keys, PSK, settings | Files are protected by ACLs and DPAPI; local administrators can still access them. |
| B7: Build/release ↔ User | Binaries, DLL, installer | Supply chain is trusted only after signature/hash verification. |
| B8: Server host ↔ VPS provider | VM, disk, network | The provider is honest-but-curious at best; disk encryption and minimal retention reduce exposure. |

---

## 3. Assets

| ID | Asset | Why it matters | Classification |
|---|---|---|---|
| A1 | Plaintext traffic | Contents of user communications | Confidential |
| A2 | Client static private key | Authenticates the client to the server | Secret |
| A3 | Pre-shared key (PSK) | Second authentication factor; binds deployment | Secret |
| A4 | Server static private key | Authenticates the server to clients | Secret |
| A5 | Session keys | Protect data plane traffic | Secret, ephemeral |
| A6 | Config and credentials | Server endpoint, allowlist, paths, tokens | Sensitive |
| A7 | Metadata | Source/destination IPs, ports, timing, volumes | Sensitive |
| A8 | Availability | User's internet access and tunnel uptime | Critical |
| A9 | Host network state | Routes, DNS, firewall, adapter configuration | Critical |
| A10 | Client binary integrity | Prevents code execution as SYSTEM | Critical |
| A11 | Server host integrity | Prevents plaintext exposure and abuse | Critical |
| A12 | User trust / privacy | Honest disclosure of what the server sees | Reputational |

---

## 4. Security objectives

| Objective | Meaning | Primary requirements |
|---|---|---|
| Confidentiality | Only the client and server can read tunnel payloads. | Noise AEAD, key protection, no plaintext fallback |
| Integrity | Modified packets are rejected; configuration is validated. | AEAD, replay window, schema validation |
| Authenticity | The client knows it is talking to the pinned server; the server knows the client. | Noise IK, pinned server key, client allowlist, PSK |
| Availability | One path failure does not break the session; crashes do not break the host's internet. | Path health, failover, crash cleanup, rollback |
| Privacy | DNS/IPv6 do not leak around the tunnel; logs do not contain secrets or payloads. | DNS policy, IPv6 policy, redaction, minimal retention |
| Safety | The client never silently destroys the user's network configuration. | Dry-run, consent, journal, reconciliation |
| Accountability | The user can see what the client is doing and why. | Status, diagnostics, evidence in JSON |

---

## 5. Adversaries

| ID | Adversary | Capabilities | Goals |
|---|---|---|---|
| ADV-1 | Passive network observer (ISP, Wi-Fi operator) | Read packets, timing, volumes; DPI | Learn traffic patterns; block or throttle |
| ADV-2 | Active network attacker (rogue AP, MITM) | Inject, drop, modify, replay, redirect | Impersonate server, downgrade, steal data |
| ADV-3 | Malicious/compromised server operator | Read decrypted traffic, modify forwarding, log | Surveil, inject, deny service |
| ADV-4 | Local unprivileged user | Run processes, read world-readable files, connect to IPC | Escalate privilege, reconfigure tunnel, read secrets |
| ADV-5 | Local administrator / SYSTEM malware | Read DPAPI machine secrets, modify binaries, change routes | Full compromise |
| ADV-6 | Unauthorized remote client | Send UDP packets, attempt handshakes | Use the server as an open relay, exhaust resources |
| ADV-7 | DoS attacker | Flood UDP, spoof sources, exhaust sessions/paths | Take the server or client offline |
| ADV-8 | Supply-chain attacker | Compromise a dependency, build script or release artifact | Execute code, steal keys |
| ADV-9 | Physical attacker | Access the laptop or server disk | Steal keys, read data |
| ADV-10 | Carrier / legal actor | Block tethering, throttle, inspect, demand data | Enforce policy; obtain information |
| ADV-11 | Honest-but-curious VPS provider | Read VM disk/network metadata, snapshot | Learn metadata; access plaintext if disk unencrypted |

---

## 6. Attack surface inventory

| Surface | Exposure | Notes |
|---|---|---|
| UDP `51820` | Public internet | Handshake, control, data; rate-limited; unauthenticated packets dropped |
| Wintun packet input | Local applications | Arbitrary IP packets; parser must handle malformed/oversized input |
| Named pipe IPC | Local users | ACL-restricted; command allowlist; length limits |
| CLI arguments | Local users | No secrets on the command line; config path validation |
| Config files | Local users/admins | Schema validation; no command execution; secrets separate |
| Wintun DLL | Local file system | Authenticode + pinned SHA-256; protected directory |
| Server TUN/NAT | Local root/capabilities | Setup script with confirmation; no implicit firewall changes |
| Server SSH | Public internet | Key-only, firewall, rate limiting, updates |
| Metrics endpoint | Localhost by default | No auth in v1; must not be exposed publicly |
| Logs/diagnostic bundles | Local files | Redaction; no payloads/keys; user-initiated export |
| Build pipeline | Developer/CI | Pinned dependencies, `cargo-deny`, `cargo-audit`, signed releases |
| Installer/updater | User machine | Signature verification; future update channel |

---

## 7. Threat catalog

Likelihood and impact are qualitative. "Residual" is what remains after the planned mitigations.

### 7.1 Network and protocol threats

| ID | STRIDE | Scenario | Impact | Likelihood | Planned mitigation | Residual | Verify |
|---|---|---|---|---|---|---|---|
| T-01 | Information disclosure | Passive observer reads tunnel packets. | Payload confidentiality lost if crypto broken. | Medium | Noise AEAD; ChaCha20-Poly1305; no plaintext fallback; keys never reused. | Metadata (IPs, timing, volumes) remains visible. | M2 crypto tests, M7 review |
| T-02 | Spoofing / Tampering | Active attacker impersonates the server or modifies handshake. | Traffic interception or denial. | Medium | Client pins server static key; Noise IK authentication; PSK; reject unknown keys. | A compromised client config can pin the wrong key. | M2 handshake tests |
| T-03 | Tampering / Replay | Attacker replays or duplicates valid packets. | Duplicate delivery, state confusion, amplification. | High | 1024-bit replay window; nonce per packet; window updated only after AEAD success; duplicates dropped. | Packets older than the window are dropped, not detected as attacks. | M2 replay tests, fuzzing |
| T-04 | Denial of service | Handshake flood or spoofed source flood exhausts CPU/state. | Server unavailable. | High on public UDP | Per-source and global handshake rate limits; session/path caps; no state until valid INIT; future stateless cookie. | A large botnet can still saturate the uplink. | M3 load tests, M7 |
| T-05 | Spoofing | Attacker hijacks a path after NAT rebind. | Traffic diversion or drop. | Medium | Path endpoint updates only after AEAD authentication; session/path IDs; replay window. | On-path attacker can drop traffic (DoS) but not decrypt. | M2/M3 tests |
| T-06 | Spoofing | An attacker delivers a fresh encrypted HELLO first from a different address. | Traffic steering or denial of setup. | Medium | Require an authenticated response to a random challenge from the candidate IP and port before installing it. Keep the active route and limit replies to 3× received bytes. | A copied HELLO can block a new path. A two-way relay can remain on path. | ADR-0045, engine sessions and address tests |
| T-07 | Information disclosure | Server or VPS is compromised. | Plaintext traffic and metadata exposed. | Medium | Trusted-exit disclosure; minimal retention; no payload logs; host hardening; disk encryption; least privilege. | Server compromise is a total confidentiality loss for traffic through it. | M5/M7 deployment review |
| T-08 | Information disclosure | Local attacker steals client private key/PSK. | Impersonation of the client; decryption of past sessions if keys retained. | Medium | DPAPI machine scope; ACL-protected files; zeroize; no logs; least privilege. | Local admin/SYSTEM malware can extract keys. | M4 security test |
| T-09 | Elevation of privilege | Unprivileged user talks to the service pipe and reconfigures the tunnel. | Traffic redirection, denial, key access. | Medium | Pipe ACL; command allowlist; input validation; no arbitrary paths/commands; audit log. | A user in the allowed group can reconfigure the tunnel by design. | M4 IPC tests |
| T-10 | Information disclosure | DNS queries bypass the tunnel. | Browsing history/metadata leak to ISP. | High if unaddressed | Tunnel DNS proxy; per-interface DNS; NRPT/firewall/WFP rule; test with packet capture. | Some apps may use hard-coded DNS/DoH; document. | M4 leak tests |
| T-11 | Information disclosure | IPv6 traffic bypasses an IPv4-only tunnel. | Direct IPv6 connections leak. | High if unaddressed | Carry IPv6 or block it with consent; disable IPv6 on Wintun; firewall/WFP rule; test. | Blocking IPv6 can break IPv6-only apps; user choice required. | M4 leak tests |
| T-12 | Denial of service / Safety | Route loop or wrong interface sends tunnel traffic into Wintun. | Total loss of connectivity. | Medium | `/1` routes; `/32` host routes to server; bind sockets; `GetBestInterfaceEx` verification; dry-run; rollback. | A Windows network stack bug or third-party VPN can still interfere. | M4 route tests |
| T-13 | Safety | Crash/forced kill leaves stale routes/DNS. | Host loses internet or leaks. | Medium | Wintun handle close removes adapter; journal; startup reconciliation; crash tests. | Some DNS/firewall state may persist if the process is killed at the wrong moment. | M4 crash tests |
| T-14 | Tampering | Malicious/accidental config disables encryption or points to a rogue server. | Interception or outage. | Medium | Schema validation; pinned server key; PSK required; no plaintext mode; config file ACL. | A user with admin can intentionally misconfigure. | M1/M4 tests |
| T-15 | Tampering | Dependency/build-script compromise. | Code execution as developer or SYSTEM. | Medium | `Cargo.lock`; `cargo-deny`; `cargo-audit`; no build-time downloads; vendored Wintun; review. | A novel supply-chain attack can still succeed. | CI + M7 review |
| T-16 | Tampering | Wintun DLL replaced with a malicious DLL. | Kernel-level compromise. | Medium | Authenticode verification; pinned SHA-256; protected install directory; release signing. | A local admin can replace both DLL and verifier. | M4/M7 |
| T-17 | Information disclosure | Logs/diagnostic bundle contain keys, PSKs, payloads or private IPs. | Secret leakage. | Medium | Redaction; no payload logging; secret types; privacy mode; review before export. | Crash dumps/OS telemetry are outside our control. | M4/M7 |
| T-18 | Information disclosure | Traffic correlation by ISP/server. | Metadata inference. | High | Document; minimize retention; no anonymity claim; privacy mode. | Fundamental to a VPN exit; cannot be eliminated. | Documentation review |
| T-19 | Information disclosure / Tampering | Multi-tenant server leaks data between sessions. | Cross-client exposure. | Low in v1 (single-tenant) | v1 single-tenant; per-session keys; session IDs; no shared buffers. | Future multi-tenant design needs a new review. | M5/M7 |
| T-20 | Denial of service | Memory/CPU exhaustion via reorder buffer, sessions, paths, logs. | Server/client crash or slowdown. | Medium | Bounded buffers; max sessions/paths; timeouts; rate limits; backpressure; metrics/alerts. | A sustained flood can still degrade service. | M3/M7 load tests |
| T-21 | Denial of service / Legal | Carrier blocks/throttles tethering or UDP. | Path unusable; user confusion. | Medium | Detect and report; per-path failover; documentation; no bypass. | Carrier policy can make the product unusable on some plans. | M5 field test |
| T-22 | Tampering | Malicious update replaces the client. | Full compromise. | Medium | Signed releases; HTTPS; signature verification; rollback; future update framework. | Key compromise of the signing key is catastrophic. | M7 |
| T-23 | Information disclosure | Physical access to laptop/server disk. | Key/data theft. | Medium | DPAPI; disk encryption; lock screen; server disk encryption; key rotation. | Offline attacks on an unlocked device are out of scope. | M5/M7 |
| T-24 | Spoofing | Rogue Wi-Fi/captive portal intercepts traffic. | Phishing, blocked handshake, metadata. | Medium | Noise authentication fails closed; no auto-connect to open Wi-Fi; user warnings. | Captive portals can still block the tunnel. | M4/M5 |
| T-25 | Information disclosure / Abuse | Server SSH or metrics endpoint exposed. | Host compromise or reconnaissance. | Medium | Key-only SSH; firewall; localhost metrics; updates; fail2ban optional. | Misconfiguration by the operator. | M5 deployment review |
| T-26 | Denial of service | MTU black hole or fragmentation. | Stalled connections. | Medium | PMTU probes; DF; fallback 1280; MSS clamp; clear errors. | Some paths may still black-hole large packets. | M2/M5 |
| T-27 | Denial of service | Reorder buffer memory exhaustion. | Client/server OOM. | Medium | 4096-packet/32 MB cap; timeout; drop oldest gap; metrics. | A very high-BDP path may hit the cap. | M2/M3 tests |
| T-28 | Tampering | Forged feedback manipulates scheduler. | Poor path selection or starvation. | Low | Feedback is inside AEAD; only session peers can send; validate ranges. | A malicious peer can lie about its own path; it only harms itself. | M2 tests |
| T-29 | Tampering | Downgrade to no encryption or weaker parameters. | Confidentiality loss. | Low | No negotiation of crypto suite in v1; fixed Noise pattern; fail closed. | A future version must preserve this. | M2/M7 |
| T-30 | Information disclosure | Server static key compromise. | Server impersonation; past session decryption? | Low | Key on server only; `0600`; disk encryption; rotation; client pin update. | Past sessions with forward secrecy remain protected; future sessions are not. | M5/M7 |

### 7.2 Windows-specific threats

| ID | Scenario | Mitigation | Residual |
|---|---|---|---|
| W-01 | Malicious app sends malformed IP packets to Wintun. | Defensive parsing; length checks; fuzz the packet path; drop invalid packets. | Kernel/network stack bugs remain. |
| W-02 | Another VPN or firewall filter overrides interface selection. | Detect conflicts; show diagnostics; document unsupported combinations. | Coexistence with arbitrary VPNs is not guaranteed. |
| W-03 | Windows Update resets adapter/route/DNS state. | Notifications; reconciliation; re-apply only with consent. | A reboot may require reconnect. |
| W-04 | User unplugs a phone during a transfer. | Path health; failover; reconnect; no session teardown. | In-flight packets on that path are lost. |
| W-05 | Duplicate tether subnets confuse routing. | Bind + `IP_UNICAST_IF`; host routes; field test; document limitation. | May be unsupported on some Windows builds/devices. |
| W-06 | Service runs as LocalSystem and is compromised via IPC. | Narrow IPC API; ACL; input validation; no shell; audit. | A service compromise is SYSTEM compromise. |
| W-07 | DPAPI machine key accessible to any admin. | ACL; least privilege; disk encryption; key rotation. | Local admin can decrypt. |
| W-08 | Wintun driver bug/BSOD. | Official signed DLL; no modification; test build 26200; rollback. | Third-party driver risk remains. |
| W-09 | DNS cache/negative cache keeps using old servers after disconnect. | Flush DNS on connect/disconnect; restore settings; test. | Some apps cache resolutions. |
| W-10 | IPv6-only app bypasses IPv4 tunnel. | Carry/block IPv6; test. | User may disable leak protection. |

### 7.3 Server-specific threats

| ID | Scenario | Mitigation | Residual |
|---|---|---|---|
| S-01 | Open UDP relay abused by unauthorized clients. | Client allowlist; PSK; session caps; rate limits; no forwarding for unauthenticated sessions. | A compromised authorized client can still relay. |
| S-02 | NAT misconfiguration exposes the tunnel subnet or host. | Setup script with confirmation; default-deny forward; no inbound to tunnel; review. | Operator error. |
| S-03 | Metrics endpoint exposed. | Bind `127.0.0.1`; firewall; document. | Misconfiguration. |
| S-04 | Logs retain client IPs/traffic metadata. | Minimal retention; privacy mode; access control; rotation. | Legal retention requirements may override. |
| S-05 | Container escape / host compromise. | systemd sandbox; minimal image; no privileged container; updates. | Kernel/host vulnerabilities. |
| S-06 | Session table exhaustion. | Max sessions; idle timeout; rate limits; monitoring. | Large-scale DoS. |
| S-07 | TUN/NAT packet leak between clients. | Per-session keys; no shared TUN queues; single-tenant v1. | Multi-tenant needs review. |
| S-08 | Server disk snapshot exposes keys. | Disk encryption; key file permissions; no keys in swap (best effort). | Provider with hypervisor access. |

---

## 8. Protocol-specific analysis

### 8.1 Handshake

- **Pattern:** `Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s`. The client knows the server's static public key; the server knows the client's static public key and a 32-byte PSK.
- **Authentication:** The server verifies the client's static key against an allowlist **after** the Noise handshake. The `key_id` field is only a lookup hint and is not trusted.
- **Freshness:** The client includes a wall-clock timestamp; the server rejects outside ±120 s. Noise ephemeral keys provide freshness even if the timestamp is replayed.
- **Downgrade:** v1 has one protocol version and one crypto suite. Unknown versions are dropped. There is no negotiation to downgrade.
- **DoS:** The server keeps no handshake state until a valid INIT arrives. Rate limits cap per-source and global handshakes. A stateless cookie is a future hardening step.

### 8.2 Transport

- Each direction has its own Noise `TransportState` and nonce counter.
- The receiver calls `set_receiving_nonce(seq)` before decryption, so out-of-order packets can be decrypted.
- The replay window is separate from the nonce. A packet with a valid AEAD tag but an old/duplicate sequence number is dropped.
- The clear header (`session_id`, `seq`) is not separately authenticated. Tampering causes AEAD failure or selects the wrong session. This is a DoS vector, not a forgery vector. A future version may add a header MAC.
- There is no tunnel-level retransmission. TCP inside the tunnel recovers loss; UDP applications tolerate it. This avoids a second reliability layer and reduces latency.

### 8.3 Path management

- Authentication proves who sent a HELLO. The challenge checks return reachability at its observed address. Bind the proof to the session, path ID, endpoint, token and five-second lifetime. Keep the old path and login until proof succeeds.
- An attacker who wins the first-packet race can occupy a new path's only candidate slot. Five seconds can exceed the client's setup budget. An existing endpoint can refresh directly during that window. A two-way relay can forward the proof and disrupt availability, while payloads remain encrypted.
- A candidate can trigger one 58-byte challenge per fresh HELLO at most every 250 ms. The engine caps pre-validation traffic at three times received bytes. A refusal sends one 80-byte ACK without allocating a path. Invalid proofs cannot renew a pending login or take its route.
- A path is bound to a `path_id` (0–7) and a server-observed source address.
- NAT rebinding is handled by re-registering the same `path_id` from the new address after authentication.
- A path becomes `Suspect` after 2 missed 1-second heartbeats (removed from scheduling) and `Dead` after 3. Recovery requires 2 consecutive successes.
- Path limits (8 per session) and session limits (16 by default) bound state.

### 8.4 Reordering and replay

- The replay window is 1024 packets. A forged high `seq` must not advance the window until decryption succeeds.
- The reorder buffer is bounded (4096 packets / 32 MB) and times out after 5 ms by default (max 64 ms). Late packets after a skip are dropped.
- Control packets are processed immediately and are not delayed by the data reorder buffer.

### 8.5 Scheduling

- WDRR with weights based on measured capacity and health; per-path token bucket; in-flight cap of roughly 2×BDP.
- Weight is reduced when queue delay exceeds `min_rtt + 100 ms` or loss exceeds 20%.
- Dead/Suspect paths are removed from scheduling; they are probed in the background.
- Redundant mode duplicates a packet on N paths. The datagram must be encrypted **once** and cloned; never encrypt two different plaintexts under the same nonce.

---

## 9. Windows-specific analysis

### 9.1 Privilege model

- Discovery is read-only and unprivileged.
- Wintun creation, route changes, DNS changes and firewall rules require administrator/LocalSystem.
- The service runs as LocalSystem and exposes a narrow named-pipe API.
- The UI/CLI run as the user and never hold network-configuration privileges.

**Risk:** a LocalSystem service is a high-value target. The IPC API must be minimal, validate every input, avoid shelling out, and never expose raw key material. The service should not accept arbitrary file paths or commands from the UI.

### 9.2 Route and DNS changes

- Use `0.0.0.0/1` and `128.0.0.0/1` instead of replacing the default route. This preserves the user's default route and makes rollback easier.
- Add `/32` host routes to the server via each physical gateway to prevent loops.
- Record every change in a journal before applying it.
- On disconnect or startup reconciliation, remove only MultiLink-owned changes.
- Use `SetInterfaceDnsSettings` for per-interface DNS; do not silently rewrite global DNS.
- Test crash recovery, reboot, sleep/resume and Windows Update.

### 9.3 DNS and IPv6 leaks

- Setting Wintun's DNS server is not sufficient for strict leak prevention. Windows may still use physical-interface DNS.
- Planned v1 policy: tunnel DNS proxy plus an NRPT/firewall/WFP rule that forces DNS through the tunnel. The exact mechanism is decided in M4 after testing.
- IPv6: either carry it (future) or block it for tunneled traffic with explicit consent. An IPv4-only tunnel with unblocked IPv6 is a leak.
- Both behaviors must be tested with packet capture, not assumed.

### 9.4 Wintun and driver risk

- Wintun is a kernel driver. A vulnerability in it is a kernel vulnerability.
- Use the official signed DLL, verify the hash, do not modify it, and keep it updated.
- Test adapter creation/removal on build 26200 before relying on crash cleanup.

### 9.5 Local IPC

- Only administrators and the user who installed MultiLink (matched by SID) can open the named pipe, and not over the network (ADR-0055).
- A program that runs as this user can connect and disconnect. It cannot change keys, the server, DNS or security settings.
- Length-prefixed JSON messages with a maximum size.
- Command allowlist: status, plan, connect, disconnect.
- No arbitrary config paths, no shell commands, no secret retrieval.
- The client checks who owns the pipe, so another program cannot pose as the service.
- Rate-limit and audit control commands.

---

## 10. Server-specific analysis

- **Public UDP exposure:** the server will be scanned. Rate limits, session caps and allowlists are mandatory.
- **NAT:** masquerade only the tunnel subnet; do not forward inbound traffic to the tunnel; clamp MSS.
- **SSH:** key-only, firewall-restricted, updated; no password login.
- **Metrics:** localhost by default; if exposed, require authentication and TLS.
- **Logs:** no payloads, no keys, minimal metadata retention; protect with file permissions.
- **Disk:** encrypt the VPS disk if the provider supports it; keep keys `0600`; avoid swap if possible.
- **Updates:** unattended security updates or a documented patch cadence.
- **Multi-tenant:** not v1. If added, per-client keys, session isolation, resource quotas and a new threat model review are required.

---

## 11. Privacy analysis

### 11.1 Who sees what

| Party | Sees | Does not see (by design) |
|---|---|---|
| Client ISP / Wi-Fi operator | UDP flow to server, volume, timing, server IP; possible DPI fingerprint | Tunnel payloads; inner destinations (unless correlation) |
| Server operator | Client public IPs, inner destinations/ports, payloads after decryption, timing, volumes, DNS if proxy | Client's local network details beyond path metadata |
| VPS provider | VM metadata, network flows, disk if unencrypted, snapshots | Payloads if disk/keys are protected and host is not compromised |
| Local administrator / SYSTEM malware | Keys via DPAPI, traffic, config | Nothing on the host is safe from SYSTEM |
| Applications | Their own traffic | Other applications' traffic (unless OS-level snooping) |
| Passive internet observer | Encrypted UDP; metadata | Payloads |

### 11.2 Privacy principles

1. **Disclose the trust model before connecting.** The server is a VPN exit and can see traffic.
2. **Minimize retention.** Default logs exclude payloads, DNS contents and full private IPs where practical; retention is short and configurable.
3. **No telemetry.** No analytics, accounts or phone-home in v1.
4. **Redact diagnostics.** A diagnostic bundle is user-initiated and reviewed for secrets.
5. **No anonymity claim.** MultiLink is not Tor; it does not mix traffic or hide the client from the server.
6. **Leak prevention is a feature, not a claim.** DNS/IPv6 behavior is tested and reported honestly.

### 11.3 Metadata correlation

Even with perfect encryption, an observer can correlate packet sizes/timing with known traffic. MultiLink does not add padding, cover traffic or traffic shaping in v1. This is a documented limitation, not a bug to be hidden.

---

## 12. Residual risks and acceptance

| Residual risk | Why it remains | Acceptance |
|---|---|---|
| Server compromise exposes plaintext | The server is the tunnel exit | User must trust the server operator; disclose |
| Local admin/SYSTEM can extract keys | DPAPI machine scope is accessible to admins | Out of scope; disk encryption and least privilege reduce exposure |
| Traffic analysis | No padding/cover traffic | Document; no anonymity claim |
| Carrier blocks/throttles tethering | Outside our control | Detect and report; no bypass |
| Zero-day in Wintun/Windows/Linux | Third-party code | Keep updated; signed DLL; minimal privilege |
| DoS by a large botnet | Public UDP service | Rate limits and capacity; cannot eliminate |
| Multi-tenant isolation | Not v1 | Defer until a dedicated design review |
| Legal/regulatory action | Jurisdiction-dependent | User/operator responsibility; no legal advice |
| No formal verification | Practical software project | Fuzzing, tests, review; not a proof |

**Acceptance statement (proposed):** The user accepts that MultiLink is a VPN-like trusted-exit system, not an anonymity network, and that a compromised server or local administrator can access traffic or keys. This acceptance must be recorded before the M5 public deployment.

---

## 13. Security requirements traceability

| Threat | Requirements | Tests |
|---|---|---|
| T-01, T-02 | NFR-020, NFR-021; FR-012 | Handshake/auth tests, crypto review |
| T-03 | FR-022, FR-023 | Replay boundary tests, fuzzing |
| T-04, T-20 | NFR-025; FR-051 | Load/rate-limit tests |
| T-05, T-06 | FR-011, FR-013, FR-017 | Path registration/rebind tests |
| T-07 | NFR-020; privacy disclosure | Deployment review |
| T-08 | NFR-022, FR-071 | Key storage/redaction tests |
| T-09 | NFR-024 | IPC ACL/command tests |
| T-10, T-11 | FR-043, FR-044, NFR-026 | DNS/IPv6 leak tests |
| T-12, T-13 | FR-041, FR-042, FR-045, FR-046 | Route/crash recovery tests |
| T-14 | FR-070 | Config validation tests |
| T-15, T-16 | NFR-023, NFR-027, NFR-061 | `cargo-deny`, signature/hash tests |
| T-17 | FR-065, NFR-022 | Log redaction tests |
| T-18 | Privacy documentation | Review |
| T-19 | FR-013, NFR-025 | Multi-tenant review (future) |
| T-21 | NFR-063 | Field report |
| T-22 | Release signing (M7) | Release checklist |
| T-23 | Key protection | Deployment review |
| T-24 | NFR-021 | Handshake failure tests |
| T-25 | NFR-025, NFR-054 | Deployment review |
| T-26 | FR-029, FR-030 | MTU/PMTU tests |
| T-27 | FR-024 | Reorder overflow tests |
| T-28 | FR-025 | Scheduler tests |
| T-29 | NFR-020 | Protocol review |
| T-30 | Key management | Rotation drill |

---

## 14. Review triggers

Revisit this threat model when any of the following happens:

- The protocol changes (handshake, crypto, framing, path management).
- A new platform is added (macOS, Linux client, Android).
- The server becomes multi-tenant.
- A new privileged component or driver is introduced.
- A security incident or vulnerability is reported.
- The deployment model changes (public VPS, managed service, third-party operator).
- DNS/IPv6 leak protection is implemented or changed.
- A new dependency with unsafe/native code is added.
- Before the v1.0 release and after M7.

---

## 15. References

- [ARCHITECTURE.md](ARCHITECTURE.md) — components and data flow.
- [docs/PROTOCOL.md](docs/PROTOCOL.md) — wire protocol and security considerations.
- [SECURITY.md](SECURITY.md) — security policy, key handling, privilege model.
- [NETWORKING_RESEARCH.md](NETWORKING_RESEARCH.md) — technology and leak research.
- [TEST_STRATEGY.md](TEST_STRATEGY.md) — security and leak tests.
- Noise Protocol Framework: <https://noiseprotocol.org/noise.html>
- WireGuard paper: <https://www.wireguard.com/papers/wireguard.pdf>
- Microsoft IP Helper and Winsock documentation: <https://learn.microsoft.com/en-us/windows/win32/api/iphlpapi/>
- Wintun: <https://www.wintun.net/>
- OWASP Threat Modeling: <https://owasp.org/www-community/Threat_Modeling>
- STRIDE: <https://learn.microsoft.com/en-us/azure/security/develop/threat-modeling-tool-threats>
