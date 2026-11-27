# MultiLink

**System-wide internet bonding for Windows 11.**

MultiLink combines multiple independent internet connections — Wi-Fi, Ethernet, and Android USB tethering — into one logical virtual network interface. Normal Windows applications use the bonded connection without modification.

> **Project status: Milestone 0 approved (G0); G2 complete; G1 complete; M1 in progress.**
> No implementation exists yet. Nothing in this repository has been verified as a working bonding product. The documents below define what will be built, why, and how it will be verified.

---

## The problem

Windows can use only one default route for a given flow. Connecting two phones by USB tethering gives Windows two extra adapters, but it does not combine their bandwidth. Windows NIC teaming is designed for ports on the same switch, not independent WAN links. Native MPTCP does not exist on Windows.

MultiLink is a userspace multipath tunnel:

- A **Wintun** Layer-3 virtual adapter gives Windows one interface to route through.
- A **client engine** sends encrypted IP packets over every available path, bound to the correct physical interface.
- An **aggregation server** on a Linux VPS reassembles the traffic and forwards it to the internet.
- Return traffic is scheduled back across the same paths.

The result is packet-level bonding: a single TCP download can use the sum of the paths, and a path failure does not necessarily break the session.

## Architecture at a glance

```mermaid
flowchart LR
  subgraph L["Windows 11 laptop"]
    A["Applications"] --> W["Wintun adapter<br/>MultiLink 10.77.0.2/24"]
    W --> C["multilink client<br/>discovery · scheduler · crypto"]
    C --> P0["Path 0<br/>Wi-Fi"]
    C --> P1["Path 1<br/>USB tether A"]
    C --> P2["Path 2<br/>USB tether B"]
    U["CLI / desktop UI"] <-->|local IPC| C
  end
  P0 --> I["Internet"]
  P1 --> I
  P2 --> I
  I --> S["Aggregation server<br/>Linux VPS · UDP 51820<br/>TUN 10.77.0.1/24 · NAT"]
  S --> I2["Internet"]
```

See [ARCHITECTURE.md](ARCHITECTURE.md) for components and data flow, and [docs/PROTOCOL.md](docs/PROTOCOL.md) for the wire protocol.

## Documentation

| Document | Purpose |
|---|---|
| [PROJECT_VISION.md](PROJECT_VISION.md) | Product vision, users, principles, non-goals |
| [REQUIREMENTS.md](REQUIREMENTS.md) | Functional and non-functional requirements |
| [ARCHITECTURE.md](ARCHITECTURE.md) | Components, data flow, process model, deployment |
| [TECH_STACK.md](TECH_STACK.md) | Languages, crates, tools, licenses |
| [NETWORKING_RESEARCH.md](NETWORKING_RESEARCH.md) | Candidate technologies and the 10 research questions |
| [THREAT_MODEL.md](THREAT_MODEL.md) | Assets, adversaries, mitigations, residual risk |
| [SECURITY.md](SECURITY.md) | Security policy, key handling, privilege model |
| [IMPLEMENTATION_PLAN.md](IMPLEMENTATION_PLAN.md) | Work breakdown for M1–M3 and outline for M4–M7 |
| [MILESTONES.md](MILESTONES.md) | Milestone goals, deliverables, exit criteria |
| [TEST_STRATEGY.md](TEST_STRATEGY.md) | Unit, simulation, integration, field and security testing |
| [DECISIONS.md](DECISIONS.md) | Architecture decision records and rejected alternatives |
| [PROJECT_STATE.md](PROJECT_STATE.md) | Verified environment report and current state |
| [HANDOVER.md](HANDOVER.md) | How to resume the project |
| [docs/PROTOCOL.md](docs/PROTOCOL.md) | Draft v1 wire protocol specification |

## Verified environment (Milestone 0)

| Item | Result |
|---|---|
| OS | Windows 11 Pro, 10.0.26200.9974, x64 |
| Rust | 1.100.0 (rustup 1.29.3, x86_64-pc-windows-msvc) |
| MSVC build tools / Windows SDK | VS Build Tools 17.14.45; cl 19.44.35230; SDK 10.0.26100.0 |
| Node.js / npm | v26.3.0 / 12.0.1 |
| Git | 2.56.1 |
| Python | 3.12.10 |
| WSL2 | 2.7.10, kernel 6.18.33.2-2, Kali Linux; `/dev/net/tun` works |
| Docker | CLI 29.8.2; daemon not running |
| Administrator | No (privileged operations require explicit approval) |
| Active network | Wi-Fi only (Intel AC 8260, 192.168.29.130/24); IPv4 and IPv6 both reachable |
| IPv6 | Active global IPv6; must be blocked or carried by the tunnel (see PROJECT_STATE.md) |
| USB tethering | Not connected during inspection |

Full details and the verification log are in [PROJECT_STATE.md](PROJECT_STATE.md).

## What is not true yet

- No bonding code has been written or run.
- No Wintun adapter has been created on this machine.
- No aggregation server has been deployed.
- No throughput number in these documents is a real internet measurement. Any performance target is an acceptance criterion, not a result.

## Milestone 1 (in progress)

1. **G1 (complete 2026-11-27):** Rust toolchain and MSVC Build Tools installed and verified. See [PROJECT_STATE.md](PROJECT_STATE.md).
2. **G2 (complete 2026-11-24):** read-only network discovery and limited reachability probes recorded.
3. **M1 deliverables:** `multilink discover --json`, `multilink doctor`, automated tests, and documentation.
4. Connect the two Android phones and enable USB tethering for characterization when convenient.

Route, DNS, firewall and adapter changes remain blocked until **G3** at M4. Exact commands are in [HANDOVER.md](HANDOVER.md). They have **not** been executed.

## License

Selected at G0: **MIT OR Apache-2.0** for MultiLink's own code. The bundled Wintun DLL is distributed under WireGuard LLC's prebuilt-binary license; see [TECH_STACK.md](TECH_STACK.md) and [DECISIONS.md](DECISIONS.md). The LICENSE files and copyright holder will be added when the repository is initialized.

## Security

Do not report security issues in public GitHub issues. See [SECURITY.md](SECURITY.md). A private security contact must be configured before the first release.
