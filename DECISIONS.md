# DECISIONS — MultiLink

**Status:** Milestone 0 decision record (G0 approved); M1 refinement decisions added
**Last updated:** 2026-12-22
**Format:** Architecture Decision Records (ADRs), lightweight.

Status values:

- **Accepted** — the direction is chosen for v1.
- **Proposed** — recommended, but requires user approval.
- **Rejected** — considered and not chosen; kept for context.
- **Superseded** — replaced by a later ADR.

---

## Index

| ADR | Title | Status |
|---|---|---|
| 0001 | Custom userspace UDP multipath tunnel | Accepted |
| 0002 | Wintun Layer-3 adapter | Accepted |
| 0003 | Noise `IKpsk2` via `snow` | Accepted |
| 0004 | Unreliable data plane, no tunnel retransmission | Accepted |
| 0005 | Global session sequence, replay window, bounded reorder | Accepted |
| 0006 | WDRR scheduler with delay/loss-aware pacing | Accepted |
| 0007 | Linux TUN + NAT server, same binary local/VPS | Accepted |
| 0008 | CLI first, service at M4, desktop UI at M6 | Accepted |
| 0009 | IPv4 first with an explicit IPv6 leak policy | Proposed |
| 0010 | `/1` routes plus host routes, preserve default route | Accepted |
| 0011 | Reject MPTCP for v1 | Rejected (MPTCP) |
| 0012 | Reject MP-QUIC for v1 | Rejected (MP-QUIC) |
| 0013 | Reject WireGuard-only | Rejected (WireGuard-only) |
| 0014 | Reject OpenMPTCProuter, Plexo and ZeroTier as bases | Rejected |
| 0015 | License: MIT OR Apache-2.0 + Wintun prebuilt terms | Accepted (G0) |
| 0016 | Tauri 2 for the desktop app | Proposed |
| 0017 | Single-tenant server in v1 | Proposed |
| 0018 | Require a PSK in v1 | Accepted |
| 0019 | Default inner MTU 1400 | Accepted |
| 0020 | Max 8 paths per session | Accepted |
| 0021 | 1 s heartbeat, Suspect at 2 misses, Dead at 3 | Accepted |
| 0022 | Reorder timeout 5 ms default, 64 ms max | Accepted |
| 0023 | 1024-bit replay window | Accepted |
| 0024 | UDP port 51820 | Accepted |
| 0025 | Named-pipe IPC, not localhost TCP | Accepted |
| 0026 | No telemetry in v1 | Accepted |
| 0027 | No kill switch in v1 | Proposed |
| 0028 | Windows 11 only for v1 | Proposed |
| 0029 | M1 native Win32 discovery and interface-bound probe refinement | Accepted |
| 0030 | Provisional copyright holder: MultiLink contributors | Accepted (provisional) |

---

## ADR-0001 — Custom userspace UDP multipath tunnel

**Status:** Accepted
**Date:** 2026-11-24
**Context:** Windows has no native WAN bonding. Existing transports either lack multipath (WireGuard), lack a Windows stack (MPTCP), or are immature/stream-oriented (MP-QUIC). The product must carry arbitrary IP traffic system-wide.
**Decision:** Build a userspace Layer-3 tunnel over UDP. Each path is a UDP socket bound to a physical interface. A session has a global sequence number, replay window, bounded reorder buffer and scheduler. The server uses TUN + NAT.
**Consequences:**
- Full control over scheduling, path health and failure behavior.
- Must implement and audit the protocol, replay/reorder and scheduler.
- No custom kernel driver; Wintun provides the virtual interface.
- The server is a trusted exit and must be hardened.
**Alternatives:** WireGuard-only, MPTCP, MP-QUIC, application proxy, NIC teaming. See ADR-0011–0014.
**Revisit:** If Windows ships MPTCP or a mature MP-QUIC stack, or if a maintained multipath transport meets the requirements.

---

## ADR-0002 — Wintun Layer-3 adapter

**Status:** Accepted
**Date:** 2026-11-24
**Context:** The client needs a system-wide virtual interface. Options include Wintun, TAP-Windows6, WinDivert, WFP callouts and NDIS filters.
**Decision:** Use Wintun 0.14.1, official signed amd64 DLL, stable adapter GUID, loaded through `wintun-bindings` (MIT). Verify Authenticode and a pinned SHA-256 before loading.
**Consequences:**
- No custom kernel driver.
- Layer 3 only (no bridging).
- Must follow WireGuard LLC's prebuilt-binary license.
- Wintun behavior on Windows 11 build 26200 must be verified.
**Alternatives:** TAP-Windows6 (GPL-2.0, L2), WinDivert (LGPL/commercial, interception), WFP/NDIS (custom driver).
**Revisit:** If Wintun is incompatible or unmaintained, or if a validated need for Layer 2 appears.

---

## ADR-0003 — Noise `IKpsk2` via `snow`

**Status:** Accepted
**Date:** 2026-11-24
**Context:** The tunnel needs mutual authentication, forward secrecy, a PSK, and out-of-order transport decryption for multipath.
**Decision:** Use `Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s` through `snow` 0.10. The client pins the server static key; the server allowlists the client static key; a 32-byte PSK is required. Use `set_receiving_nonce` for out-of-order decrypt.
**Consequences:**
- Standard, reviewed construction; no custom crypto.
- PSK distribution and rotation are operational tasks.
- v1 has no in-place rekey; sessions are re-established.
- The clear header is not separately authenticated; tampering is a DoS vector, not forgery.
**Alternatives:** WireGuard handshake (single-path semantics), TLS (heavier, different trust model), custom handshake (rejected).
**Revisit:** Add rekeying/key phases and possibly header AAD in a future protocol version.

---

## ADR-0004 — Unreliable data plane, no tunnel retransmission

**Status:** Accepted
**Date:** 2026-11-24
**Context:** A reliable tunnel over TCP would create TCP-over-TCP and double retransmission. The inner protocols already handle reliability.
**Decision:** The tunnel carries IP packets as unreliable datagrams. No tunnel-level retransmission for data. TCP inside the tunnel recovers loss; UDP applications tolerate it. Control messages have their own retry/timeout logic.
**Consequences:**
- Lower latency and no second reliability layer.
- A lost packet is not recovered by MultiLink.
- Reordering must be bounded and timely to avoid hurting TCP.
**Alternatives:** Reliable stream tunnel (rejected), FEC (post-v1), per-packet ACK/retransmit (rejected).
**Revisit:** If measurements show a need for FEC or selective repair on very lossy paths.

---

## ADR-0005 — Global session sequence, replay window, bounded reorder

**Status:** Accepted
**Date:** 2026-11-24
**Context:** Multipath delivery can reorder packets. The receiver needs a way to detect duplicates/replays and reconstruct order without unbounded buffering.
**Decision:** Each direction has a 64-bit session sequence number. The receiver uses a 1024-bit sliding replay window and a bounded reorder buffer (4096 packets / 32 MB, 5 ms default timeout, 64 ms max). Late packets after a skip are dropped.
**Consequences:**
- Deterministic replay/reorder behavior.
- A very high-BDP path may exceed the replay window or reorder buffer; measure and tune.
- Control packets are processed immediately and are not delayed by the data buffer.
**Alternatives:** Per-path sequence only (insufficient for global ordering), unbounded buffer (rejected), TCP-like retransmission (rejected).
**Revisit:** Tune window/buffer after M5 field data.

---

## ADR-0006 — WDRR scheduler with delay/loss-aware pacing

**Status:** Accepted
**Date:** 2026-11-24
**Context:** Naive round-robin across paths with different RTTs causes reordering and TCP collapse. The scheduler must use measured capacity and health.
**Decision:** Weighted Deficit Round Robin with weights from measured rate/health/policy, per-path token buckets, in-flight caps (~2×BDP), and weight reduction when queue delay > `min_rtt + 100 ms` or loss >20%. Paths become Suspect after 2 missed heartbeats and Dead after 3.
**Consequences:**
- Better single-flow throughput on asymmetric paths.
- More complex than round-robin; needs simulation and field tuning.
- Flow affinity may still be needed for latency-sensitive traffic.
**Alternatives:** Round-robin (rejected), lowest-RTT only (no aggregation), random (rejected), MPTCP-style coupled congestion control (not applicable to arbitrary IP).
**Revisit:** Add flow affinity/QoS modes after v1 if measurements justify it.

---

## ADR-0007 — Linux TUN + NAT server, same binary local/VPS

**Status:** Accepted
**Date:** 2026-11-24
**Context:** The server must be developable locally (WSL2/Docker) and deployable on a VPS without redesign.
**Decision:** A Rust userspace server using TUN `multilink0` (`10.77.0.1/24`), UDP `51820`, nftables NAT, systemd, and Prometheus metrics on localhost. Same binary/config in WSL2, Docker and VPS.
**Consequences:**
- No custom kernel, no MPTCP, no OpenWrt.
- Local tests validate protocol/NAT but not independent paths.
- VPS capacity and firewall are deployment concerns.
**Alternatives:** OpenWrt/OpenMPTCProuter (GPLv3, router), kernel module (rejected), userspace proxy (not L3), cloud NAT gateway (not portable).
**Revisit:** If a multi-tenant or high-throughput deployment needs a different data path (e.g., XDP/DPDK).

---

## ADR-0008 — CLI first, service at M4, desktop UI at M6

**Status:** Accepted
**Date:** 2026-11-24
**Context:** The riskiest work is protocol and Windows integration, not UI. A UI too early hides failures and adds scope.
**Decision:** M1–M3 use a CLI. M4 adds `multilinkd` as a Windows service. M6 adds a Tauri desktop app. The UI is always an unprivileged IPC client.
**Consequences:**
- Faster feedback on core logic.
- The service/IPC design must be stable before the UI.
- No polished UX until M6; early demos are CLI/JSON.
**Alternatives:** UI-first (rejected), Electron from day one (rejected), no service (rejected for system-wide use).
**Revisit:** If user testing shows the CLI is insufficient earlier.

---

## ADR-0009 — IPv4 first with an explicit IPv6 leak policy

**Status:** Proposed (awaiting user decision)
**Date:** 2026-11-24
**Context:** v1 can carry IPv4 only, but Windows may still use IPv6 on physical interfaces, causing a leak. Carrying IPv6 adds protocol and testing work.
**Decision (proposed):** v1 carries IPv4. IPv6 is either blocked for tunneled traffic with explicit consent, or documented as unsupported with a clear warning. The framing remains IP-version agnostic so IPv6 can be added later.
**Consequences:**
- Faster v1, but IPv6-only applications may fail or leak if the user chooses `system`.
- A privacy-focused release must treat an unblocked IPv6 leak as a release blocker.
**Alternatives:** Carry IPv6 in v1 (more work), ignore IPv6 (unacceptable for privacy claims).
**Revisit:** M4 leak tests; decide whether to carry IPv6 in v1.1.

---

## ADR-0010 — `/1` routes plus host routes, preserve default route

**Status:** Accepted
**Date:** 2026-11-24
**Context:** Replacing the default route is invasive and hard to roll back. The tunnel needs to capture all IPv4 traffic without breaking the transport.
**Decision:** Add `0.0.0.0/1` and `128.0.0.0/1` via Wintun, plus `/32` host routes to the server via each physical gateway. Do not delete the user's default route. Journal every change and remove only MultiLink-owned entries.
**Consequences:**
- The original default route remains for rollback and non-tunneled cases.
- Route ordering/metrics must be tested; some VPNs may conflict.
- Host routes are essential to avoid loops.
**Alternatives:** Replace `0.0.0.0/0` (rejected), policy routing only (not enough on Windows), WFP redirect (complex).
**Revisit:** If Windows route behavior on build 26200 requires a different approach.

---

## ADR-0011 — Reject MPTCP for v1

**Status:** Rejected (MPTCP)
**Date:** 2026-11-24
**Context:** MPTCP is mature on Linux and aggregates TCP subflows, but Windows has no native stack and MPTCP is TCP-only.
**Decision:** Do not use MPTCP as the v1 transport. The server may optionally use MPTCP upstream in the future, but the client/server tunnel does not depend on it.
**Consequences:**
- No Windows kernel/proxy workaround.
- No TCP-only limitation for the tunnel.
- We forgo MPTCP's coupled congestion control; our scheduler must handle fairness.
**Alternatives:** MPTCP proxy, WSL2 MPTCP, Linux router. All rejected for system-wide Windows use.
**Revisit:** If Microsoft ships MPTCP or a supported Windows API.

---

## ADR-0012 — Reject MP-QUIC for v1

**Status:** Rejected (MP-QUIC)
**Date:** 2026-11-24
**Context:** RFC 10069 (Nov 2026) standardizes multipath QUIC, but implementations are immature and QUIC streams are a poor fit for an IP tunnel.
**Decision:** Do not use MP-QUIC in v1. Monitor `quinn` and RFC 10069 interop. Consider for v2.
**Consequences:**
- Avoids a large, immature dependency.
- We keep a compact UDP protocol that is easier to test and debug.
- We may revisit if MP-QUIC matures and datagram scheduling proves beneficial.
**Alternatives:** QUIC datagrams over a single path (still needs multipath), stream tunnel (head-of-line blocking), custom MP-QUIC (too large).
**Revisit:** When a production Rust MP-QUIC implementation exists and passes interop.

---

## ADR-0013 — Reject WireGuard-only

**Status:** Rejected (WireGuard-only)
**Date:** 2026-11-24
**Context:** WireGuard has excellent cryptography and a clean single-path tunnel, but no multipath.
**Decision:** Do not build the product as N WireGuard tunnels. Use the Noise `IKpsk2` pattern through `snow` and implement one multipath session.
**Consequences:**
- One handshake and one crypto context for all paths.
- More custom protocol code than wrapping WireGuard.
- We can still learn from WireGuard's timer/rekey design.
**Alternatives:** N WireGuard interfaces + policy routing + external scheduler (more complexity, still needs reorder), WireGuard kernel (GPL, single-path), `boringtun` (single-path).
**Revisit:** If a maintained multipath WireGuard extension appears.

---

## ADR-0014 — Reject OpenMPTCProuter, Plexo and ZeroTier as bases

**Status:** Rejected
**Date:** 2026-11-24
**Context:** Existing projects solve adjacent problems but not the Windows system-wide, permissive-license requirement.
**Decision:** Do not fork or embed these projects. Use them as references only.
**Consequences:**
- OpenMPTCProuter: GPL-3.0, OpenWrt router, MPTCP/TCP-centric.
- Plexo: MIT, application-level download acceleration, no system-wide tunnel.
- ZeroTier: MPL-2.0 + nonfree portions, overlay/controller architecture.
- glorytun/mud/MLVPN: BSD-2, POSIX reference designs, no Windows client.
**Alternatives:** Fork one and adapt (rejected: license/architecture mismatch), wrap one (rejected: wrong layer).
**Revisit:** If a project adds a Windows system-wide client under a compatible license.

---

## ADR-0015 — License: MIT OR Apache-2.0 + Wintun prebuilt terms

**Status:** Accepted at G0 (2026-11-24)
**Date:** 2026-11-24
**Context:** The project wants broad reuse and compatibility with Rust dependencies and Wintun's prebuilt DLL terms.
**Decision:** License MultiLink's own code under MIT OR Apache-2.0. Bundle the unmodified Wintun DLL under WireGuard LLC's prebuilt-binary license, include the license, and use only the permitted API. Do not link GPL-only code. LICENSE files (`LICENSE-MIT`, `LICENSE-APACHE`) were added on 2026-11-27 with copyright holder recorded provisionally as "MultiLink contributors" (ADR-0030).
**Consequences:**
- Permissive and familiar to Rust users.
- Wintun DLL redistribution must follow its terms (no modification/reverse engineering; no standalone redistribution).
- A `THIRD_PARTY_NOTICES.md` and `cargo-deny` allowlist are required.
**Alternatives:** GPL-3.0 (conflicts with permissive goal and Wintun bundling), MPL-2.0 (file-level copyleft), BSL (not open source).
**Revisit:** Before the first public release; legal review recommended.

---

## ADR-0016 — Tauri 2 for the desktop app

**Status:** Proposed
**Date:** 2026-11-24
**Context:** The desktop UI needs a modern, accessible interface, Windows packaging and a small footprint. Options include Tauri, Electron, Qt, egui and Flutter.
**Decision (proposed):** Tauri 2 with a web frontend (Svelte 5 recommended). The UI is an unprivileged IPC client; Rust owns the service integration.
**Consequences:**
- Small bundle; uses Windows WebView2.
- Frontend/backend split; need IPC schema discipline.
- Not a pure-Rust UI; adds Node tooling.
**Alternatives:** Electron (large), Qt (license/complexity), egui (weaker accessibility/design), Flutter (extra runtime).
**Revisit:** At M6 after a prototype and usability test.

---

## ADR-0017 — Single-tenant server in v1

**Status:** Proposed
**Date:** 2026-11-24
**Context:** A multi-user server adds authentication, isolation, quotas, abuse handling and a larger threat model.
**Decision (proposed):** v1 is single-tenant: one client identity/allowlist per server, or a small number of explicitly configured clients with per-client keys. No billing/account system.
**Consequences:**
- Simpler security and operations.
- The server is not a public VPN service.
- Multi-tenant isolation is deferred and requires a new threat model.
**Alternatives:** Multi-tenant from day one (scope explosion), public open relay (unacceptable).
**Revisit:** After v1, if there is a concrete multi-user requirement.

---

## ADR-0018 — Require a PSK in v1

**Status:** Accepted
**Date:** 2026-11-24
**Context:** Static-key authentication alone is strong, but a PSK adds defense in depth and binds a deployment secret.
**Decision:** Require a 32-byte PSK in v1 configurations. The Noise pattern is `IKpsk2`; the PSK is mixed into the handshake. A missing/short PSK is a config error.
**Consequences:**
- Extra operational step and rotation burden.
- No online PSK ID in v1; rotation is coordinated.
- Stronger resistance to key compromise/impersonation if the PSK stays secret.
**Alternatives:** No PSK (simpler, weaker), PSK optional (misconfiguration risk).
**Revisit:** Add key IDs and rotation in a future protocol version.

---

## ADR-0019 — Default inner MTU 1400

**Status:** Accepted
**Date:** 2026-11-24
**Context:** Typical paths are 1500-byte MTU; the tunnel adds outer IPv4/IPv6, UDP, clear header, inner header and AEAD tag.
**Decision:** Default inner MTU 1400. Effective MTU is the minimum of active path MTUs minus overhead, with a 1280 fallback. Do not fragment inner packets; use PMTU probes and drop/report oversized packets.
**Consequences:**
- Fits 1500-byte paths with headroom.
- Some paths (PPPoE 1492, VPNs) require a lower MTU.
- 1400 may be conservative for IPv4-only outer paths; tune after measurements.
**Alternatives:** 1500 (fragmentation risk), 1280 (safe but lower throughput), dynamic only (complex initial state).
**Revisit:** After M5 path MTU measurements.

---

## ADR-0020 — Max 8 paths per session

**Status:** Accepted
**Date:** 2026-11-24
**Context:** The target has 3 paths (Wi-Fi + two phones), but users may add Ethernet, Bluetooth or more phones. State and scheduler cost grow with paths.
**Decision:** Max 8 paths per session, configurable. Path IDs 0–7. The server enforces the limit.
**Consequences:**
- Bounded state and scheduling cost.
- Enough for the target topology plus headroom.
- More than 8 requires a protocol/config change.
**Alternatives:** 4 (too tight), 16 (more state), unlimited (unacceptable).
**Revisit:** If users need more; measure scheduler cost first.

---

## ADR-0021 — 1 s heartbeat, Suspect at 2 misses, Dead at 3

**Status:** Accepted
**Date:** 2026-11-24
**Context:** Failover must be fast, but heartbeats cost bandwidth and CPU. A single missed heartbeat is normal on wireless links.
**Decision:** Send `PING` every 1 s on every registered path. After 2 missed heartbeats (~2 s), mark the path `Suspect` and remove it from scheduling. After 3 (~3 s), mark it `Dead` and release path state. Recovery requires 2 consecutive successes.
**Consequences:**
- Meets the 2 s failover target (removal from scheduling) while tolerating one lost heartbeat.
- Uniform behavior on idle and active paths.
- ~1 packet/s/path overhead; negligible at 8 paths.
**Alternatives:** 500 ms heartbeat (more overhead), 5 s heartbeat (too slow), 1 miss (too aggressive).
**Revisit:** After field measurements on 5G/lossy links.

---

## ADR-0022 — Reorder timeout 5 ms default, 64 ms max

**Status:** Accepted
**Date:** 2026-11-24
**Context:** Waiting for a missing packet improves ordering but adds latency. Path RTT differences can be tens of milliseconds.
**Decision:** Default reorder timeout 5 ms, configurable up to 64 ms. The buffer is bounded (4096 packets / 32 MB). Late packets after a skip are dropped. `latency` mode may disable or shrink the buffer.
**Consequences:**
- Good default for low-RTT paths.
- 5G paths with 50–150 ms RTT may need a larger timeout or flow affinity.
- TCP spurious retransmits are possible if the timeout is too short.
**Alternatives:** Fixed 50 ms (adds latency), no reorder (TCP collapse), adaptive only (harder to test).
**Revisit:** Tune after M3/M5 measurements; consider adaptive timeout.

---

## ADR-0023 — 1024-bit replay window

**Status:** Accepted
**Date:** 2026-11-24
**Context:** Replay protection must handle out-of-order multipath delivery without unbounded state.
**Decision:** 1024-bit sliding window per direction. Packets older than the window are rejected. The window advances only after successful AEAD decryption.
**Consequences:**
- Small, bounded state.
- Very high-BDP paths with >1024 packets in flight may drop late packets; measure.
- A forged high sequence number cannot advance the window without a valid tag.
**Alternatives:** 64-bit (too small), 4096-bit (more state), per-path windows (insufficient for global ordering).
**Revisit:** After high-BDP simulation/field tests.

---

## ADR-0024 — UDP port 51820

**Status:** Accepted
**Date:** 2026-11-24
**Context:** The server needs a default UDP port that is easy to document and unlikely to conflict.
**Decision:** Default server port 51820, configurable. It is the WireGuard convention, familiar to users, but MultiLink does not speak WireGuard.
**Consequences:**
- Easy firewall documentation.
- DPI may recognize the port as VPN-like; no obfuscation in v1.
- Users can change it if blocked.
**Alternatives:** 443 (looks like HTTPS but still UDP), random high port (harder to document), 51821 (less familiar).
**Revisit:** If port blocking is common; add configurable ports/obfuscation later.

---

## ADR-0025 — Named-pipe IPC, not localhost TCP

**Status:** Accepted
**Date:** 2026-11-24
**Context:** The UI/CLI must talk to the privileged service without exposing a network port.
**Decision:** Use a Windows named pipe with an explicit security descriptor, `PIPE_REJECT_REMOTE_CLIENTS`, length-prefixed JSON and a command allowlist.
**Consequences:**
- OS-level ACLs; no listening TCP port.
- Windows-specific code; Linux uses a Unix socket later if needed.
- Must prevent pipe squatting and validate all messages.
**Alternatives:** localhost TCP (port exposure, auth complexity), shared memory (complex), COM (heavier).
**Revisit:** If cross-platform IPC is needed for a future Linux client.

---

## ADR-0026 — No telemetry in v1

**Status:** Accepted
**Date:** 2026-11-24
**Context:** The product handles sensitive network metadata. Telemetry adds privacy and trust risk.
**Decision:** No telemetry, analytics, crash reporting or phone-home in v1. Diagnostics are user-initiated and redacted.
**Consequences:**
- Less data for debugging; rely on user-provided bundles and field tests.
- Stronger privacy story.
- If telemetry is added later, it must be opt-in and documented.
**Alternatives:** Opt-out telemetry (rejected), crash reporting (rejected for v1), anonymous metrics (still a privacy risk).
**Revisit:** Only with explicit user consent and a privacy review.

---

## ADR-0027 — No kill switch in v1

**Status:** Proposed (awaiting user decision)
**Date:** 2026-11-24
**Context:** A kill switch can prevent leaks when the tunnel drops, but a bug can lock the user out of the internet. It also complicates rollback and support.
**Decision (proposed):** Do not ship an automatic kill switch in v1. Document the leak behavior, provide a clear disconnect, and consider an opt-in kill switch in v1.1 with a tested recovery path.
**Consequences:**
- Simpler v1 and fewer lockout risks.
- If the tunnel drops, traffic may use the physical default route (leak).
- Users who need strict leak prevention must wait or use OS firewall rules.
**Alternatives:** Always-on kill switch (lockout risk), opt-in kill switch (extra scope), WFP-based (complex).
**Revisit:** M4/M6, based on leak tests and user demand.

---

## ADR-0028 — Windows 11 only for v1

**Status:** Proposed (awaiting user decision)
**Date:** 2026-11-24
**Context:** The development machine is Windows 11 build 26200. Windows 10 is older but still used; supporting it adds testing and API constraints.
**Decision (proposed):** v1 targets Windows 11 x64 (build 22000+). Windows 10 support is a SHOULD, not a v1 requirement.
**Consequences:**
- Fewer test matrices.
- Some users cannot use v1.
- Wintun/Windows APIs used are available on Windows 10, so a later port is plausible.
**Alternatives:** Windows 10+ from day one (more testing), Windows 11 only (chosen proposal).
**Revisit:** After v1, based on user demand and test capacity.

---

## ADR-0029 — M1 native Win32 discovery and interface-bound probe refinement

**Status:** Accepted (M1 refinement, 2026-12-22)
**Context:** The first M1 pass parsed read-only PowerShell cmdlets. That added shell/tool dependencies and could not provide direct LUID/interface metrics or real per-interface TCP binding evidence. M1 also needs honest behavior around NDIS filter pseudo-interfaces, duplicate tether subnets and transient probe failures.
**Decision:**
- Enumerate adapters with `GetAdaptersAddresses(AF_UNSPEC, GAA_FLAG_INCLUDE_PREFIX | GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_INCLUDE_ALL_INTERFACES, ...)`, enrich via `GetIfEntry2` and skip NDIS filter pseudo-interfaces where `InterfaceAndOperStatusFlags` bit `0x02` (`FilterInterface`) is set.
- Enumerate routes/default routes with `GetIpForwardTable2` and join interface metrics from adapter data.
- Keep evidence-bearing classification (`description`, `if_type`, `media`, `physical_medium`, `hardware_interface`) for this refinement; explicitly track PnP parent-bus/service evidence and manual override as not implemented.
- Probe with fresh Winsock TCP sockets using `IP_UNICAST_IF` (IPv4, network byte order) and `IPV6_UNICAST_IF` (IPv6, host byte order), nonblocking connect with `select`, literal IP targets only (no DNS), timeout `1..=60000` ms (default 1000), default targets `1.1.1.1:443` and `[2606:4700:4700::1111]:443`.
- Select adapters explicitly by case-insensitive alias, decimal ifIndex or LUID; without a selector, use only `Up` non-loopback/non-virtual/non-tunnel adapters.
- Exit codes: `probe` returns `0` only when all probes succeed, `2` when any probe fails, `1` on selector/target/validation/runtime errors; `doctor` returns `0` when no check fails, `2` when a check fails, `1` on fatal error.
- Keep everything read-only and standard-user; no Wintun, route, DNS, firewall, proxy, adapter or service changes. Raw JSON containing MAC/private addresses stays out of Git.
**Consequences:**
- Discovery/probes depend on native IP Helper/Winsock APIs, with no PowerShell parsing dependency.
- Filter pseudo-interfaces are excluded and tests guard against regression.
- USB-tether classification is still heuristic and FR-004/M1 remains open until PnP/manual-override work is done; two-phone field behavior remains unverified.
- External timeouts can occur; one IPv6 1000 ms timeout was observed and succeeded on retry. Failures are reported honestly rather than hidden.
**Alternatives:** Keep PowerShell cmdlets (rejected for M1 refinement due indirectness/shell dependency), resolve target hostnames (rejected to avoid resolver dependency), claim multipath connectivity from Wi-Fi probes (rejected; no phones/paths tested).
**Revisit:** When phones are characterized and when adding PnP/manual override; reassess timeout/target UX in later field tests.

**Follow-up (2026-12-22):** ADR-0031 implements PnP evidence and manual classification overrides; the statements above recording those items as not implemented describe the earlier refinement stage only.

---

## ADR-0030 — Provisional copyright holder: MultiLink contributors

**Status:** Accepted (provisional, 2026-11-27)
**Context:** G0 selected MIT OR Apache-2.0, so the repository needed license files with a copyright notice before initial commit, but no final legal entity or individual holder had been designated.
**Decision:** Record **"MultiLink contributors"** as the copyright holder in `LICENSE-MIT` (`Copyright (c) 2026 MultiLink contributors`), `LICENSE-APACHE` (`Copyright 2026 MultiLink contributors`), and workspace metadata as a provisional designation. Confirm the final legal holder/name before any public release and update the license files/notices if it differs.
**Consequences:**
- License files are present and consistent with the selected dual license for development.
- The designation is provisional and is not a final legal opinion or entity choice; release review must confirm it.
**Alternatives:** Leave copyright placeholder blank (blocked proper license notice), invent/assume a legal entity (not authorized).
**Revisit:** Before the first public release / G5.

---

## ADR-0031 — PnP identity evidence and manual adapter classification overrides

**Status:** Accepted (M1, 2026-12-22)
**Context:** FR-004 requires USB-tether classification to use device/bus evidence where possible and to provide a manual override. Description/media heuristics alone are insufficient for unusual drivers or phones, and users need an escape hatch without editing code.
**Decision:**
- Read-only PnP identity lookup per adapter: `ConvertInterfaceLuidToGuid` -> network class registry `Connection\PnpInstanceID` -> `CM_Locate_DevNodeW` -> CfgMgr32 enumerator (`CM_DRP_ENUMERATOR_NAME`) and service (`CM_DRP_SERVICE`), plus bounded parent-enumerator chain via `CM_Get_Parent`.
- Emit only safe evidence labels (`pnp_bus`, `pnp_service`, `pnp_parent_chain`), never raw PnP instance IDs/serials. Missing PnP data omits evidence rather than failing discovery.
- Classify USB tether when the PnP service contains `rndis`/`usbncm`/`tether` in addition to description/media evidence; generic USB Ethernet controllers remain `ethernet`. Classify Bluetooth from a `BTH*` enumerator or `bthpan` service in addition to existing evidence.
- Read optional read-only JSON config from `--config PATH` > `MULTILINK_CONFIG` > `%APPDATA%\MultiLink\config.json` (if present), with `adapter_overrides` mapping selector (case-insensitive alias, decimal ifIndex, or 16-hex-digit LUID) to class. Repeatable CLI `--override SELECTOR=CLASS` values apply after file overrides; later matches win.
- Apply overrides in memory for the invocation: class becomes the target, confidence becomes `manual`, `manual_override` evidence and a note are appended; unmatched selectors emit a warning; invalid config/overrides exit `1`. Discovery, `doctor`, and `probe` share the same effective options.
**Consequences:**
- Classification is diagnosable via JSON evidence and can be corrected without persistence; PnP lookup adds Registry/CfgMgr32 read-only calls to discovery.
- Real phone USB-tether behavior, duplicate subnets and per-interface binding still require the pending two-phone field plan; overrides must not be presented as field verification.
- Overrides are in-memory only in M1; persistent config writing/DPAPI secret storage belongs to later milestones.
**Alternatives:** Description-only heuristics (rejected; FR-004 gap), WMI/PowerShell PnP queries (rejected; shell dependency and slower), persisting overrides automatically (rejected for read-only M1).
**Revisit:** During the two-phone characterization, and when config persistence/validation expands in later milestones.

---

## ADR-0032 — CI workflow and third-party license/notices enforcement

**Status:** Accepted (M1, 2026-12-22)
**Context:** NFR-027, NFR-053 and NFR-060 require formatting, lints, tests, license checks and a third-party notices inventory. The workspace previously had none of these configured.
**Decision:**
- Add `.github/workflows/ci.yml` with a Windows job running `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace`, plus a dependency-policy job running `scripts/check-licenses.ps1` and `cargo deny check`.
- Add `deny.toml` allowing `MIT`, `Apache-2.0`, `Unlicense` and `Unicode-3.0`, denying unknown registries/git sources and wildcard requirements, and enabling advisories/bans.
- Add `THIRD_PARTY_NOTICES.md` listing every resolved third-party package/version and `scripts/check-licenses.ps1` to verify license allowlist compliance and notices/version synchronization against `cargo metadata --format-version 1 --locked`.
- Keep all checks non-privileged; never run Wintun/route/DNS/firewall tests in CI.
**Consequences:**
- Every dependency change requires updating `Cargo.lock` and `THIRD_PARTY_NOTICES.md`; the local script fails on unallowlisted licenses or missing notice rows.
- CI runs on GitHub Actions and has not been executed in this local session; `cargo-deny` is configured but was not installed/run locally. The local fmt/clippy/test/license-script checks passed on 2026-12-22.
- Wintun's prebuilt DLL and its separate license are not Cargo dependencies; they must be added to the notices/license audit when/if vendored in M4.
**Alternatives:** Rely on manual review (rejected), allow all OSI licenses (rejected; weakens license compatibility), `cargo-deny` only without notices sync check (rejected; notices can drift).
**Revisit:** When dependencies change, before installing `cargo-deny`/running the workflow, and at release (M7).

---

## Decision log

| Date | Decision | Status | Notes |
|---|---|---|---|
| 2026-11-24 | Use a custom userspace UDP multipath tunnel | Accepted | Core architecture |
| 2026-11-24 | Use Wintun 0.14.1 | Accepted | Signed DLL verified |
| 2026-11-24 | Use Noise `IKpsk2` via `snow` | Accepted | PSK required |
| 2026-11-24 | No tunnel-level retransmission | Accepted | Inner protocols recover |
| 2026-11-24 | WDRR scheduler + bounded reorder | Accepted | Tune in M3/M5 |
| 2026-11-24 | Linux TUN + NAT server | Accepted | Same binary local/VPS |
| 2026-11-24 | CLI first, service M4, UI M6 | Accepted | Risk-first sequencing |
| 2026-11-24 | Reject MPTCP / MP-QUIC / WireGuard-only | Rejected | See ADR-0011–0013 |
| 2026-11-24 | Reject OpenMPTCProuter/Plexo/ZeroTier as bases | Rejected | Reference only |
| 2026-11-24 | License MIT OR Apache-2.0 | Accepted | G0 approval; add LICENSE files |
| 2026-11-27 | Provisional copyright holder "MultiLink contributors" | Accepted (provisional) | LICENSE files added; confirm final holder before release (ADR-0030) |
| 2026-12-22 | M1 native Win32 discovery + interface-bound probes | Accepted | ADR-0029; refinement verified locally |
| 2026-12-22 | PnP evidence + read-only config/CLI manual overrides | Accepted | ADR-0031; unit/CLI tested; phone field characterization pending |
| 2026-12-22 | CI workflow + cargo-deny config + notices/license script | Accepted | ADR-0032; local license script/fmt/clippy/test pass; CI/cargo-deny not yet run locally |
| 2026-11-24 | Tauri 2 desktop | Proposed | M6 decision |
| 2026-11-24 | Single-tenant server | Proposed | v1 scope |
| 2026-11-24 | IPv4 first + leak policy | Proposed | M4 decision |
| 2026-11-24 | No kill switch v1 | Proposed | Revisit M4/M6 |
| 2026-11-24 | Windows 11 only v1 | Proposed | Revisit after v1 |

---

## Open decisions

1. Copyright holder final legal name/entity confirmation (LICENSE files currently use provisional "MultiLink contributors" per ADR-0030).
2. IPv6 at v1: block or carry.
3. Kill switch at v1.
4. Multi-user server at v1.
5. VPS budget/provider.
6. Windows 10 support.
7. Desktop UI framework (Tauri + Svelte vs alternative).
8. Code signing budget.
9. Security contact/PGP.
10. Whether to add header authentication (AAD) or a stateless cookie in v1.1.
11. Whether to add rekeying/key phases in v1.1.
12. Whether to add flow affinity/QoS in v1 or v1.1.
