# PROJECT VISION — MultiLink

**Status:** Milestone 0 approved (G0); living document
**Last updated:** 2026-11-24
**Owner:** Project maintainer (user)

---

## 1. Vision

Make multiple independent internet connections behave like one reliable, fast, secure network connection for an entire Windows computer — without changing applications, and without hiding what the software is actually doing.

The target experience:

1. Connect two Android phones by USB and enable USB tethering.
2. Open MultiLink.
3. MultiLink discovers the usable paths and shows their health and independence.
4. Press **Connect**.
5. Windows applications use one virtual adapter backed by all paths.
6. If one path degrades or disappears, traffic continues on the others.
7. Press **Disconnect** and every system change is removed.

## 2. Why this project exists

Windows has no supported way to aggregate independent WAN links:

- **NIC teaming** is for server ports on the same Layer-2 network, not independent internet connections.
- **Network bridging** does not add WAN bandwidth; it merges segments.
- **MPTCP** is not implemented in the Windows TCP stack. Running it in WSL2 is a VM workaround, not system-wide Windows networking.
- **Route metrics** select one path per flow; they do not bond.
- **Ordinary VPNs** pick one underlying route.

Application-level download accelerators (for example, HTTP range splitting) can speed up one download, but they do not give every Windows application a bonded connection.

MultiLink fills that gap with a packet-level multipath tunnel and a Windows Layer-3 virtual adapter.

## 3. Target users

### Primary
A technical Windows user with:
- one Windows 11 laptop,
- two Android phones with independent internet connections (for example, home Wi-Fi on one phone and mobile data on the other),
- USB cables,
- a Linux VPS or a willingness to run a local aggregation endpoint for testing.

### Secondary (later)
- Home-lab and field users who need resilient connectivity (remote work, live streaming, events).
- Small teams that want an open-source alternative to proprietary channel-bonding products.

### Not the target user
- Someone who wants anonymity or censorship circumvention as the primary goal.
- Someone who expects a zero-configuration consumer product with no server.
- Someone who needs a Layer-2 Ethernet bridge.

## 4. Product principles

1. **Real networking first.** A working tunnel with measured throughput and failover beats a polished dashboard with simulated numbers.
2. **System-wide, not app-specific.** The virtual adapter is the product boundary; applications must not need per-app proxies.
3. **Honest measurement.** Simulated tests are labeled simulated. Real internet numbers are reported with topology, devices, carriers, time, and caveats.
4. **Least privilege and explicit consent.** Discovery is read-only. Adapter, route, DNS and firewall changes require administrator approval and a clear preview.
5. **Safe rollback.** Disconnect and crash recovery must remove the adapter, routes and DNS changes. The user's existing network configuration is preserved.
6. **Security and privacy by default.** Traffic is encrypted end-to-end between client and aggregation server. Keys never appear in logs. DNS and IPv6 leaks are treated as bugs.
7. **Open source and auditable.** The protocol, threat model and limitations are public. Third-party licenses are respected.
8. **Modular and testable.** Protocol, scheduler, discovery and platform integration are separate modules with independent tests.
9. **No magical claims.** "Bonding" means packet-level aggregation with a remote endpoint. It cannot exceed the capacity or reliability of the underlying paths, and it cannot fix a carrier that blocks tethering.

## 5. Success criteria

### Technical success (Milestone 5)
With two independent paths and a controlled test:
- A single TCP flow through the tunnel achieves **at least 90% of the sum of the paths' measured capacities** in a low-loss, low-latency-variance test, and **clearly exceeds the best single path** in a real two-phone test.
- Killing one path mid-transfer causes **no permanent session loss** and recovery within the documented failover target.
- The virtual adapter carries normal Windows traffic (HTTP, DNS, ICMP) without per-application configuration.
- Disconnect leaves no MultiLink adapter, routes or DNS entries behind.
- Overhead is measured and documented (target: ≤5% at 1400-byte inner MTU).

### Product success (Milestone 6–7)
- A user can go from "phones connected" to "bonded" in under two minutes after initial setup.
- The dashboard shows per-path and aggregate statistics that match independent measurements.
- A new user can deploy the server from the documentation without reading the source.
- Security review finds no critical or high-severity issues in the protocol or privilege model.

### Project success
- The architecture and limitations are understandable to another engineer without the original author.
- Every claimed feature has a test or a field report attached.

## 6. Non-goals

- **Anonymity network.** MultiLink is not Tor. The aggregation server sees traffic in the clear after decryption, like a VPN exit.
- **Bypassing carrier tethering restrictions or billing.** Users are responsible for their carrier terms.
- **Layer-2 bridging or LAN extension.** Wintun is Layer 3.
- **Windows kernel driver development in v1.** We use Wintun; no custom kernel driver unless a validated need appears.
- **macOS/Linux/Android client in v1.** Windows 11 is the first client. The server is Linux.
- **Global server mesh / multi-hop routing.** One client to one aggregation server initially.
- **Per-application split tunneling in v1.** Possible later via WFP or a proxy mode.
- **Guaranteed speed.** Bonding adds capacity only when paths are genuinely independent and the server is not the bottleneck.

## 7. Long-term roadmap

| Phase | Scope |
|---|---|
| v0.1 (M1–M3) | Discovery CLI, protocol core, local server, simulation |
| v0.2 (M4–M5) | Wintun integration, real two-phone bonding over a VPS |
| v1.0 (M6–M7) | Desktop app, configuration, diagnostics, hardening, release |
| Post-v1 | IPv6 parity, flow affinity/QoS modes, redundant mode, FEC, multi-user server, additional platforms |

## 8. What "done" means for Milestone 0

Milestone 0 is done when:
- the environment is inspected and recorded,
- the candidate technologies and licenses are researched with primary sources,
- the architecture, protocol direction, threat model, milestones and test strategy are documented,
- the biggest risks and unresolved questions are explicit,
- and the user has reviewed and approved the direction **before** implementation starts.
