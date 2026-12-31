# DECISIONS — MultiLink

**Status:** Milestone 0 decision record (G0 approved); M1 and M2 refinement decisions added
**Last updated:** 2026-12-30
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
| 0031 | PnP identity evidence and manual adapter classification overrides | Accepted |
| 0032 | CI workflow and third-party license/notices enforcement | Accepted |
| 0033 | M2 protocol constants, framing validation and handshake rules | Accepted |
| 0034 | PONG feedback semantics for loss and delivery rate | Accepted |
| 0035 | Reorder gap timer: sequential waits and bounded-buffer tradeoff | Accepted |
| 0036 | Simulator report semantics, NFR caveats and seed-robust checks | Accepted |
| 0037 | M2 dependencies, build profile, license allowlist expansion and zeroization gap | Accepted |
| 0038 | Property-based tests with `proptest` and bounded deterministic defaults | Accepted |
| 0039 | CI dependency-policy repair: patched `serde`/`serde_json` and versioned workspace path deps | Accepted |
| 0040 | Partial secret zeroization with `zeroize` and `snow` 0.10.3 boundary | Accepted |
| 0041 | M3 portable session engine and real UDP loopback transport slice | Accepted |
| 0042 | Resolved v1 protocol/requirement decisions (overhead, failover, reorder, redundant, deferrals) | Accepted |
| 0043 | Independent Noise cipher-suite vector verification and residual interop gap | Accepted |
| 0044 | Path speed estimate separate from delivery rate | Proposed |
| 0045 | Validate a new path address before using it | Proposed |
| 0046 | One session per client key | Proposed |
| 0047 | Fixed inner addresses and one MTU for all paths | Accepted |
| 0048 | Maximum hold time and a larger replay window | Proposed |
| 0049 | The receiver learns how long to wait for a slower path | Proposed |
| 0050 | A lasting queue lowers the speed estimate | Proposed |
| 0051 | Linux server without an asynchronous runtime | Proposed |
| 0052 | Windows client: networks, DNS server and secrets | Accepted for DNS; the rest is Proposed |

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

**Status:** Accepted, amended in [PR #18](https://github.com/Twinion16/MultiLink/pull/18) and again on 2026-12-30
**Date:** 2026-11-24
**Context:** The client needs a system-wide virtual interface. Options include Wintun, TAP-Windows6, WinDivert, WFP callouts and NDIS filters.
**Original decision:** Use Wintun 0.14.1, official signed amd64 DLL, stable adapter GUID, loaded through `wintun-bindings` (MIT). Verify Authenticode and a pinned SHA-256 before loading.

### Amendment to ADR-0002 — Direct Wintun bindings

**Decision:** Both owners accepted direct Rust FFI declarations in
`multilink-windows` in place of `wintun-bindings` for Windows 11 x64.
The wrapper verifies Authenticode and the pinned SHA-256 before loading
the official signed amd64 DLL, controls dependency search, and keeps the
module alive until every borrowed packet, session and adapter is released.
This puts responsibility for matching the C ABI and managing unsafe
lifetimes on MultiLink. The stable adapter GUID and license rules still apply.

**Mandatory prerequisite before any G3 run:** An independent reviewer
other than the bindings author must compare the FFI and ABI code against
the [official Wintun 0.14.1 header](https://git.zx2c4.com/wintun/plain/api/wintun.h?h=0.14.1)
for the pinned image. Check exports, calling convention, parameter and
return types, widths, layout, pointer and handle lifetimes, ring ownership,
thread transfer and cleanup on every error path. Record the reviewer,
commit, header version, findings and resolution in the PR. Repeat for
changes to the ABI, driver, or target. Build and Clippy results alone
cannot satisfy this review.

**G3 remains closed.** The first independent FFI/ABI review
([findings](https://github.com/Twinion16/MultiLink/pull/18#issuecomment-8202952885))
found one problem that blocks G3. The code that fixes it changes the bindings,
so another reviewer who did not write it must repeat the review. A separate
owner approval of the exact native test plan is also required.

### Amendment to ADR-0002 — Trust policy and safe loading

**Status:** Trust policy accepted by both owners (2026-12-30). The rules for
loading and creating follow from the review findings.

**Trust policy:** The client loads the DLL only with the exact pinned hash and
a valid Authenticode signature.

| Result | What happens |
|---|---|
| Any certificate in the signing or timestamp chain is known to be revoked | Refuse |
| Revocation data is missing or expired | Load, and log a clear warning |
| Any other signature, chain, timestamp or trust error | Refuse |

- The check uses only data that Windows has already stored. It never uses the network.
- Windows can stop its own check because revocation data is missing. The signature must then pass a second time without that check, and MultiLink still looks at each certificate.
- Accepted risk: on a computer without revocation data, a revocation stays unnoticed. The pinned hash still allows only the one reviewed file.

**Loading and creating:**

- The DLL stays loaded until the process ends. This replaces the earlier rule to unload it last. Wintun runs a cleanup routine on a system thread after closing an adapter, and unloading its code then would crash the process.
- Before loading, the client refuses if another interface has the name "MultiLink" or our GUID, if any other Wintun adapter exists, or if a Wintun adapter or driver exists that the journal does not prove to be ours (ADR-0053). Otherwise Wintun could rename, remove or replace things that belong to other programs, such as another VPN.
- After closing, the client checks that the adapter is gone and reports an error if not.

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

**Status:** Accepted by both owners (2026-12-30, with the amendment below)
**Date:** 2026-11-24
**Context:** v1 can carry IPv4 only, but Windows may still use IPv6 on physical interfaces, causing a leak. Carrying IPv6 adds protocol and testing work.
**Decision (proposed):** v1 carries IPv4. IPv6 is either blocked for tunneled traffic with explicit consent, or documented as unsupported with a clear warning. The framing remains IP-version agnostic so IPv6 can be added later.
**Consequences:**
- Faster v1, but IPv6-only applications may fail or leak if the user chooses `system`.
- A privacy-focused release must treat an unblocked IPv6 leak as a release blocker.
**Alternatives:** Carry IPv6 in v1 (more work), ignore IPv6 (unacceptable for privacy claims).
**Revisit:** M4 leak tests; decide whether to carry IPv6 in v1.1.
**Amendment (2026-12-30):** Both owners decided to use temporary filters of the Windows Filtering Platform against IPv6 and DNS leaks. They belong to a dynamic session, so Windows removes them when our process ends, for whatever reason. ADR-0054 lists what they block.

---

## ADR-0010 — `/1` routes plus host routes, preserve default route

**Status:** Accepted
**Date:** 2026-11-24
**Context:** Replacing the default route is invasive and hard to roll back. The tunnel needs to capture all IPv4 traffic without breaking the transport.
**Decision:** Add `0.0.0.0/1` and `128.0.0.0/1` via Wintun, plus `/32` host routes to the server via each physical gateway. Do not delete the user's default route. Journal every change and remove only MultiLink-owned entries.
**Amendment (2026-12-30):** Both owners decided to keep the `/32` host routes, although every socket is also bound to its adapter (ADR-0052). ADR-0053 says how the client recognises its own routes after a crash.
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
**Amendment (2026-12-30):** Accepted by both owners: administrators and the user who installed MultiLink may use the pipe, not Network Configuration Operators. Details are in ADR-0055.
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

**Status:** Accepted by both owners (2026-12-30, with the amendment below)
**Date:** 2026-11-24
**Context:** A kill switch can prevent leaks when the tunnel drops, but a bug can lock the user out of the internet. It also complicates rollback and support.
**Decision (proposed):** Do not ship an automatic kill switch in v1. Document the leak behavior, provide a clear disconnect, and consider an opt-in kill switch in v1.1 with a tested recovery path.
**Consequences:**
- Simpler v1 and fewer lockout risks.
- If the tunnel drops, traffic may use the physical default route (leak).
- Users who need strict leak prevention must wait or use OS firewall rules.
**Alternatives:** Always-on kill switch (lockout risk), opt-in kill switch (extra scope), WFP-based (complex).
**Revisit:** M4/M6, based on leak tests and user demand.
**Amendment (2026-12-30):** The filters of ADR-0009 are not a kill switch. If our process crashes or is ended, they disappear with it, and all traffic uses the normal connections without protection until the user connects again. The user documentation and the app have to say this.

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

## ADR-0033 — M2 protocol constants, framing validation and handshake rules

**Status:** Accepted (M2, 2026-12-26)
**Context:** Draft v1 in `docs/PROTOCOL.md` left concrete parser bounds and several edge rules implicit. Implementing `multilink-proto` required fixing exact payload sizes, MTU bounds, reserved-field handling and handshake validation so client, server and simulator share one deterministic wire behavior.
**Decision:**
- Keep the transport overhead at **50 bytes per DATA datagram**: 4-byte prefix (`"ML"`, version 1, outer type) + 16-byte clear header (`session_id`, `seq`) + 14-byte encrypted inner header + 16-byte AEAD tag. With outer IPv4+UDP headers the wire overhead is 78 bytes; with IPv6+UDP it is 98 bytes.
- Reject any datagram larger than `MAX_UDP_DATAGRAM = 65507` and any plaintext larger than `MAX_PLAINTEXT_LEN = 65471` (65507 − 4 − 16 − 16, including the 14-byte inner header).
- Enforce minimum inner MTU `MIN_INNER_MTU = 576` (IPv4 minimum reassembly buffer) in handshake payloads, `PATH_HELLO` and `PATH_ACK`; default 1400 and fallback 1280 remain unchanged.
- Fix control payload sizes: `PING` 56 bytes, `PONG` 72 bytes, `PATH_ACK` 30 bytes, `PATH_HELLO` 24 bytes + label (label 0–64 UTF-8 bytes), `SESSION_CLOSE`/`ERROR` 6 bytes + text (text 0–256 UTF-8 bytes), `PATH_CLOSE` empty. Handshake payloads are 31 bytes + client label (INIT) and 23 bytes + server label (RESP), parsed into a 512-byte scratch buffer.
- Reject `REKEY` (inner type 8) and unknown inner types in v1; reject invalid enums, lengths, trailing bytes, `path_id > 7` and mismatched `payload_len`. Reserved fields encode as zero and are ignored on decode; unknown `flags` bits are preserved on decode for forward compatibility but senders set zero.
- Require outer and authenticated inner type agreement: `DATA` bodies require outer `DATA`; all control bodies require outer `CONTROL`. Validate framing, `session_id` and replay before AEAD; commit sequence only after AEAD succeeds.
- Handshake: `Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s`, prologue `"MultiLink v1"`, required 32-byte PSK at modifier location 2. `key_id = SHA-256(client static public key)[..4]` is only a lookup hint; the responder verifies the authenticated client static key against the allowlist after Noise. Reject `session_id == 0`, require protocol version 1, check the peer timestamp within ±120 s inclusive against caller-supplied `now_us` (never a wall clock), pin/allowlist static keys, and keep the fixed-ephemeral helper test-only.
- Redact private keys and PSKs in `Debug` output. **Key zeroization on drop is not implemented yet** (see ADR-0037 and open decisions).
**Consequences:**
- The codec and handshake have deterministic typed-error behavior for malformed input and boundary cases (deterministic unit tests; property/fuzz tests remain pending).
- Effective inner MTU for an outer IPv4 path of MTU 1280 is **1202** (IPv6 outer 1280 yields 1182), reflecting the 78/98-byte outer overhead; SIM-006 exercises this.
- Counting outer IPv4+UDP headers pushes wire overhead above 5% at default 1400-byte payloads (ADR-0036).
- Protocol docs and code now agree on constants; any future change is a protocol-affecting change requiring docs/tests/ADR updates.
**Alternatives:** Leave sizes/limits implicit (rejected; parser ambiguity), permit sub-576 MTU (rejected; below IPv4 minimum reassembly buffer), authenticate the clear header as AAD in v1 (deferred; current AEAD covers inner header/payload and clear header tampering is a DoS vector, not forgery), authenticate outer/inner type independently (rejected; mismatch could smuggle DATA through control framing).
**Revisit:** When adding property/fuzz coverage, rekeying or IPv6 carriage; before M3 server integration.

---

## ADR-0034 — PONG feedback semantics for loss and delivery rate

**Status:** Accepted (M2, 2026-12-26)
**Context:** The scheduler needs RTT, loss, queue delay and delivery-rate samples from `PONG`. The first simulator pass sampled delivery rate and loss on every PONG, including PONGs whose echoed byte counter had not advanced. A path recovering from an outage or idle therefore received 0 bps samples, collapsing its pacing to `min_rate_bps`, and lifetime loss kept recovered paths Degraded. Neither behavior reflects healthy path recovery.
**Decision:**
- Compute RTT client-side as `now_us - PING.send_time_us` for the matching `ping_id`; take queue delay directly from the PONG's `queue_delay_us`.
- Sample delivery rate only when the server-echoed `rx_bytes` increased since the previous PONG: `delta_bytes * 8 * 1_000_000 / delta_us` bps. If the delta is zero, emit **no rate sample** rather than 0 bps.
- Compute loss as interval loss from deltas of the cumulative `(path_seq, rx_lost)` counters echoed in PONG. On the first PONG, or if a counter moves backwards (session reset), fall back to cumulative `rx_lost / path_seq`. A zero denominator yields zero loss.
- Reset PONG feedback baselines and rate/loss state when the session is re-established (`reset_for_session`).
- This logic currently lives in `crates/multilink-sim/src/engine.rs`; real client/server feedback must implement the same semantics in M3.
**Consequences:**
- Recovered paths regain a measured rate instead of remaining pinned at the 1 kbps minimum; idle paths retain their previous rate.
- Server counters echoed in PONG must be per-session and monotonic; resets are handled by session reset and delta fallback.
- Still simulated-only feedback; no real UDP feedback loop is verified yet.
**Alternatives:** Cumulative lifetime loss (rejected; permanently degrades recovered paths), rate sample from every PONG including zero deltas (rejected; starves recovered/idle paths), client-side send-rate estimate (rejected; cannot observe loss/queueing).
**Revisit:** Validate with real server counters and field measurements in M3/M5.

---

## ADR-0035 — Reorder gap timer: sequential waits and bounded-buffer tradeoff

**Status:** Accepted (M2, 2026-12-26)
**Context:** `ReorderBuffer` must preserve order after multipath reordering without unbounded memory or hold time. A resend-free design needs a timeout per missing sequence number. Waiting concurrently on all gaps (each with its own deadline) versus sequentially waiting on the oldest gap produces materially different hold latency under many dropped packets.
**Decision:**
- Use one active gap deadline for the oldest gap: the deadline starts when the first gap opens and resets to a fresh `now_us + timeout_us` after contiguous progress or when a new gap opens. Gaps are therefore waited on sequentially rather than concurrently.
- Keep buffer bounds at 4096 packets / 32 MB. An incoming packet larger than `max_bytes` is dropped as `oversized_dropped`. On overflow, skip the oldest gap (advancing over recorded controls in that range), increment `gaps_skipped`/`sequences_skipped`/`overflow_skips`, and retry the incoming packet.
- `timeout_us == 0` skips gaps immediately. Late DATA after `next_expected` advances is dropped and counted.
- Bound tracked future control sequences at `MAX_TRACKED_CONTROL_SEQS = 4096`; on overflow evict the highest tracked sequence and count `controls_evicted`.
**Consequences:**
- Memory is strictly bounded, and the timer model is simple and deterministic.
- With many gaps, hold latency compounds: SIM-007 (eight paths with mixed health, default 5 ms timeout and default seed) reported reorder hold p95 **2,123,152 us**, max **2,171,818 us**, peak buffer **4096 packets / 5,734,400 B**, 990 timeout skips and 71 overflow skips. This is a tuning caveat, not an M2 correctness failure, and low-latency claims must not rely on M2.
- A single fixed timeout is unlikely to suit both low-RTT and 5G paths; M3/M5 data should decide whether to move to per-gap deadlines, adaptive timeouts or flow affinity.
**Alternatives:** Concurrent per-gap timers (more state/complexity now; lower worst-case hold), unbounded buffering (rejected), immediate skip on first gap (rejected; defeats reordering), no buffer (rejected; TCP collapse on asymmetric paths).
**Revisit:** After real path measurements in M3/M5; document any tuning change with new simulation scenarios.

---

## ADR-0036 — Simulator report semantics, NFR caveats and seed-robust checks

**Status:** Accepted (M2, 2026-12-26)
**Context:** The deterministic simulator reports both run-wide and per-session counters across reconnects, and its measurements exposed mismatches with naive readings of NFR-003 (≤5% overhead) and NFR-004 (2 s failover): throughput ratios slightly above 100% looked like an error, protocol-only overhead passed 5% while wire overhead did not, and last-PONG-to-Suspect exceeded 2 s. Those gaps must be reported honestly rather than hidden.
**Decision:**
- Label every simulator result **simulated** (`SimReport.simulated = true`, `label = "simulated"`); the CLI prints "SIMULATED RESULT — deterministic virtual clock, not an internet measurement". Simulated numbers are never presented as field throughput.
- **Report semantics:** `protocol_overhead_bytes`, `original_data_datagrams`, `protocol_payload_bytes`, `delivered_*` and per-path model/delivery totals are run-wide. Per-path `scheduled_packets`/`scheduled_bytes` also accumulate across reconnects (`Engine.prior_scheduled`), so SIM-009's path totals sum to `original_data_datagrams` (5,214). `handshake`, `reorder`, `scheduler`, `client_transport` and `server_transport` are session-scoped and reset on reconnect.
- **Throughput ratio:** path serialization accounts inner payload bytes while overhead is reported separately, so ratios can slightly exceed 100% (SIM-002: 1,012,021 ppm; SIM-010: 1,000,048 ppm). Report them as simulated ratios, not a throughput claim.
- **Overhead:** report both `protocol_overhead_ratio_ppm` (MultiLink 50-byte overhead) and `wire_overhead_ratio_ppm` (outer IPv4+UDP+MultiLink), with a warning when wire overhead exceeds 5%. SIM-006 (effective inner MTU 1202): protocol 39,936 ppm, wire 60,937 ppm; default 1400 payload: protocol 34,482 ppm, wire 52,774 ppm. Do not suppress the wire ratio. NFR-003's denominator remains an open decision.
- **Failover:** SIM-003 reports a warning that last successful PONG to Suspect is 2,979,222 us (> 2,000,000 us literal NFR-004 reading), while outage-to-Suspect is exactly 2,000,000 us. Keep the warning rather than redefining the requirement silently.
- **Seed robustness:** scenario pass checks assert bounds/relations that hold across seeds, not one lucky trace. Default seed `0x4D756C74694C696E` (`5581486560434219374`) passes 12/12 scenarios and 92/92 checks; seeds `1..=12` also pass 12/12 and 92/92. Determinism is checked by identical reports for the same seed (all 12 scenarios) and scenario-specific multi-seed checks (e.g. SIM-007 across seeds 1, 3, 6, 8).
- The simulator runs on a virtual clock and never sleeps; no wall-clock timestamps affect results.
**Consequences:**
- Result consumers must understand which fields are run-wide and which reset on reconnect.
- NFR-003 and NFR-004 wording need clarification/decision; warnings are part of the evidence trail and must appear in reports/release notes.
- Any report-field or accounting change requires updating `docs/PROTOCOL.md`, `TEST_STRATEGY.md` and simulator tests together.
**Alternatives:** Hide protocol-internal state reset in reports (rejected; misleading), count wire headers out of NFR-003 silently (rejected), tune checks per seed until they pass (rejected; not robust), use wall-clock time in simulation (rejected; nondeterministic).
**Revisit:** When NFR-003/NFR-004 interpretation is decided and when real M3/M5 measurements exist.

---

## ADR-0037 — M2 dependencies, build profile, license allowlist expansion and zeroization gap

**Status:** Accepted (M2, 2026-12-26)
**Context:** M2 needed a Noise implementation, SHA-256 for `key_id`, OS randomness and microbenchmarks. Adding them enlarged the dependency graph, introduced BSD-licensed crates, and made dev/test crypto slow on the 2-core development laptop. Key-wiping and fuzzing/property tooling were not added in M2.
**Decision:**
- Add runtime dependencies: `snow` **0.10.3** (`default-features = false`; features `std`, `use-chacha20poly1305`, `use-blake2`, `use-curve25519`, `use-getrandom`), `sha2` **0.11.3** (`default-features = false`), `getrandom` **0.4** (resolved 0.4.4). `getrandom` 0.2.17 also appears transitively via `snow`.
- Add dev-only dependency `criterion` **0.8.2** (`default-features = false`, feature `cargo_bench_support`) for `crates/multilink-proto/benches/proto_bench.rs`.
- Expand the license allowlist to **MIT, Apache-2.0, Unlicense, Unicode-3.0, BSD-2-Clause, BSD-3-Clause** (new BSD entries cover crates such as `curve25519-dalek`, `subtle` and `zerocopy`/`zerocopy-derive` pulled in by the crypto stack). Update `THIRD_PARTY_NOTICES.md` to 83 third-party rows.
- Change `scripts/check-licenses.ps1` to inventory the target-selected dependency graph via `cargo tree --workspace --locked --target x86_64-pc-windows-msvc --edges normal,build,dev --prefix none --format '{p}|{l}'`, then verify allowlist compliance and notices/version synchronization against `Cargo.lock`. Current result: 87 resolved packages (83 third-party).
- Add `[profile.dev.package."*"] opt-level = 2` to root `Cargo.toml` so dependencies (especially crypto) are optimized in dev/test builds while workspace crates remain unoptimized.
- **Defer** `zeroize`/`secrecy` and Drop-based key wiping; `Debug` output for private keys/PSKs is redacted, but secrets remain in ordinary memory and are not wiped on drop. Property tests (`proptest`) and fuzz targets (`cargo-fuzz`) are also not yet added.
**Consequences:**
- Cold compile/test time increases (crypto deps optimized, ~2 min cold on this laptop) but simulator/test runs are practical; canonical benchmark baseline recorded in `TEST_STRATEGY.md` §0.1.
- Any dependency change requires lockfile + notices + license script update; `cargo-deny` config/allowlist was extended for BSD-2/BSD-3, but `cargo-deny` itself still has not been executed locally.
- M2 exit criteria for fuzz smoke and full hardening are not met; key handling is not production-hardened and must not be described as zeroized.
**Alternatives:** Keep dependencies unoptimized in dev (rejected; simulator/crypto too slow on this laptop), add `zeroize` now (deferred with M3/M4 secret-handling design), allow only MIT/Apache-2.0 (rejected; would exclude standard RustCrypto/Noise crates), single-license allowlist checks via `cargo metadata` only (rejected; included unrelated target-fenced crates).
**Revisit:** Add `zeroize`/`secrecy` and key-lifetime tests in M3/M4 hardening; add property/fuzz tooling before claiming M2 exit completeness; run `cargo-deny`/CI when available; re-audit licenses at each milestone and before release.

**Follow-up (2026-12-26):** ADR-0038 adds dev-only `proptest` and 17 property tests. The 87/83 package counts in this ADR are the committed M2 baseline (`1e599b0`); the current inventory is 94 resolved packages / 90 third-party. Fuzzing and zeroization remain deferred.

---

## ADR-0038 — Property-based tests with `proptest` and bounded deterministic defaults

**Status:** Accepted (M2 follow-up, 2026-12-26)
**Context:** `TEST_STRATEGY.md` §5 listed eight property tests (`PROP-PROTO-001` through `PROP-CONFIG-001`), but M2 committed with deterministic example/boundary tests only. Adding property-based tests needed a dev-only generator dependency, bounded and reproducible defaults suitable for a 2-core/8 GB laptop, and a policy that does not leave regression files in the working tree.
**Decision:**
- Add dev-only `proptest` **1.12.0** (`default-features = false`, feature `std`) as a workspace dependency and to `multilink-proto` and `multilink-core` `[dev-dependencies]`. No runtime dependency changes; `deny.toml` and the license allowlist are unchanged. `THIRD_PARTY_NOTICES.md` and `scripts/check-licenses.ps1` now report **94 resolved packages, 90 third-party** (7 new packages: `proptest` 1.12.0, `bitflags` 2.13.2, `core_detect` 1.0.0, `rand` 0.10.5, `rand_core` 0.10.1, `rand_xorshift` 0.5.0, `unarray` 0.1.4; all MIT/Apache-2.0 variants).
- Implement all eight §5 properties in integration test files: `crates/multilink-proto/tests/property.rs` (15 tests) and `crates/multilink-core/tests/config_property.rs` (2 tests).
- Defaults: fixed seed `0x4D756C74694C696E` (`5581486560434219374`), 64 cases per property, bounded input lengths/counts, and `failure_persistence = None` so local runs do not create `proptest-regressions/` files in the repository (failures still print the seed and minimal failing input). `PROPTEST_CASES` and `PROPTEST_RNG_SEED` environment variables override the defaults for longer runs.
- `PROP-SCHED-001` is restricted to `Balanced` and `Throughput` policies over static `Ready` paths, because other policies intentionally prefer a subset or cap copies; deterministic unit tests cover those policies. `PROP-SCHED-002` covers all five policies with static path metrics. `PROP-PROTO-001` exercises arbitrary and one-bit-mutated handshake/transport inputs with bounded generators; it is sampled testing, not an exhaustive proof or a replacement for coverage-guided fuzzing.
- Property tests supplement deterministic unit tests; they do not close the M2 fuzz-smoke exit criterion.
**Consequences:**
- Workspace tests increase from **143 to 160**: 46 M1 + 2 config property + 79 protocol unit + 15 protocol property + 18 simulator. Property files run in under a second on the development laptop (targeted runs: protocol 0.28 s, config 0.03 s; workspace run: protocol 0.68 s, config 0.02 s).
- License/notices inventory increases from 87/83 to **94 resolved / 90 third-party** without adding allowlist entries.
- Still open: fuzz targets/smoke run, key zeroization on drop, Linux/WSL2 compile/test, real UDP/TUN/server/Wintun integration, and the NFR-003/NFR-004/reorder-timer decisions. Hosted CI and `cargo-deny` are verified through GitHub Actions (ADR-0039).
**Alternatives:** Random seed/case count (rejected; non-reproducible defaults and slower on the laptop), default failure persistence (rejected; pollutes the working tree), only codec properties (rejected; all eight §5 IDs are cheap enough for default runs), treating property tests as fuzz coverage (rejected; bounded generators are not coverage-guided).
**Revisit:** When adding fuzz targets; run extended property cases via `PROPTEST_CASES`/`PROPTEST_RNG_SEED` periodically and re-check the properties whenever codec, handshake, replay, reorder or scheduler behavior changes.

---

## ADR-0039 — CI dependency-policy repair: patched `serde`/`serde_json` and versioned workspace path deps

**Status:** Accepted (M2 follow-up / CI hardening, 2026-12-29)
**Context:** After the project was pushed to the private GitHub repository `Twinion16/MultiLink`, GitHub Actions ran `.github/workflows/ci.yml` for the first time (run `52513654709` on commit `a1fd001`). The Windows fmt/clippy/test job passed, but the dependency-policy job failed: `cargo-deny` advisories flagged `serde_json` 1.0.154 (**RUSTSEC-2026-0649**, **RUSTSEC-2026-0650**, **RUSTSEC-2026-0659**; fixed in ≥1.0.157), warned that `serde` 1.0.229 was yanked, and `[bans]` reported wildcard dependencies for `multilink-cli`/`multilink-sim` because inherited workspace path dependencies had no `version`.
**Decision:**
- Update `Cargo.lock` to `serde_json` **1.0.157** and `serde`/`serde_core`/`serde_derive` **1.0.230**. Workspace requirements remain `serde = "1.0"` and `serde_json = "1.0"`; no crate was added and the inventory stays **94 resolved packages / 90 third-party**.
- Add `version = "0.1.0"` alongside `path` for `multilink-core` and `multilink-proto` in root `[workspace.dependencies]`; `deny.toml` is unchanged (`wildcards = "deny"` remains enforced).
- Sync `THIRD_PARTY_NOTICES.md` and dependency version notes in docs. Local verification (2026-12-29): `cargo fmt --all -- --check`, strict `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (**160 passed**) and `scripts/check-licenses.ps1` (**94/90**) all exit `0`. GitHub Actions run `52515115405` on commit `def2ad7` passed both jobs (Windows fmt/clippy/test and license + `cargo-deny`).
**Consequences:**
- RUSTSEC-2026-0649/0650/0659 and the yanked-crate warning are cleared; `deny.toml` policy was not weakened.
- GitHub Actions is now verified as runnable for the Windows job and the dependency-policy job, though `cargo-deny` itself is still not installed/run in the local Windows environment.
- GitHub Actions emits non-fatal Node.js 20 deprecation annotations for `actions/checkout@v4`; revisit action versions when updating CI.
**Alternatives:** Suppress the advisories or ignore the yanked warning (rejected; patched versions are compatible), loosen wildcard policy with `allow-wildcard-paths`/`wildcards = "allow"` (rejected; explicit versions keep the ban enforced), put versions on each crate's dependency line (rejected; workspace inheritance is cleaner).
**Revisit:** Whenever dependencies change; review and upgrade pinned action versions before public release.

---

## ADR-0040 — Partial secret zeroization with `zeroize` and `snow` 0.10.3 boundary

**Status:** Accepted (M2 hardening / M3 prep, 2026-12-29)
**Context:** M2 redacted `Debug` output for `PrivateKey`/`Psk` but left all secret material in ordinary memory on drop. Full zeroization of Noise state is not possible through `snow 0.10.3`: its `HandshakeState` and `TransportState` are opaque private-field structs with no Drop/zeroize/clear API (verified in crate source and docs), so ephemeral/static copies, PSKs and derived cipher keys retained inside `snow` cannot be wiped by this crate without changing/forking the dependency.
**Decision:**
- Add runtime dependency **`zeroize` 1.9.2** (`default-features = false`; Apache-2.0 OR MIT) to `multilink-proto` only (workspace dependency + crate dependency). Lockfile/notices update: **95 resolved packages / 91 third-party**; license allowlist and `deny.toml` unchanged.
- Implement `Zeroize` + `Drop` + `ZeroizeOnDrop` for our `PrivateKey` and `Psk` types. `Drop` calls `zeroize()` to wipe the backing 32-byte array using `zeroize`'s compiler-resistant clearing.
- Implement `Zeroize` + `ZeroizeOnDrop` for `StaticKeypair`, `InitiatorConfig` and `ResponderConfig`; their secret fields (`PrivateKey`/`Psk`) zeroize on drop through the field `Drop` implementation, and explicit `zeroize()` clears both private key and PSK while leaving public keys unchanged.
- Zeroize temporary copies we control: wipe the `Vec<u8>` private key from `snow::Keypair` in `generate_static_keypair` after copying to our array, wipe stack temporaries in `Psk::generate` and keypair generation, and document that `snow::Builder`/handshake state still copies secrets internally.
- Add unit test coverage: `handshake::tests::own_secret_types_zeroize_and_mark_zeroize_on_drop` verifies compile-time `ZeroizeOnDrop` markers and byte clearing for `PrivateKey`, `Psk`, `StaticKeypair`, `InitiatorConfig` and `ResponderConfig`.
- Update `docs/PROTOCOL.md` §5.6/§15 and living docs to state the boundary: our own secret wrappers and configs zeroize on drop; **`snow 0.10.3` internal handshake/transport state is not zeroized**; no memory locking/crash-dump protection or DPAPI/Linux secret storage yet. Do not claim full key zeroization or production-hardened crypto.
**Consequences:**
- Workspace tests increase to **161** (new handshake zeroization test); license inventory **95/91**.
- Partial mitigation only: secret bytes may remain in `snow` internal buffers, allocator-freed copies, crash dumps or swap until overwritten. Future options: upstream `snow` zeroize support/fork review, minimal wrapper around cipher state, mlock/DPAPI/secret-file storage in M4.
- Drop semantics mean `PrivateKey`/`Psk` are no longer plain `Copy` (they were already `Clone`, not `Copy`); public API `as_bytes()`, `from_bytes()`, `generate()` unchanged. Tests and verifier should not expect `const` moves that conflict with `Drop` (from_bytes remains `const fn`).
**Alternatives:** Implement manual volatile writes without `zeroize` (rejected; `zeroize` is audited, tiny, permissive), add `secrecy` now (deferred; `zeroize` covers our owned buffers without changing public API), patch/fork `snow` immediately (deferred; high risk/maintenance, revisit with upstream), claim full zeroization (rejected; `snow` internal state remains).
**Revisit:** When a newer `snow`/wrapper with zeroizable state is evaluated; add DPAPI/Linux secret storage and key-lifetime/integration tests in M3/M4.

---

## ADR-0041 — M3 portable session engine and real UDP loopback transport slice

**Status:** Accepted (M3 first slice, 2026-12-29)
**Context:** M2 ended with protocol primitives and a simulator only. M3 needs real networking through testable vertical slices, with portable session/path logic separated from Windows and Linux platform code. WSL2/Linux toolchain setup requires approval before Linux testing; platform sockets/TUN/Wintun are not yet available.
**Decision:**
- Add workspace crate **`multilink-engine`** (version 0.1.0; depends only on `multilink-proto` + `getrandom`; no OS/network I/O in `ClientEngine`/`ServerEngine`/`SessionCore`). It implements handshake orchestration, session installation, scheduler/reorder integration, `PATH_HELLO`/`PATH_ACK` registration (including observed endpoint, path/MTU rejection), heartbeat `PING`/`PONG` and ADR-0034 feedback, health transitions, reconnect backoff, session/path limits and rate limiting, encrypted data in both directions, graceful `SESSION_CLOSE`, and structured event/metrics snapshots.
- Keep platform code behind transports. `UdpClient`/`UdpServer` in `multilink-engine` wrap nonblocking `std::net::UdpSocket` (works on Windows/Linux) with one client socket per configured path and one server socket; `from_sockets`/`from_socket` accept caller-provided sockets so future Windows interface-bound or Linux sockets can be supplied by platform code. Loopback helpers are test-only conveniences.
- Redundant scheduling sends one encrypted datagram (single session sequence) on each selected path; receivers accept the first authenticated copy and the replay window drops duplicates. Server session endpoint validation accepts authenticated traffic from any registered path endpoint of that session; client accepts authenticated data regardless of ingress socket label. Each redundant copy is delivered at most once.
- Verification: **real UDP loopback integration tests** (`crates/multilink-engine/tests/udp_loopback.rs`) drive `UdpClient`/`UdpServer` over kernel loopback with virtual timestamps (no wall-clock sleeps): handshake, two independently bound client sockets observed by server, encrypted data both ways, heartbeat exchange, disconnect/session removal. In-memory engine tests cover multi-path scheduling, redundant copies, path/MTU limits, malformed/unknown datagrams, rate/session limits, allowlist failure, ordered delivery/gap timeout, dead-path reconnect to a restarted server, and config validation. These results are **local loopback**, not WSL2/TUN/independent-path/internet evidence.
- Deferred to later slices: Linux TUN/nftables server (`multilink-server`), Windows interface-bound sockets and Wintun (G3), Tokio/async runtime (current wrappers are nonblocking std sockets), persistent config/secret loading, JSON status/structured logs (M3-T6), PMTU probing, and real per-path capacity estimation (server scheduler uses configurable default assumptions until PONG feedback).
- Current inventory after adding the workspace crate: **96 resolved packages / 91 third-party** (`multilink-engine` is a workspace package, not third-party); **177 workspace tests** (16 in `multilink-engine`: 3 unit + 11 engine + 2 UDP loopback). License allowlist/`deny.toml`/third-party notices unchanged.
**Consequences:**
- Cross-platform session/path/security logic is now executable end-to-end over real UDP sockets without privileges; same code can run on Linux WSL2 once toolchain is approved.
- Engine event/metrics types are Rust structs only (no serde JSON yet); server/client binaries and TUN integration remain to be built.
- Real UDP loopback tests are local/shared-host only and do not prove WAN aggregation, failover timing on real networks, or TUN/NAT forwarding.
**Alternatives:** Wait for WSL2 toolchain before writing engine (rejected; portable core can be implemented/tested now), start with Tokio/async (deferred; std nonblocking keeps this slice small and dependency-light; future async wrapper can drive the same engine), put engine state into `multilink-proto` (rejected; protocol primitives stay I/O-free and minimal), implement platform sockets first (blocked by approval and untestable cross-platform).
**Revisit:** After WSL2/Linux approval, add `multilink-server` TUN integration and client binary; evaluate async runtime and socket2/interface binding; add JSON metrics/logging and UI contract mapping.

---

## ADR-0042 — Resolved v1 protocol and requirement decisions

**Status:** Accepted (2026-12-29)
**Context:** `docs/PROTOCOL.md` §15, `REQUIREMENTS.md` open questions and `DECISIONS.md` open list contained material protocol/requirement ambiguities. M3 implementation needs one clear v1 interpretation; simulator caveats from ADR-0035/0036 remain evidence.
**Decision:**
- **NFR-003 overhead denominator:** report two distinct ratios on the same packet accounting: **MultiLink protocol overhead** `50 / (inner_payload + 50)` and **wire overhead** `(50 + outer IPv4 20 + UDP 8) / (inner_payload + 78)` (IPv6 outer adds 48 bytes). NFR-003's ≤5% target applies to **protocol overhead**: at inner MTU 1400 it is **34,482 ppm (3.45%)** and at effective inner MTU 1202 it is **39,936 ppm (3.99%)**, both pass. Wire overhead is **52,774 ppm (5.28%)** at 1400 and **60,937 ppm (6.09%)** at 1202; it is always reported alongside with a warning when >5%, never hidden or substituted. Meeting a wire-inclusive ≤5% target would require a protocol/MTU redesign; disclose this limitation.
- **NFR-004 failover reference:** operational failover target is measured from **outage start** (path stops delivering / heartbeat exchange breaks) to **Suspect/removal from scheduler** and immediate rerouting to remaining paths, target ≤2 s; SIM-003 measures exactly **2,000,000 us** outage-to-Suspect. **Last-successful-PONG-to-Suspect** is phase-dependent and reported separately as a diagnostic (SIM-003: **2,979,222 us**), with the warning retained. Both metrics appear in M3/M5 reports.
- **Reorder timer:** keep the single sequential gap deadline for v1 (default 5 ms, max 64 ms, configurable; 4096 packets/32 MB cap; tracked control cap 4096). SIM-007's p95 ~2.12 s hold under mixed health is an accepted v1 limitation; no ≤10 ms p95 reorder latency claim is made. Concurrent/adaptive per-gap deadlines/flow affinity remain post-v1 tuning after real M3/M5 measurements.
- **Redundant policy:** one plaintext encrypted once with a single session sequence and sent identically on up to `redundant_copies` paths (default 2); first authenticated copy is delivered, later copies are dropped by the replay window. Inner header `path_id` is the primary selected path; receivers accept authenticated copies from any registered endpoint of the session. M3 engine implements this; simulator/scenario alignment should be checked if behavior differs.
- **Header authentication/stateless cookie:** deferred to v1.1 (clear-header tamper remains a DoS vector, not forgery); revisit if M3/M5 security review finds it material.
- **Rekeying/key phases:** deferred to v1.1; v1 re-establishes sessions before sequence exhaustion or on policy.
- **Flow affinity/QoS:** deferred to post-v1; v1 uses per-packet WDRR scheduling with bounded reorder (latency policy may prefer low-RTT paths).
- **IPv6:** v1 carries IPv4 inner packets only with an explicit IPv6 leak-blocking policy; IPv6 inner carriage is deferred. Outer IPv6 transport may carry tunneled IPv4 (effective inner MTU 1182 on outer 1280). Verify leak policy with capture at M4/G3; never claim leak-free without capture.
- **Multi-user/PSK:** v1 server is single-tenant with a client static-key allowlist and one deployment PSK per server config; per-client PSK/multi-tenant server is deferred. Session/path caps are configurable security limits.
- **Path IDs:** client-chosen `path_id` 0–7 in v1 wire format; server validates `max_paths`/duplicates. Product-level device/path set remains dynamic with no new arbitrary fixed device cap; extending beyond 8 paths requires a wire/protocol ADR.
- **Control sequencing and replay window:** keep global session sequence for control+data with controls bypassing data reorder and replay window 1024 bits for v1; revisit if M3/M5 high-BDP data shows insufficiency.
**Consequences:**
- `REQUIREMENTS.md`, `docs/PROTOCOL.md` and living docs record these as decisions; remaining open decisions are product/legal/operational (copyright holder, kill switch, VPS budget, Windows 10, UI framework, code signing, security contact) plus full `snow` zeroization/secret storage and M3/M5 tuning.
- Simulator caveats stay visible as historical evidence; no threshold or warning is deleted.
**Alternatives:** Treat NFR-003 as wire-inclusive (would fail at 1400/1202 without redesign), measure NFR-004 only from last PONG (would fail literal 2 s), hide SIM-007 hold latency (rejected), keep all questions open (rejected; blocks implementation decisions).
**Revisit:** After M3 local/WSL2 measurements and M5 field data; update ADR if requirements owners choose a different denominator/reference.

---

## ADR-0043 — Independent Noise cipher-suite vector verification and residual interop gap

**Status:** Accepted (M2 hardening follow-up, 2026-12-29)
**Context:** M2 handshake tests only exercised `snow` against itself with our wrapper; no external/published vector verified the chosen Noise suite. A published Cacophony vector for `Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s` is shipped in the `snow 0.10.3` crate test corpus (`tests/vectors/cacophony.txt`, MIT OR Apache-2.0; originally Cacophony Noise test vectors).
**Decision:**
- Add integration test `crates/multilink-proto/tests/noise_vector.rs` that builds `snow` initiator/responder with the vector's protocol name, prologue, 32-byte PSK at modifier location 2, static keys, fixed ephemeral keys (`fixed_ephemeral_key_for_testing_only`), and asserts exact published handshake message ciphertexts, handshake hash, and all four transport-message ciphertexts/plaintext round-trips. The test carries source/attribution comment.
- Record the boundary honestly: this verifies the underlying Noise suite (`snow` + exact pattern/cipher/hash/PSK placement/exchange) against an independent published vector. It does **not** prove independent-implementation interoperability of MultiLink's wrapper, custom prologue `"MultiLink v1"`, 4-byte `key_id`, payload formats, or UDP wire protocol; an independent MultiLink protocol implementation/interop test is still pending.
- Workspace tests become **178** (adds 1 integration test); no dependency/inventory change (96 resolved / 91 third-party).
**Consequences:**
- Provider/suite regressions would be caught by a fixed external vector; deterministic MultiLink wrapper behavior remains covered by unit/property tests.
- Residual interop gap: no independent MultiLink peer implementation or official MultiLink wire vectors yet.
**Alternatives:** Only self-generated regression vectors (rejected as sole external check; kept wrapper tests too), skip external vectors until M3 server exists (rejected; vector check is cheap and catches crypto suite/config drift).
**Revisit:** When building M3 server/client, add a second independent implementation or wire-level golden vectors for the full MultiLink handshake/UDP framing.

---

## ADR-0044 — Path speed estimate separate from delivery rate (amends ADR-0034)

**Status:** Proposed (2026-12-29)
**Context:** The scheduler paced each path at its last measured delivery rate. That rate only shows what the path was given, so light traffic lowered it and nothing raised it again. In a virtual-clock test with two links sharing 2 Mbps, the surviving link delivered 0.79 Mbps after the other was cut. Links of 50 and 20 Mbps delivered 49 of 60 Mbps offered. Queue delay was always 0, because the PONG field only echoed the client's own stored value.
**Decision:**
- Keep a speed estimate per path, starting at the configured capacity. Pacing, weights and in-flight caps use the estimate. `delivery_rate_bps` stays a reported measurement.
- Lower the estimate to 95% of the delivery rate only when the path delivered less than 95% of what it was given and also shows a queue (above 10 ms and a quarter of the minimum RTT) or more than 10% loss.
- Raise it to a higher delivery rate at once. If pacing held packets back without overload, double it per heartbeat, or add one eighth within 10 s of an overload. Never exceed the configured capacity.
- Halve it when a loaded path misses a heartbeat. Undo this if the next PONG shows no overload, or if the path becomes Dead: it was then silent without load too, so it was an outage.
- Ignore delivery samples that span missed heartbeats.
- The client measures queue delay as RTT above the minimum of the last 30 to 60 s. The echoed PONG field is ignored; the wire format does not change.
- Send the first probe of a newly Suspect path a quarter heartbeat later, so that it does not join the queue that lost the previous ones. The Suspect and Dead times do not change.
- Carry the fraction of a byte lost when tokens are refilled.
**Consequences:**
- Simulated only. The surviving link delivers at least 1.9 of 2 Mbps, and the 50 and 20 Mbps links at least 57 of 60 Mbps. SIM-003 rises from 6.97 to 9.48 Mbps and SIM-008 from 1.98 to 7.11 Mbps; all 92 checks pass.
- SIM-005 (5% random loss) falls from 16.94 to 15.92 Mbps, because a randomly lost heartbeat halves the path until the next PONG.
- An outage of two to three seconds looks like an overload, so the path returns at a quarter of its speed and grows back over several seconds.
- A capacity configured below the real speed still limits the path.
**Alternatives:** Keep the last measured rate (rejected; collapses after light traffic), ignore missed heartbeats (rejected; a link rated far above its real speed loses all heartbeats and reconnects repeatedly), full BBR-style control (deferred; needs per-packet acknowledgements).
**Revisit:** With field measurements in M3/M5, especially on mobile links with large buffers.

---

## ADR-0045 — Validate a new path address before using it

**Status:** Accepted by both owners. Implemented in M5 Part B. Public deployment still requires G4.
**Context:** Previously the server sent a path's traffic to the source address of its newest `PATH_HELLO`. Someone on the network path can capture a fresh `PATH_HELLO` and deliver it first from their own address. They cannot read the traffic, but the path stops working for the client until it sends another `PATH_HELLO`. Comparing the source address with the address in the packet does not help, because NAT changes it.
**Decision:**
- `PATH_CHALLENGE` carries an unpredictable 8-byte value. `PATH_RESPONSE` echoes those exact bytes on the challenged path, under the same authenticated session. Both endpoints require capability bit 4.
- When a `PATH_HELLO` arrives from a new address, the server sends a challenge there and keeps using the old address until the response arrives from the new one.
- Limit what is sent to an unvalidated address to three times what was received from it.
**Consequences:**
- Changing address takes one more round trip.
- Someone who can relay in both directions can still place themselves on the path, as on any network. They can only drop or delay encrypted traffic.
- The first path also needs proof. Until then the previous login owns the route. Unconfirmed logins keep their original 10 s deadline. The client waits three heartbeat intervals for its first accepted path.
- One live candidate per path reserves capacity. It expires after 5 s. Only a newer HELLO from the same source can prompt another challenge after 250 ms. Closing cancels it. See [the wire rules](docs/PROTOCOL.md#62-path_hello).
- A copied HELLO delivered first can still block a new path by occupying the slot. It cannot independently move an active endpoint. A relay able to forward the entire exchange both ways remains possible.
- Old peers cannot use this mode. Both ends must upgrade together. The server reports an unsupported client in its rejection events. A client rejects an authenticated server missing bit 4.
**Alternatives:** Keep the current behaviour (acceptable only on trusted networks), reject address changes (rejected; breaks NAT rebinding).

---

## ADR-0046 — One session per client key

**Status:** Proposed (2026-12-30)
**Context:** Every `HANDSHAKE_INIT` created a session. One client, or one captured handshake sent again, could fill `max_sessions` and lock out other clients. Any packet carrying a valid session ID kept a session alive, even one that failed authentication. The session ID is sent in clear.
**Decision:**
- The server keeps the last accepted login of each allowlisted key: its timestamp, `HANDSHAKE_INIT`, reply and session ID. An identical INIT gets the same reply. An INIT that is not newer than the last login is rejected.
- A new login replaces the client's old session after the first authentic packet on the new one. Until then the old session keeps working. A login without such a packet is dropped after 10 s.
- `max_sessions` counts clients. A client that already has a session can always log in again.
- Only authentic packets from a registered address keep a session alive. Return traffic from the server does not.
- An internal error ends only the session it occurred in.
**Consequences:**
- Two devices cannot share one key: each login ends the other's session. Every device needs its own key.
- If a client's clock moves back within the 120 s tolerance, its logins are rejected until the clock passes the last login. This takes at most about four minutes.
- The login record is kept in memory only. After a server restart, a captured INIT less than 120 s old can create a session, which is dropped after 10 s.
**Alternatives:** Reject a second login (rejected; a client that lost its session would wait up to 120 s), replace at once on INIT (rejected; a replayed handshake after a restart could end a working session).

---

## ADR-0047 — Fixed inner addresses and one MTU for all paths

**Status:** Accepted (2026-12-30) by both owners. Each client gets a fixed tunnel address; the client reads it from its own configuration (ADR-0052).
**Context:** The server delivered every decrypted payload to the tunnel, whatever its source address, so one client could use another client's or the server's address. Nothing told the server which client should receive a reply. Path MTUs were exchanged but not used: packets of 1,400 bytes were sent on a path that had announced 600. A server with an MTU below the client's refused every path.
**Decision:**
- The server configuration gives each allowlisted client key one inner IPv4 address. Addresses must be unique and usable. A client without an address is a configuration error.
- The server delivers only complete IPv4 packets whose source is the sending client's address. Others are dropped and counted.
- Replies are routed by destination address to the owner's current session. The route moves with the client's login and ends with its session.
- `InnerAddressing::Unchecked` switches this off for tests with opaque payloads. It must not be used with a tunnel device.
- The largest inner packet is the smallest MTU of all accepted paths, on both ends. `MtuChanged` tells the platform code to update the tunnel device. A large packet that was already queued when a smaller path joined is never sent on that path.
- The client announces at most the server's MTU for each path.
**Consequences:**
- The wire format does not change. The client is not told its address, so both configurations must agree. A mismatch drops all of the client's packets and shows in `invalid_source_drops`.
- One path with a small MTU reduces the packet size on all paths, which costs some efficiency.
- Queued packets that no longer fit may be lost when a small path joins. Inner TCP recovers.
- Traffic between two clients is not blocked here. The Linux forwarding rules must decide that (M4).
**Alternatives:** Send the address during the handshake (deferred; changes the wire format), choose only paths that fit each packet (deferred; large packets would never use the small path, so one flow would see uneven bandwidth).

---

## ADR-0048 — Maximum hold time and a larger replay window

**Status:** Proposed (2026-12-30). Amends ADR-0035 and the replay window size of ADR-0033.
**Context:** Simulated measurements with the engine over two 50 Mbps paths showed two problems. The replay window covered 1,024 packets, about 150 ms at 80 Mbps, so packets from a path that lagged further behind were rejected as too old. The reorder timer restarts for every gap, so the waits add up under loss.

| Upload, two 50 Mbps paths | Before | Now |
|---|---|---|
| 80 Mbps, one path lags 150 ms | 57 Mbps, p95 delay 1,049 ms | 80 Mbps, p95 delay 160 ms |
| 80 Mbps, 5% loss, lag 30 ms | 75.8 Mbps, median delay 626 ms | 76.2 Mbps, median delay 208 ms |
| 80 Mbps, 1% loss, lag 30 ms | 79.2 Mbps, median delay 40 ms | unchanged |

**Decision:**
- The replay window covers 4,096 packets, the same as the reorder buffer. A window of 8,192 gave no further gain.
- No packet is held longer than 200 ms after its arrival. A limit of 100 ms lost every packet of a path that lagged 150 ms. A limit of 300 ms only added delay.
- The gap timeout of 5 ms and the buffer limits stay as they are.
**Consequences:**
- The packet format does not change. Each end chooses its own window and hold time.
- Paths that lag more than 200 ms behind the fastest lose their packets.
- The 5 ms timer closes at most 200 gaps per second. Above that rate (by calculation, about 3% loss at 80 Mbps) the delay still rises to the 200 ms limit. That is too much for calls and games. A receiver that recognises a lost packet as soon as every path has delivered a newer one would avoid the wait; this is left for M5.
- The window throughput of SIM-003 and SIM-007 is lower than before (9.5 to 5.4 Mbps, 40 to 25 Mbps). The earlier values were above the offered load of 8 and 30 Mbps, because packets held for up to 1.3 s were released inside the measurement window. The number of delivered packets did not fall.
**Alternatives:** One deadline per gap (rejected; with 5 ms every packet of a slower path would be lost), a hold time derived from measured path delays (deferred; needs real measurements).

---

## ADR-0049 — The receiver learns how long to wait for a slower path

**Status:** Accepted (2026-12-30) by both owners. Amends ADR-0035 and ADR-0048.
**Context:** The receiver gave up a missing packet after 5 ms. With one TCP connection over two links that were 10 ms apart, about 20% of the packets came too late, and the connection stayed at about 0.5 Mbps. At high speed this had not shown, because the timer restarted for every gap. Under loss, those restarts added up to 200 ms.
**Decision:**
- The receiver measures how late packets arrive, compared with the first packet that had a higher sequence number. It waits for the largest recent lag plus a quarter, at least the configured 5 ms and at most 200 ms.
- The time counts from the arrival of the oldest waiting packet, so waits no longer add up.
- An observed lag counts until one to two periods have passed. A period is at least 5 s and at least 1,000 packets.
- For 200 packets after a path was added, the receiver waits at least 100 ms, because the lag is not known yet. A loss at the start slows a TCP connection for a long time.
- A timeout of 0 still means never to wait.

| Upload, two 50 Mbps paths (simulated) | Before, median / p95 delay | Now |
|---|---|---|
| 80 Mbps, one path lags 150 ms | 160 / 160 ms | 160 / 160 ms |
| 80 Mbps, 5% loss, lag 30 ms | 207 / 210 ms | 47 / 50 ms |
| 80 Mbps, 1% loss, lag 30 ms | 40 / 45 ms | 40 / 47 ms |
| 40 Mbps, 5% loss, no lag | 17 / 41 ms | 12 / 15 ms |

**Consequences:**
- The wire format does not change. Each end decides for itself.
- A lost packet holds up the packets behind it for about the lag between the paths.
- When the lag grows by more than a quarter, the first packets come too late before the wait follows.
**Alternatives:** Calculate the wait from the round-trip times of the paths (rejected; they do not show the delay in one direction), a longer fixed wait (rejected; it costs delay on equal paths).
**Revisit:** With field measurements in M5.

---

## ADR-0050 — A lasting queue lowers the speed estimate

**Status:** Accepted (2026-12-30) by both owners. Amends ADR-0044.
**Context:** ADR-0044 lowered the estimate only if a path delivered less than 95% of what it was given. A TCP connection slows down to what a full link delivers, so this condition was never met: a 20 Mbps link kept an estimate of 40 Mbps with a queue of 45 ms, and a download over 50+20 Mbps links stayed at 27 Mbps. The same rule reduced an estimate from 20 to 2.6 Mbps when the delay of a link rose during light traffic, because the packets on their way looked like an overload.
**Decision:** With a queue or heavy loss, lower the estimate to 95% of the delivery rate if one of these holds:
- The path delivered less than 80% of what it was given.
- The path delivered at least 40% of its estimate, and the queue was also there at the previous heartbeat. Heavy loss counts at once.
**Consequences:**
- Local test, one TCP connection over 50+20 Mbps links: 48 to 58 Mbps down and 51 to 60 Mbps up (`docs/M3_LOCAL_TEST_REPORT.md`).
- A path rated at more than 2.5 times its real speed is corrected only by the first condition, for example when a connection starts.
- If the delay of a link rises for more than one heartbeat while it is well used, its estimate falls and grows back slowly.
**Alternatives:** BBR-style control (deferred, as in ADR-0044).

---

## ADR-0051 — Linux server without an asynchronous runtime

**Status:** Accepted (2026-12-30) by both owners.
**Context:** `TECH_STACK.md` planned `tokio`, `tun`, `tracing`, `axum` and `prometheus` for the server. The engine needs one loop over one UDP socket, one tunnel device, one timer and the stop signals.
**Decision:**
- `multilink-server` is a single loop with one `ppoll`. New dependencies are `nix` (MIT; Linux only) and `toml` (MIT OR Apache-2.0).
- The TUN device is created with `ioctl` calls. This is the only module that allows unsafe code.
- The trait `PacketDevice` is in `multilink-engine`, and the server and the Windows client share it. The Windows client also uses `WaitableDevice`, which adds the waiting and a shutdown handle. On Linux the server loop does both. One shared test (`tests/common/device_rules.rs`) checks the common rules on the real Linux device and on the fake devices, but not yet on the real Wintun device.
- Secrets are in separate files that only their owner may read. The configuration names them.
- The log is one JSON object per line. Events that strangers can cause are only counted and summarised every 10 s.
- The status is a JSON file, replaced once per second. There is no Prometheus endpoint yet.
- `scripts/linux/server-network.sh` sets up forwarding and NAT. It prints the changes, asks first and can undo them. The server never changes firewall or forwarding settings.
- Clients can ping the server but reach nothing else on it, and cannot reach each other.
**Consequences:**
- One processor core handles all sessions. That is enough for the single-tenant v1.
- The server starts over with new sessions if the system time jumps by more than 30 s, because logins compare clocks.
- Deployment with systemd or in a container is part of M5.
**Device rules (decided 2026-12-30):** `BrokenPipe` means the device is gone, on both systems. Reading and writing return it after `shutdown`, and on Linux also after somebody has deleted the interface. The server then stops cleanly: it says goodbye to its clients and does not count a lost packet. `InvalidData` from a read means that the device has already dropped one damaged packet: the caller counts it and goes on. Any other read error ends the tunnel. Two differences from the plan for Windows (M4) remain as Linux exceptions:

| `write_packet` returns | Linux server | Windows plan | Reason for the exception |
|---|---|---|---|
| `WouldBlock` | Drop the packet and count it | Try again later | One loop serves all clients. Waiting for the device would delay all of them, and the protocols inside the tunnel resend what they need. |
| An unknown error | Drop the packet and count it | End the tunnel | Writing fails while an administrator has switched the interface off. Ending the tunnel for that would stop the server for every client. |

---

## ADR-0052 — Windows client: networks, DNS server and secrets

**Status:** Accepted (2026-12-30) by both owners.
**Context:** The Windows client has to keep one session over several networks that come and go, such as USB phones. The server has no DNS proxy, so something else must say which DNS server is used.
**Decision (DNS):**
- The client configuration names one DNS server by its IPv4 address. It is reached through the tunnel.
- The address is checked when the configuration is loaded. It is refused if it is missing, not usable, the client's own address, or the outer address of the server, which is reached outside of the tunnel.
- The client never falls back to another DNS server while it is connected. If the DNS server does not answer, names do not resolve.
**Decision (client):**
- `multilink-client` is a library with one loop, like the server. It gets a tunnel device that is ready and never creates an adapter. It changes no Windows setting.
- The configuration names each network by adapter name or LUID. Every socket is bound to the address and, with `IP_UNICAST_IF`, to the adapter. Two phones can use the same address range, and the adapter index tells them apart.
- The client reads the list of adapters every 2 s, and earlier after a socket error. A changed address or a failed socket gets a new socket in the same session. Without any network the session ends, and the client logs in again when one returns.
- A smaller packet size stops the device until the change is verified. If the change fails, packets wait and the client tries again every second.
- Packets for the device wait in order when it is full, at most 1,024. Packets of applications are dropped while there is no connection.
- The private key and the PSK are separate files, encrypted with DPAPI for this computer. Only the account that created them, SYSTEM and Administrators can open files that the client writes.
- The log has no keys, addresses or packets. Errors in the configuration name the line but do not quote it.
**Consequences:**
- The configured DNS server sees the names that the user looks up, from the address of the server.
- This decision does not stop leaks by itself. Setting the DNS server in Windows and the temporary filters (ADR-0009, ADR-0027) follow in the next M4 pull requests.
- The client does not check who can open a key file that somebody else has created. The service reads them only from a protected folder (ADR-0055).
- Whether Windows keeps two phones with the same address range apart needs a field test.
**Alternatives:** A DNS proxy on the server (more code and one more exposed service), a built-in list of public DNS servers (a silent fallback), Windows notifications instead of a 2 s check (possible later; the check is needed anyway if a notification is lost).

---

## ADR-0053 — Journal: proof of what belongs to MultiLink

**Status:** Accepted (2026-12-30) by both owners. Accepting it does not approve G3.
**Context:** After a crash the client must remove its own adapter and routes and nothing else. Windows does not say who created a route, an adapter or a driver package. A matching name, GUID or value proves nothing (finding W1).
**Decision:**
- Every change starts with an intent in the journal. It is stored before the change is made.
- The journal is in a folder that only SYSTEM and administrators own and can open. An existing folder with other rules is refused and not repaired. Links are refused. Only one process can hold the folder, and nobody can rename it meanwhile.
- **Adapter and driver:** one record names the GUID of our adapter and our driver package. Without this record, a leftover adapter or driver is refused, whatever its name is. A record with another GUID or driver is refused too.
- **Crash while creating:** the intent says which driver was installed before. If there was none, exactly one package that appeared within 120 s after the intent is ours. Anything else is refused. If creation stops before Wintun is loaded, the earlier record returns, so that the intent cannot excuse a foreign driver.
- **Routes:** an intent also stores the adapter GUID, the boot number of Windows and the uptime. A route is ours if the adapter and the boot number match and the route is as old as the intent, with at most 10 s in between.
- **Address, packet size and DNS** have no age. They count as ours only on our own adapter and before the next restart.
- If a leftover route cannot be judged, nothing is changed and no connection starts. Restarting Windows removes our temporary routes and so resolves this.
- MultiLink never uninstalls a driver.
**Consequences:**
- If another program installs Wintun within 120 s after our crash, its driver is taken for ours. MultiLink then uses it but does not remove it. Windows gives no better evidence.
- A route of ours that was changed or created again counts as foreign and stays until the next restart.
- A driver that Wintun installed later than 120 s, or while the clock was changed, is refused with a message. The user has to remove it.
- The folder above the journal must be protected as well. The service checks it, because normal users can create folders in `%ProgramData%`.
**Alternatives:** Trust the GUID (a copied GUID would be enough), trust the package name (another program with the same Wintun version has the same name), compare values only (would remove identical routes of the user).
**Revisit:** G3, which must check with the real driver when its package folder appears and what Windows keeps after a crash.

### Amendment to ADR-0053 — Identical routes after an interrupted refusal

**Status:** Proposed. The accepted ownership rule and G3 approval status stay in effect.

A second program can install the identical route on the same interface within
10 seconds of our intent. Windows reports a duplicate. Once the journal records
the refusal, recovery knows to leave that route alone. If we crash just before
`reject()`, or saving the refusal fails and we restart before rollback retires
the intent, the disk can still contain only the original intent. The route can
pass the boot, interface, value and age checks. **Recovery may delete the other
program's route.**

We propose documenting this residual risk under the current ownership rule.
Two simulated restart tests reproduce the loss. A journal error identifies the
failed operation and OS code when available. That diagnostic cannot establish
ownership.

---

## ADR-0054 — What the client may change in Windows

**Status:** Accepted (2026-12-30) by both owners. Accepting it does not approve G3. See also ADR-0009 (filters) and ADR-0027 (no kill switch).
**Context:** The code that changes Windows settings runs with administrator rights and cannot be tested on the owners' computers before G3.
**Decision:**
- All changes go through one short list of actions. Everything else is refused before Windows is called:
  - on our adapter: its address, packet size and DNS servers, and the two `/1` routes without a gateway;
  - on any other adapter: only `/32` routes, which the server needs;
  - the temporary filters.
- **IPv6 filters:** outgoing IPv6 is blocked on every adapter. Allowed are loopback, and ICMPv6 and DHCPv6 to the local network (`fe80::/10`, `ff02::/16`). Without these two, the normal IPv6 connection could still be broken after disconnecting.
- **DNS filters** (if DNS goes through the tunnel, `DnsPolicy::Tunnel`): outgoing IPv4 to port 53 is blocked, except on loopback and on our adapter.
- All filters are added in one transaction, in a group of their own. Each rule works without relying on how Windows combines several conditions of the same kind, because Microsoft describes this differently for different versions.
- Routes and the address are not permanent. The feature `network-writer` is off by default. The code behind it is compiled on GitHub, never run.
- The process remembers what it changed itself. The journal alone cannot say this: undoing the removal of a route creates a new route, which is younger than its intent (ADR-0053).
- The filters belong to the process, not to the adapter, and stay when the adapter disappears. For the filters that this process made, its memory alone proves ownership, so it can remove them without the adapter. Everything else on a missing adapter is still not decided or changed, with one exception:
- **Old server route on a missing adapter:** undoing a server change adds the old `/32` routes again. This step is skipped, and its intent is deleted, only if all of these are true: the undo would add a `/32` route, the route is absent, and Windows confirms that the adapter is missing. Nothing of the user is lost, because MultiLink only removes routes that it made itself (ADR-0053).
  - An adapter is missing if Windows does not know it or reports its device as not present, and does not use it for IPv4 either. A failed lookup of its GUID or a failed attempt to add the route is not enough, because Windows can remember the GUID of an unplugged adapter.
  - Any other error or an unclear answer still fails and keeps the intent for a later try.
**Consequences:**
- The filters do not cover encrypted DNS (port 443 or 853) that an application sends by itself. Over IPv4 it goes through the tunnel like other traffic, but not to the configured DNS server.
- Connections that other computers open to this one over IPv6 are not blocked.
- A server that listens on port 53 cannot be used if DNS goes through the tunnel.
- If the client crashes between adding and removing a route during a server change, a `/32` route to a server can stay until Windows restarts.
- A phone that returns later does not get the old server route back by itself. After disconnecting it is not needed. After a failed server change the connection still uses the old server, so the service adds this route again before it uses the phone (ADR-0055).
- An adapter that is switched off in Windows, not unplugged, can still count as present. Cleanup then fails until it is switched on again or the process restarts. G3 has to check what Windows reports in this case.
- Windows can keep the DNS setting of an adapter in the registry after the adapter is gone. It has no effect without the adapter. G3 has to check this.
**Alternatives:** Windows Firewall rules (stay after a crash and could cut off IPv6 for good), NRPT rules (permanent, and applications can ignore them), disabling IPv6 on the adapters of the user (permanent).
**Revisit:** G3, with packet captures.

---

## ADR-0055 — Background service and who may control it

**Status:** Accepted (2026-12-30) by both owners. Accepting it does not approve installing the service.
**Context:** Only a process with administrator rights can create the adapter and change routes, but the user should not need these rights every day. The earlier documents allowed Administrators and Network Configuration Operators.
**Decision (access):**
- Administrators and the Windows user who installed MultiLink may control the service. The user is matched by SID, not by name.
- This user may only connect, disconnect and see the status. Keys, the server, DNS and security settings need an administrator.
**Decision (service):**
- `multilinkd` holds the only connection. `multilink` and later the desktop app send it commands over a named pipe (ADR-0025). There are four: status, plan, connect and disconnect. No command takes a path, an address or a setting, so not even an administrator can change settings over the pipe.
- **Settings** are files in `%ProgramData%\MultiLink`, which only SYSTEM and administrators own and can open. `service.toml` names the adapter GUID and the SID of the allowed user. `client.toml` is the client configuration, with its key files next to it. The service refuses a folder with other rules, links, and names with a path.
- If the allowed user is missing, unknown or not the SID of one user account, only administrators can control the service.
- **Pipe:** nobody can open it over the network. The service asks Windows for the account behind every request. The user cannot create a second instance of the pipe, and the command-line tool checks that SYSTEM owns it, so another program cannot pose as the service. A message has at most 4 KiB, and a request at most 5 s.
- **Confirmation:** connecting needs a plan that lists the changes. A plan is valid once and for 5 minutes. If the networks or settings have changed since, it is refused. Plans and connections are limited to 10 in 10 s.
- **Cleanup:** the service undoes leftovers when it starts and before every plan and connection. If this fails, it does not connect. It undoes everything when the connection ends, when it stops, and after an internal error.
- **Returning network:** before the client uses a network, the service adds the missing `/32` route to the server again, with an intent in the journal (ADR-0053). It never replaces a route of the user, and it never uses its own adapter as a network.
- **Simulation:** `multilinkd simulate` runs the same service with an adapter in memory and a copy of the routes. It has its own pipe, for the current user only, and changes nothing in Windows. The client in it is real and sends packets to the configured server.
- The part for the Windows service manager and the real adapter needs the feature `network-writer`, which is off by default. It is compiled on GitHub, never run. There is no command to install the service.
- The log names commands, results and reasons. It has no keys, addresses, account names or packets, and it is limited to two files of 1 MiB.
**Consequences:**
- The allowed user can switch the whole computer to the tunnel and back, also for other users.
- A program that this user starts has the same rights as the user. The confirmation protects against mistakes, not against such a program.
- Changing the server or the allowed user means editing a file as an administrator. A changed `client.toml` counts from the next connection, a changed `service.toml` after a restart of the service.
- If somebody deletes the server route again and again, the service adds it again every 2 s.
- The service does not connect by itself after a restart of Windows.
- Whether Windows needs the `/32` route at all when a socket is bound to an adapter is a question for G3. If not, this part can go.
**Alternatives:** Network Configuration Operators (a group that no user knows and that allows more), a password (one more secret), settings over the pipe (more code with administrator rights), the crates `windows-service` and Tokio (more dependencies for a few calls).
**Revisit:** M7, when an installer writes `service.toml` and registers the service.

---

## ADR-0056 — Test program and safety gate for G3

**Status:** Accepted (2026-12-30) by both owners. This is not an approval of G3.
**Context:** The code for the adapter, routes, DNS and filters has never run. The first run must happen in a disposable virtual machine and must not be possible anywhere else by mistake.
**Decision:**
- `multilink-g3` carries out the steps of `docs/G3_TEST_PLAN.md`. A test compares the program with the plan, so they cannot differ.
- **Doing nothing is the default.** Without a command it shows the steps. A normal build cannot change Windows, because the feature `network-writer` is off.
- **Gate:** a run needs all of these: a known kind of virtual machine (firmware and processor), Windows 11, administrator rights, no remote session, only the adapters Lab-A, Lab-B and Lab-C with addresses from the documentation networks, and an approval file. A fact that cannot be read counts as a no.
- **Approval file:** the agreed sentence, both owners, the ID of the virtual machine, the SHA-256 of the program, the allowed steps, and a time at most 24 hours ago. The program prints an empty one, but never fills in the sentence, the owners or the steps.
- The person types the name of every step before it starts. The program stores a step before it begins and refuses the next one until `recover` has cleaned up. After a failure it refuses everything.
- The program ends itself before and after every single change, or lets the change fail, and compares all settings with the first step each time.
**Consequences:**
- The file is not a signature. It protects against mistakes, not against a person who fakes it.
- The service, the full certificate rules, and DNS answers through the tunnel are not part of the program. The plan lists them as open.
**Alternatives:** Commands by hand (they bypass the journal and miss crashes between two changes), a signed approval (keys to manage for one test), tests on GitHub (its computers are not disposable for this and have a real network).
**Revisit:** After the first approved run.

---

## ADR-0057 — Quick probes for a silent path

**Status:** Accepted by both owners (2026-12-31). Implemented in PR #34. This does not approve G3 or G4.
**Context:** After a cut, a path stays in use for 2 to 3 s, until two heartbeats are missed. Packets sent on it are lost, and TCP doubles its wait before each retry. In 100 local runs the longest pause was 6.85 s.
**Decision:**
- After the first missed heartbeat, send two more pings, 100 ms apart. If the path stays silent, it becomes `Suspect` after 1.25 times the RTT plus four times its average variation, but at least 100 ms. This is about 1.3 s after the unanswered ping instead of 2 s.
- Any PONG to a ping of this path from the last 10 s ends the sequence, also a late one.
- No early `Suspect` when the path received anything after the answer was due (it is busy or lossy, not cut), when no other path is usable (nothing is gained), or before it had 1.25 times its slowest answer of the last 30 to 60 s. The rule of two missed heartbeats still applies.
- A PONG that arrives after the next heartbeat counts as a sign of life for the health of the path. It gives an RTT sample but no speed, loss or queue sample.
- `Dead` stays at the third missed heartbeat. An early `Suspect` lowers the speed estimate of a loaded path exactly like a normal one.
- No wire change: these are ordinary `PING` and `PONG` messages.
**Evidence (local, GitHub, one emulated machine):** 100 cuts each. Pause before: median 0.99 s, maximum 6.85 s, 2 over 4 s. After: median 0.92 s, maximum 2.08 s, none over 4 s. Cut to `Suspect`: median 2.48 s, then 1.80 s. Cut to `Dead`: 3.48 s, then 3.50 s.
**Evidence (simulated):** see "Quick probes" in `TEST_STRATEGY.md`. With 20% loss, false `Suspect` changes fall from 3.3/3.7 to 0.7/0.8 per minute (client/server). On full links they fall or stay equal in all 16 cases, but one case has one `Dead` change on the server that it did not have before.
**Consequences:**
- A path that needs 1 to about 2 s for an answer is no longer declared `Dead` again and again. It can stay in use, and packets that arrive too late are lost: in some cases with 2 s queues or long delays, 8 to 14% less arrives than before.
- The first long radio stall of a path (1.6 s or more) can still cause one early `Suspect`. After that the path gets more time.
- The other side is not told. Each side judges the path on its own, as before.
**Alternatives:** A shorter heartbeat (more traffic on every idle path, more false alarms), sending lost packets again on another path (the receiver drops them as late), a fixed short limit (wrong for slow phones).
**Revisit:** After the two-phone test. The limits come from simulated links and one emulated machine.

---

## ADR-0058 — A longer route is not a queue

**Status:** Proposed (2026-12-31). Both owners decide. Changes ADR-0044 and ADR-0050. This does not approve G3 or G4.
**Context:** Queue delay is the RTT above the lowest RTT of the last 30 to 60 s. When a mobile network moves a phone to another cell, the RTT can jump and stay high. This looks like a queue that we caused, so the speed estimate was cut to 95% of the delivered rate every second. The queue could not get shorter, because it was not ours. After 2 s the path became `Degraded`, which halves the pacing rate, so less was delivered and the next cut was deeper. About 0.1 of 1 Mbps was left. After the RTT went back, the estimate grew by only 1/8 per second.
**Decision:**
- A real queue gets shorter while the link delivers less than it can. The scheduler adds up how much shorter the queue should have become. If that is more than 100 ms and more than a quarter of the queue, and the queue lost less than half of it, the delay is a longer route.
- A longer route no longer counts as queue delay. The cuts are undone, but only up to the highest rate that really arrived while the delay was there. After a jump of more than 100 ms the estimate may grow at normal speed again.
- The limit for bytes in flight counts the longer round trip.
- The check starts again when the queue grows, and when an answer comes too late to give a sample. It ignores the first sample, which still covers time before the queue.
- All this applies only while no other path without delay could take the traffic. With a second good path the estimate falls as before, and the traffic moves there. This is wanted: packets that lag more than 200 ms are lost (ADR-0048).
- The first cut still happens at once. No wire change.
**Evidence (simulated):** see "Delay jumps" in `TEST_STRATEGY.md`. For jumps of 0.2 to 0.8 s one link now delivers 0.99 to 1.00 of 1 Mbps (median), before 0.09 to 0.11. If both of two links jump, 0.99 to 1.00, before 0.11 to 0.13.
**Evidence (local, GitHub, one emulated machine):** 100 cuts, run [52885654074](https://github.com/Twinion16/MultiLink/actions/runs/52885654074) with this engine on the temporary branch `exp/m5-rtt-jump-sweep`: pause median 0.84 s, p90 1.15 s, maximum 2.09 s, none over 4 s. Before, run [52853979689](https://github.com/Twinion16/MultiLink/actions/runs/52853979689): 0.92 s, 1.56 s, 2.08 s, none over 4 s. So failover did not get worse. The smaller numbers can be chance.
**Consequences:**
- For some seconds after a jump less can arrive. The worst seed delivered 0.85 of 1 Mbps over the 20 s of the jump.
- Jumps of 1 s and more are not better than before. Their answers come after the next heartbeat and give no queue sample (ADR-0057).
- If a link with a 1 s buffer becomes four times slower in the same moment as its RTT jumps, some runs send too much: median 0.8 to 0.9 Mbps into 1 Mbps, but 1.4 to 1.9 in the worst tenth. Before, the collapse hid this. With buffers of up to 300 ms the worst tenth stays at about 1.0.
**Alternatives:** Wait for two samples before the first cut (a 2 s buffer then filled up before the second sample, and the path was declared `Dead` again and again). Use late answers on a single path (repeated jumps of 1 s fell from 0.86 to 0.04 Mbps). Use the rule with two good links too (0.97 fell to 0.52 Mbps for a jump of 0.6 s). All three were measured and dropped.
**Revisit:** After the two-phone test, with real RTT jumps.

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
| 2026-12-26 | M2 protocol constants, validation and handshake rules | Accepted | ADR-0033; 50-byte DATA overhead; MTU floor 576; documented in PROTOCOL.md |
| 2026-12-26 | PONG feedback: delivery rate only on byte increase; interval loss | Accepted | ADR-0034; simulator feedback only, real server pending |
| 2026-12-26 | Reorder single gap deadline (sequential waits) | Accepted | ADR-0035; SIM-007 hold-latency caveat retained |
| 2026-12-26 | Simulator report semantics and NFR caveats | Accepted | ADR-0036; 12/12 scenarios, 92/92 checks default seed and seeds 1–12 |
| 2026-12-26 | M2 deps, dev profile, BSD license allowlist, zeroization deferred | Accepted | ADR-0037; 87 resolved/83 third-party at M2 commit; fuzz not implemented |
| 2026-12-26 | Property-based tests with dev-only `proptest` | Accepted | ADR-0038; 17 property tests; 160 workspace tests; 94 resolved/90 third-party |
| 2026-12-29 | Patch `serde`/`serde_json` and version workspace path deps | Accepted | ADR-0039; clears RUSTSEC-2026-0649/0650/0659; CI run `52515115405` green |
| 2026-12-29 | Partial secret zeroization with `zeroize`; document `snow` boundary | Accepted | ADR-0040; 161 workspace tests; 95 resolved/91 third-party; snow internal state not wiped |
| 2026-12-29 | M3 portable session engine + real UDP loopback transport | Accepted | ADR-0041; `multilink-engine` 16 tests; real loopback UDP only; 177 workspace tests; 96 resolved/91 third-party |
| 2026-12-29 | Resolve v1 overhead/failover/reorder/redundant/scope decisions | Accepted | ADR-0042; protocol & requirement wording clarified; caveats retained |
| 2026-12-29 | Independent Noise cipher-suite vector test | Accepted | ADR-0043; cacophony IKpsk2 BLAKE2s vector passes; full MultiLink interop still pending |
| 2026-12-29 | Path speed estimate separate from delivery rate | Proposed | ADR-0044; amends ADR-0034; simulated evidence only |
| 2026-12-30 | Validate a new path address before using it | Accepted, not implemented | ADR-0045; decided by both owners; protocol change |
| 2026-12-30 | One session per client key | Proposed | ADR-0046; replayed or repeated logins cannot use up sessions |
| 2026-12-30 | Fixed inner addresses and one MTU for all paths | Accepted | ADR-0047; decided by both owners; no wire change; client and server configuration must agree |
| 2026-12-30 | Maximum hold time and a larger replay window | Proposed | ADR-0048; amends ADR-0035; simulated evidence only |
| 2026-12-30 | The receiver learns how long to wait for a slower path | Accepted | ADR-0049; amends ADR-0035 and ADR-0048; no wire change; decided by both owners |
| 2026-12-30 | A lasting queue lowers the speed estimate | Accepted | ADR-0050; amends ADR-0044; decided by both owners |
| 2026-12-30 | Linux server without an asynchronous runtime | Accepted | ADR-0051; `nix` and `toml`; device rules decided, with two Linux exceptions; decided by both owners |
| 2026-12-30 | Wintun trust policy: missing revocation data gives a warning, a revoked certificate blocks | Accepted | ADR-0002 amendment; decided by both owners |
| 2026-12-30 | The client configuration names the only DNS server, reached through the tunnel; no fallback | Accepted | ADR-0052; decided by both owners |
| 2026-12-30 | Windows client: one loop, sockets bound to adapters, DPAPI key files | Accepted | ADR-0052; tested with a fake device and loopback only; decided by both owners |
| 2026-12-30 | Keep the `/32` host routes to the server | Accepted | ADR-0010 amendment; decided by both owners |
| 2026-12-30 | Journal: an intent before every change, and only proven leftovers are ours | Accepted | ADR-0053; simulated, and read-only on Windows; decided by both owners |
| 2026-11-24 | Tauri 2 desktop | Proposed | M6 decision |
| 2026-11-24 | Single-tenant server | Proposed | v1 scope |
| 2026-12-30 | IPv4 only, with temporary filters against IPv6 and DNS leaks | Accepted | ADR-0009 amendment; decided by both owners |
| 2026-12-30 | No kill switch in v1; traffic is unprotected after a crash | Accepted | ADR-0027 amendment; decided by both owners |
| 2026-12-30 | Short list of what the client may change in Windows | Accepted | ADR-0054; simulated, the Windows calls are compiled only; decided by both owners |
| 2026-12-30 | Administrators and the installing user, matched by SID, may control the service. The user may only connect, disconnect and see the status | Accepted | ADR-0055, amends ADR-0025; decided by both owners |
| 2026-12-30 | Service with four commands, protected settings files and a separate simulation | Accepted | ADR-0055; simulated, the part for the Windows service manager is compiled only; decided by both owners |
| 2026-12-30 | G3 test program that refuses to run without a virtual machine and an approval of both owners | Accepted | ADR-0056; simulated, never run for real; decided by both owners |
| 2026-12-31 | Quick probes: a silent path that can be replaced becomes `Suspect` after about 1.3 s | Accepted | ADR-0057; no wire change; local and simulated evidence only; decided by both owners |
| 2026-12-31 | A longer route is not a queue: a link keeps its speed when its delay jumps | Proposed | ADR-0058; changes ADR-0044 and ADR-0050; simulated evidence only; both owners decide |
| 2026-11-24 | Windows 11 only v1 | Proposed | Revisit after v1 |

---

## Open decisions

1. Copyright holder final legal name/entity confirmation (LICENSE files currently use provisional "MultiLink contributors" per ADR-0030).
2. ~~IPv6 at v1: block or carry.~~ Resolved by ADR-0042: IPv4 inner only with explicit IPv6 leak block at v1 (capture verification at M4/G3).
3. ~~Kill switch at v1.~~ Resolved by ADR-0027: none in v1.
4. ~~Multi-user server at v1.~~ Resolved by ADR-0042: single-tenant v1 with client allowlist + deployment PSK.
5. VPS budget/provider.
6. Windows 10 support.
7. Desktop UI framework (Tauri + Svelte vs alternative).
8. Code signing budget.
9. Security contact/PGP.
10. ~~Whether to add header authentication (AAD) or a stateless cookie in v1.1.~~ Deferred to v1.1 per ADR-0042.
11. ~~Whether to add rekeying/key phases in v1.1.~~ Deferred to v1.1 per ADR-0042 (sessions re-established in v1).
12. ~~Whether to add flow affinity/QoS in v1 or v1.1.~~ Deferred post-v1 per ADR-0042.
13. Full key-state zeroization beyond ADR-0040: our `PrivateKey`/`Psk`/config types now zeroize via `zeroize`, but `snow 0.10.3` internal handshake/transport state has no Drop/zeroize API; decide whether to pursue upstream/fork support or a wrapper design, and choose secret storage (DPAPI/Linux permissions) and memory-locking policy in M3/M4.
14. ~~NFR-003 overhead definition~~ Resolved by ADR-0042: target applies to MultiLink 50-byte protocol overhead (passes at 1400/1202); wire overhead including outer IPv4+UDP is always reported alongside with >5% warning.
15. ~~NFR-004 failover measurement start~~ Resolved by ADR-0042: operational target outage-start-to-Suspect ≤2 s; last-successful-PONG-to-Suspect reported separately as diagnostic warning.
16. ~~Reorder timer policy~~ Retained single sequential gap deadline for v1 (ADR-0042); concurrent/adaptive/flow-affinity tuning deferred until M3/M5 measurements.
