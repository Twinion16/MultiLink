# ARCHITECTURE — MultiLink

**Status:** Milestone 0 approved (G0); living document
**Last updated:** 2026-12-29
**Companion documents:** [docs/PROTOCOL.md](docs/PROTOCOL.md), [DECISIONS.md](DECISIONS.md), [THREAT_MODEL.md](THREAT_MODEL.md)

---

## 1. Architectural summary

MultiLink is a **userspace Layer-3 multipath tunnel**:

- The Windows client owns a **Wintun** virtual adapter.
- Applications send IP packets to that adapter; the client reads them.
- The client encrypts each packet, assigns a session sequence number, and schedules it across one or more **UDP paths**.
- Each path is a UDP socket bound to a specific physical interface, so it leaves through the intended internet connection.
- A Linux **aggregation server** receives the packets, authenticates them, reassembles them, and writes them to a TUN interface.
- The server NATs the traffic to the internet.
- Return traffic is read from the server TUN, encrypted, scheduled across the session's paths, and written back to the client's Wintun adapter.

There is no kernel driver development, no MPTCP dependency, and no requirement for a custom router image.

### 1.1 Why this shape

| Alternative | Why not |
|---|---|
| Windows NIC teaming | Same Layer-2 network only; does not aggregate independent WANs. |
| Windows network bridge | Layer-2 merge, not WAN aggregation. |
| MPTCP | No native Windows stack; WSL2 is a VM workaround, not system-wide. |
| MP-QUIC | RFC 10069 is brand new (Nov 2026); no mature Rust implementation; stream semantics are not a drop-in IP tunnel. |
| WireGuard alone | No multipath; one tunnel per path would add double encapsulation and still need a scheduler. |
| ZeroTier | Mixed MPL/source-available license; overlay network, not a simple internet gateway. |
| OpenMPTCProuter | OpenWrt router image, GPLv3, not a Windows-native client. |
| Application-level download splitting | Only helps selected apps; not system-wide. |

See [NETWORKING_RESEARCH.md](NETWORKING_RESEARCH.md) for the full comparison.

## 2. Component diagram

```mermaid
flowchart TB
  subgraph W["Windows 11 client"]
    UI["Desktop UI (Tauri, M6)"]:::later
    CLI["multilink CLI<br/>discover · doctor · connect · status"]
    SVC["multilinkd service<br/>LocalSystem, M4+"]:::later
    IPC["Local IPC<br/>named pipe, ACL-restricted"]

    subgraph CORE["multilink-core"]
      DISC["Discovery<br/>adapters · routes · USB classification"]
      PROBE["Health probes<br/>RTT · loss · reachability"]
      CFG["Config & secrets<br/>TOML · DPAPI"]
      SCHED["Scheduler<br/>WDRR · pacing · policy"]
      REORDER["Reorder buffer<br/>bounded · timeout"]
      REPLAY["Replay window"]
      CRYPTO["Noise IK handshake<br/>AEAD transport"]
      PATHS["Path manager<br/>state machine · failover"]
      METRICS["Metrics & tracing"]
    end

    TUN["Wintun adapter<br/>MultiLink 10.77.0.2/24"]
    RT["Route & DNS manager<br/>/1 routes · DNS · rollback"]

    UI <--> IPC
    CLI <--> IPC
    IPC <--> SVC
    SVC --> CORE
    CORE <--> TUN
    CORE <--> RT
    SCHED --> S0["UDP socket path 0"]
    SCHED --> S1["UDP socket path 1"]
    SCHED --> S2["UDP socket path 2"]
  end

  S0 --> NET["Internet"]
  S1 --> NET
  S2 --> NET
  NET --> SRV

  subgraph V["Linux aggregation server"]
    SRV["multilink-server<br/>UDP 51820"]
    SSESS["Session manager<br/>auth · path registry"]
    SR["Server scheduler"]
    SRR["Server reorder buffer"]
    STUN["TUN multilink0<br/>10.77.0.1/24"]
    NAT["NAT / forwarding<br/>nftables"]
    SMET["Metrics<br/>Prometheus / JSON"]
    SRV --> SSESS
    SSESS --> SR
    SR --> SRR
    SRR --> STUN
    STUN --> NAT
    SRV --> SMET
  end

  NAT --> NET2["Internet"]

  classDef later fill:#eee,stroke:#999,stroke-dasharray: 4 3;
```

Solid boxes are v1; dashed boxes are planned for a later milestone.

## 3. Module layout (proposed workspace)

```
MultiLink/
├─ Cargo.toml                 # workspace
├─ crates/
│  ├─ multilink-core/         # config, errors, shared types, metrics
│  ├─ multilink-discovery/    # Windows adapter/route enumeration (cfg(windows))
│  ├─ multilink-proto/        # wire format, handshake, replay, reorder, scheduler
│  ├─ multilink-client/       # client engine, path manager, Wintun integration
│  ├─ multilink-server/       # Linux server, TUN, NAT integration
│  ├─ multilink-cli/          # discover/doctor/connect/status/logs
│  └─ multilinkd/             # Windows service wrapper (M4+)
├─ apps/
│  └─ desktop/                # Tauri app (M6)
├─ docs/
│  ├─ PROTOCOL.md
│  └─ diagrams/               # optional exported diagrams
├─ scripts/
│  ├─ dev-setup.ps1           # toolchain check/install plan (not auto-run)
│  ├─ server-setup.sh         # VPS/WSL2 setup with confirmations
│  └─ sim/                    # simulation scenarios
├─ third_party/
│  └─ wintun/                 # signed DLL, LICENSE, SHA256SUMS
└─ tests/
   ├─ integration/            # local UDP client/server
   └─ field/                  # recorded field test plans/results
```

**Update (2026-12-30):** `multilink-server`, `multilink-windows` (Wintun adapter, never run) and `multilink-client` (Windows client loop, tested with a fake device) exist now. `multilinkd` (service) and `multilink-control` (its messages and named pipe) exist too, and `multilink status`, `connect` and `disconnect` control the service. No real computer can connect yet: the code that changes routes, DNS settings and filters, and the entry for the Windows service manager, have only been compiled (feature `network-writer`, off by default), and nothing installs the service. `multilinkd simulate` runs the service without changing Windows. The journal and a read-only view of the Windows settings exist.

**Implementation status (2026-12-29):** the actual workspace has `multilink-core` (M1 Windows discovery/probes/config/doctor), `multilink-cli`, `multilink-proto` (M2: codec, `snow` `IKpsk2` handshake wrapper, replay, transport, reorder, scheduler), `multilink-sim` (M2 deterministic virtual-clock simulator) and **`multilink-engine`** (M3 first slice: portable client/server session state machines — handshake orchestration, session/path management, `PATH_HELLO`/`PATH_ACK`, PING/PONG feedback, scheduler/reorder integration, reconnect, limits/rate-limiting, redundant same-seq copies — plus nonblocking `std::net::UdpSocket` wrappers tested over real loopback UDP). `multilink-discovery`, `multilink-client`, `multilink-server` (Linux TUN/NAT), `multilinkd`, the desktop app, Wintun integration and interface-bound/platform socket code remain planned (M3+/M4); see [PROJECT_STATE.md](PROJECT_STATE.md), [TECH_STACK.md](TECH_STACK.md) and ADR-0041/0042.

`multilink-proto` has no Windows or Linux API dependency and performs no OS I/O; it currently uses `std` and has only been compiled/tested on Windows. `multilink-engine` keeps its session/state-machine core I/O-free and isolates real UDP I/O in `UdpClient`/`UdpServer` (`from_sockets`/`from_socket` allow future platform-bound sockets). This keeps critical logic testable on any platform and portable; see ADR-0033–0042 for M2/M3 rules and gaps.

## 4. Process model

### Milestone 1–3 (development)
- One elevated CLI process for Windows experiments (elevation only when a test needs it).
- One server process in WSL2/Docker.
- No Windows service yet. This keeps the feedback loop short.

### Milestone 4+ (product)
- **`multilinkd`**: Windows service running as `LocalSystem`. Owns Wintun, routes, DNS and the tunnel. Survives user logoff.
- **`multilink` CLI / desktop UI**: unprivileged. Talks to the service over a named pipe that only administrators and the user who installed MultiLink can open (ADR-0055).
- **Per-tunnel service (optional later)**: WireGuard uses one service per tunnel for fault isolation. For v1, one service with one active tunnel is simpler; the service must still isolate failures and clean up on crash.

Rationale: Wintun adapter creation and route/DNS changes require administrator/LocalSystem. A UI running as the user must not hold those privileges. The split also lets the tunnel survive UI crashes.

## 5. Data flow

### 5.1 Connect sequence

```mermaid
sequenceDiagram
  autonumber
  participant U as User/UI
  participant D as Discovery
  participant C as Client engine
  participant S as Aggregation server
  participant W as Windows network stack

  U->>D: Scan adapters
  D-->>U: Paths + health + independence warnings
  U->>C: Connect(profile)
  C->>C: Validate config, load keys, resolve server IPs
  C->>S: Noise IK handshake on initial path (UDP)
  S-->>C: Session ID + transport keys
  loop Each additional path
    C->>S: PATH_HELLO(path_id, if_index, local_ip, mtu)
    S-->>C: PATH_HELLO_ACK(observed_public_ip, path_id)
  end
  C->>W: Create Wintun adapter, assign 10.77.0.2/24
  C->>W: Add 0.0.0.0/1 + 128.0.0.0/1 routes
  C->>W: Configure DNS / IPv6 policy
  C->>S: PING (health baseline)
  S-->>C: PONG (RTT, path stats)
  Note over C,S: Data plane active
```

### 5.2 Outbound packet (client → internet)

1. An application writes to a socket. Windows routes the packet to the Wintun adapter because of the `/1` routes.
2. The client reads the IP packet from Wintun.
3. The flow classifier computes a flow key (src/dst IP, src/dst port, protocol) and consults policy.
4. The scheduler selects one or more paths based on policy, path health, measured capacity, RTT, loss, and in-flight limits.
5. The packet is assigned the next session sequence number, encrypted with the session key and nonce, and framed.
6. The framed datagram is sent on the selected path's UDP socket, which is bound to the physical interface.
7. The server decrypts, checks replay, inserts the packet into the reorder buffer, and releases it in order (or after timeout).
8. The server writes the IP packet to its TUN interface.
9. The Linux kernel forwards/NATs the packet to the internet.

### 5.3 Inbound packet (internet → client)

1. The server reads an IP packet from its TUN interface.
2. It classifies the flow and schedules it across the session's paths using server-side path state.
3. It assigns a server→client sequence number, encrypts, frames and sends.
4. The client decrypts, checks replay, reorders, and writes the packet to Wintun.
5. Windows delivers the packet to the application.

### 5.4 Health and feedback loop

- Each side sends `PING` every 1 s on every registered path, regardless of data activity. At the eight-path limit this is negligible overhead and keeps failure detection uniform.
- `PONG` carries echo timestamps and receiver-side counters: packets received, path sequence gaps, delivered bytes, and estimated queue delay.
- The sender computes:
  - RTT (EWMA and minimum),
  - jitter (RTT variance),
  - loss (path sequence gaps / expected),
  - delivery rate (bytes delivered / time),
  - in-flight bytes and BDP.
- Path lifecycle: `Probing → Ready → Suspect → Dead`; `Degraded` is a health overlay on `Ready` (reduced weight, still scheduled), and `Backup` is a policy state.
- After 2 missed heartbeats (≈2 s), or after 1 missed heartbeat and two unanswered quick probes (≈1.3 s, ADR-0057, proposed), a path becomes `Suspect` and is removed from scheduling immediately; after 3 misses (≈3 s) it becomes `Dead` and its path state is released. It is probed in the background and reinstated after 2 consecutive successes.
- The scheduler reduces a path's weight when its queue delay rises above the minimum RTT plus a threshold, when loss rises, or when the configured rate cap is reached.

## 6. Path selection and scheduling

### 6.1 Default policy: balanced

- Weight for path `i`:
  `w_i = clamp(measured_rate_i, min_rate, configured_cap_i) × health_i × policy_weight_i`
- Deficit round robin (WDRR) over weights, with a token bucket per path for pacing.
- Per-path in-flight cap: `max(2 × MSS, rate_i × min_rtt_i × 2)`.
- A packet is eligible for a path only if the path is `Ready`/`Degraded` and the in-flight cap is not exceeded.
- If no path is eligible, the packet waits in a bounded queue; if the queue is full, the oldest packet is dropped and a counter is incremented.

### 6.2 Policy modes

| Mode | Behavior | Use case |
|---|---|---|
| `balanced` | Weighted per-packet across healthy paths; bounded reorder | General system traffic |
| `throughput` | Aggressive striping; larger reorder window; prefers capacity | Bulk downloads/uploads |
| `latency` | Prefers lowest RTT; flow affinity; minimal reorder | Calls, gaming, interactive |
| `failover` | One primary path; others standby | Stability over speed |
| `redundant` | Duplicate each packet on N paths; first copy wins | Loss-sensitive control traffic |

v1 MUST implement `balanced` and `failover`; `throughput`, `latency` and `redundant` MAY follow if time allows. The policy is configurable per profile and per flow class later.

### 6.3 Reordering

- The receiver keeps a bounded map keyed by session sequence number.
- It releases packets in order while the next expected sequence is present.
- If the next expected packet is missing for longer than `reorder_timeout` (default 5 ms, max 64 ms), it skips the gap and releases later packets.
- The buffer is capped (default 4096 packets / 32 MB); overflow drops the oldest gap and increments a metric.
- Late packets that arrive after a gap was skipped are dropped (counted as `late`), not reinserted, to avoid pathological reordering.
- The reorder buffer is optional per policy; `latency` mode may disable it or use a very small timeout.

Trade-off: waiting for a slow path reduces TCP spurious retransmits but adds latency. The scheduler should avoid spreading a single latency-sensitive flow across paths with very different RTTs; flow affinity is the post-v1 refinement.

### 6.4 Retransmission

There is **no tunnel-level retransmission** for data packets. The tunnel is an unreliable datagram service carrying IP packets:

- TCP inside the tunnel retransmits lost segments.
- UDP applications tolerate loss or implement their own reliability.
- Control messages (handshake, path registration) have their own retry/timeout logic.

This avoids a second reliability layer, reduces latency, and matches the behavior of MPTCP/glorytun-style tunnels. It also means a lost packet is not recovered by MultiLink; the inner protocol decides.

### 6.5 MTU

- Default inner MTU: **1400 bytes**.
- Effective inner MTU = `min(active path MTU) - tunnel overhead`.
- Tunnel overhead (IPv4 outer + UDP + clear header + AEAD tag) is documented in [docs/PROTOCOL.md](docs/PROTOCOL.md); the default 1400 leaves headroom for typical 1500-byte paths.
- Path MTU discovery uses padded probe packets with the DF bit set. If probes fail repeatedly, fall back to 1280 bytes.
- The client sets the Wintun MTU and the server sets its TUN MTU to the negotiated value.
- If a path has a smaller MTU, the global inner MTU is reduced rather than fragmenting inner packets. Fragmentation is a last resort and is documented if enabled.

## 7. Windows integration

### 7.1 Adapter discovery

Use the IP Helper API:

- `GetAdaptersAddresses(AF_UNSPEC, GAA_FLAG_INCLUDE_PREFIX | GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_INCLUDE_ALL_INTERFACES, ...)`
  for friendly name, description, ifType, oper status, addresses, gateways, DNS, metrics, MTU.
- `GetIfEntry2` for media connect state, link speed, and byte/packet counters. **M1 implementation note (2026-12-22):** `GAA_FLAG_INCLUDE_ALL_INTERFACES` also exposes NDIS filter-layer pseudo-interfaces; skip rows where `MIB_IF_ROW2.InterfaceAndOperStatusFlags` bit `0x02` (`FilterInterface`) is set. The live 2026-12-22 verification reported 24 real adapters (9 up, 15 down) after filtering.
- `GetIpForwardTable2` for the route table and default routes.
- `NotifyIpInterfaceChange` / `NotifyRouteChange2` for change events (M1 can poll first, then add notifications).

USB tethering classification:
- Primary evidence: the adapter's PnP identity, resolved read-only via `ConvertInterfaceLuidToGuid` -> network class registry `Connection\PnpInstanceID` -> `CM_Locate_DevNodeW` and CfgMgr32 enumerator/service/parent queries. The classifier exports safe labels (`pnp_bus`, `pnp_service`, `pnp_parent_chain`) and never raw instance IDs/serials.
- USB-tether evidence: service name containing `rndis`, `usbncm` or `tether`; otherwise description/media heuristics such as "Remote NDIS", "RNDIS", "Android USB tethering" or USB plus NDIS/tether/Android. Generic USB Ethernet controllers remain `ethernet`.
- Bluetooth evidence: PnP enumerator starting with `BTH`, service containing `bthpan`, or Bluetooth media/description strings.
- Fallback: user override in read-only JSON config (`adapter_overrides`) or repeatable CLI `--override SELECTOR=CLASS`, applied in memory after file overrides. Valid selectors are a case-insensitive alias, decimal ifIndex or full-width LUID; overrides set `manual` confidence/evidence, later matches win, and unmatched selectors warn.
- The classifier MUST expose its evidence in `discover --json` so false positives are diagnosable.
- **M1 implementation note (2026-12-22):** PnP evidence and manual overrides are implemented and unit/CLI tested (ADR-0031). On the live verification, 16 adapters carried all three PnP evidence kinds (for example Wi-Fi `pnp_bus=PCI`, `pnp_service=Netwtw06`, parent chain `PCI > ACPI > ACPI_HAL > ROOT > HTREE`). Two-phone USB-tether behavior is still pending field characterization; see [docs/M1_DISCOVERY.md](docs/M1_DISCOVERY.md).

### 7.2 Per-path socket binding

For each path:
1. Create a UDP socket (`socket2`).
2. Bind to the interface's local IP and an ephemeral port (or `0.0.0.0` if the IP is not yet known).
3. Set `IP_UNICAST_IF` (IPv4) with the interface index in **network byte order**; set `IPV6_UNICAST_IF` (IPv6) in **host byte order**.
4. Set `IP_DONTFRAGMENT` (IPv4) / `IPV6_DONTFRAG` where available.
5. Disable `SIO_UDP_CONNRESET` so ICMP port-unreachable does not kill the socket.
6. Connect the socket to the server endpoint so ICMP errors are visible and the kernel caches the route.
7. Optionally set `SO_SNDBUF`/`SO_RCVBUF`.

Windows' strong host model (default since Vista) constrains the route lookup to the interface that owns the bound source address. `IP_UNICAST_IF` makes the intent explicit and covers cases where the socket is bound to a wildcard address. Both are used; the implementation verifies the chosen interface with `GetBestInterfaceEx` where possible.

Duplicate private subnets (for example, two Android phones both using `192.168.42.0/24`) are a known risk. Mitigation: bind to the interface IP, set `IP_UNICAST_IF`, add per-interface host routes for the server if needed, and verify with a real two-phone test. If Windows cannot disambiguate, document the limitation and recommend changing one phone's tethering subnet (requires root/OEM support) or using a different path (for example, one phone's Wi-Fi hotspot).

### 7.3 Routing

- Wintun adapter: `10.77.0.2/24`, MTU 1400, metric low.
- Add `0.0.0.0/1` and `128.0.0.0/1` routes via the Wintun interface, next hop `0.0.0.0`, metric 1.
  - These are more specific than the existing `0.0.0.0/0` default route, so they win without deleting the user's default route.
  - They cover the entire IPv4 unicast space as a pair.
- Add `/32` host routes for the resolved server IPs via the physical interfaces/gateways, with a low metric, to guarantee the tunnel transport never loops into Wintun. The per-path sockets are also bound to physical interfaces, providing defense in depth.
- On disconnect: delete only the routes added by MultiLink, in reverse order, and verify the original default route is intact.
- On crash: Wintun removes the adapter when the last handle closes, which removes routes on that interface. A startup reconciliation checks for stale MultiLink routes/DNS and cleans them before connecting.

### 7.4 DNS

v1 policy options:
- `tunnel`: set the Wintun adapter's DNS server to the one in the client configuration and prefer the Wintun interface. It is reached through the tunnel, and there is no fallback to another one (ADR-0052).
- `system`: leave DNS unchanged; document that queries may use physical interfaces and leak.

Temporary WFP filters block port 53 on all adapters except ours (ADR-0054). They end with the process. This requires administrator rights and has not run yet.

### 7.5 IPv6

v1 carries IPv4 only by default. The protocol framing is IP-version agnostic, so IPv6 can be enabled later without a redesign.

If IPv6 is not carried:
- Do not assign an IPv6 address to Wintun.
- Block outgoing IPv6 with temporary WFP filters that end with the process (ADR-0009, ADR-0054).
- Document the chosen behavior and test it. "IPv6 silently leaks around the tunnel" is a release blocker for a privacy-focused release.

### 7.6 Privileges and rollback

- Discovery: no admin.
- Wintun adapter creation, route changes, DNS changes, firewall rules: administrator/LocalSystem.
- Every privileged operation is preceded by a dry-run summary and explicit consent (CLI flag or UI confirmation).
- A journal in a protected folder below `%ProgramData%\MultiLink` has one file per change and one for the adapter and its driver (ADR-0053). On startup, reconcile.
- Wintun's documented behavior: `WintunCloseAdapter` removes an adapter created by `WintunCreateAdapter`. This is the primary crash cleanup mechanism; it must be verified on Windows 11 26200.

## 8. Aggregation server

### 8.1 Components

- UDP listener on `0.0.0.0:51820` (configurable).
- Session manager: handshake, authentication, session table, path registry.
- Replay/reorder per direction.
- Scheduler per session.
- TUN device `multilink0` with `10.77.0.1/24`, MTU 1400.
- NAT/forwarding via nftables (configured by a setup script, not silently by the daemon).
- No DNS proxy. The client configuration names the DNS server (ADR-0052).
- Metrics on `127.0.0.1:9100` (Prometheus) and a JSON status socket/file.
- Structured logs with secret redaction.

### 8.2 Session and path lifecycle

```mermaid
stateDiagram-v2
  [*] --> Handshaking
  Handshaking --> Active: Noise IK OK
  Handshaking --> [*]: timeout / auth fail
  Active --> Active: PATH_HELLO / PATH_UPDATE
  Active --> Degraded: path loss
  Degraded --> Active: path recovers
  Active --> Closing: SESSION_CLOSE / idle timeout
  Closing --> [*]: state freed
```

- Max 8 paths per session.
- Max sessions configurable (default 16 for a small VPS).
- Handshake rate limit per source IP and globally.
- Idle session timeout (default 120 s without any path heartbeat).
- Path source address updates require a valid AEAD packet from the new address; the server does not trust unauthenticated `PATH_HELLO`.

### 8.3 NAT and forwarding

The server needs:
- `net.ipv4.ip_forward=1`
- nftables `postrouting` masquerade on the egress interface
- forwarding allowed from `multilink0` to the egress interface
- MTU 1400 on `multilink0`, with TCP MSS clamping if needed (`tcp mss clamp to pmtu` or an nft rule)

The setup script prints the exact commands and requires confirmation. The daemon does not modify firewall rules implicitly.

### 8.4 Local-first deployment

| Environment | Purpose | Limitations |
|---|---|---|
| WSL2 Kali (verified TUN) | Server development, protocol integration, NAT tests | All paths share the Windows host's WSL virtual link; cannot prove independent public paths |
| Docker (Linux container) | Reproducible server image | Needs `--cap-add=NET_ADMIN --device /dev/net/tun`; daemon currently not running |
| Separate Linux machine | More realistic LAN paths | Still one upstream unless it has multiple WANs |
| VPS (M5) | Real independent paths | Costs money; public exposure; needs hardening |

The same server binary and config are used in all environments. Only endpoint, keys, interface names and firewall rules change.

## 9. Failure modes and recovery

| Failure | Expected behavior |
|---|---|
| One path loses connectivity | Heartbeats fail; path becomes `Suspect` after 1.3 to 2.3 s and leaves the scheduler; `Dead` after ~3 s; session continues on remaining paths. |
| Path recovers | Probes succeed twice; path returns as `Ready`; weight ramps up gradually. |
| Server process restarts | Client heartbeats fail; client reconnects with backoff; new session; TCP connections inside the tunnel break (expected). |
| Client process crashes | OS closes Wintun handle; adapter and its routes are removed; startup reconciliation cleans stale DNS/routes. |
| Client machine sleeps | Sockets may be invalid; on resume, paths are re-probed and re-registered; session may need rehandshake. |
| NAT rebinding | Path source port changes; client re-registers; server updates endpoint after authentication. |
| Duplicate/replayed packet | Replay window rejects; metric incremented; no forwarding. |
| Reorder buffer overflow | Oldest gap skipped; metric incremented; tunnel continues. |
| MTU black hole | PMTU probe fails; fallback to 1280; if still failing, path marked degraded and user is warned. |
| DNS leak | Detected by test; release blocker for privacy mode; mitigation via tunnel DNS/WFP. |

## 10. Deployment topologies

### 10.1 Development (M1–M3)

```
Windows laptop (client) ── UDP ──> WSL2 Kali (server, TUN, NAT)
```

All paths may share the WSL virtual link. This validates protocol, scheduling, reordering, failover logic and server integration — **not** real internet aggregation.

### 10.2 Target (M5+)

```
Phone A (Wi-Fi) ──USB tether──┐
Phone B (5G)   ──USB tether──┤
Laptop Wi-Fi ─────────────────┼──> Internet ──> Linux VPS (server, NAT) ──> Internet
                              │
                              └── client scheduler
```

Paths must be independent (different public IPs/upstreams) to add capacity. The server's uplink must have enough bandwidth to carry the aggregate.

## 11. Observability

Client:
- Per-path: status, RTT (min/avg/p95), jitter, loss, delivery rate, configured cap, weight, in-flight bytes, reorder stats, data used.
- Aggregate: throughput, packets, drops, reorder drops, session uptime, server RTT.
- Events: path up/down, session connect/disconnect, route/DNS changes, errors.

Server:
- Sessions, paths per session, observed public IP per path, throughput per path, loss, reorder stats, handshake failures, auth failures, NAT errors, CPU/memory.
- Prometheus metrics on localhost; JSON snapshot for the CLI.

Logging:
- Structured (`tracing`), JSON optional, rotation, levels.
- Redaction of keys, PSKs, tokens, full packet payloads, and private IPs if the user enables privacy mode.

## 12. What is deliberately not in the architecture

- No custom kernel driver. Wintun is the v1 virtual adapter.
- No MPTCP dependency. The server uses standard TUN/NAT.
- No application proxy or per-app configuration. System-wide routing is the product.
- No blockchain/token/account system.
- No silent background changes to the user's network configuration.

## 13. Open architecture questions

1. Wintun compatibility and behavior on Windows 11 build 26200 (verify in M4).
2. Whether two Android RNDIS adapters with duplicate `192.168.42.0/24` subnets can be used simultaneously with `IP_UNICAST_IF` (verify in M1/M5).
3. Whether DNS via interface settings is sufficient or a WFP/NRPT rule is required for no-leak behavior.
4. Whether the server should use one UDP socket or one socket per path (one is simpler; per-path sockets may improve RSS/CPU scaling).
5. Whether flow affinity is required in v1 for acceptable TCP performance on asymmetric paths.
6. Whether the first UI should be Tauri or a pure-Rust immediate-mode UI (M6 decision).
7. Whether the server should support multiple clients in v1 or remain single-tenant.
