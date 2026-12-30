---
name: multilink-architecture
description: MultiLink system architecture, crate boundaries, dynamic path model, data flow and ADR/documentation rules. Use when designing components, adding crates/modules, changing protocol/session/engine interfaces, or coordinating backend/frontend boundaries.
---

# MultiLink Architecture

Use this skill for component design, crate/module placement, interface changes, data-flow decisions and cross-agent coordination.

## Product shape

MultiLink is a Windows 11 userspace multipath tunnel:

- **Client side (Windows):** Wintun L3 adapter (future, G3) + client engine that sends encrypted IP packets over multiple independently bound UDP paths (interface-bound sockets).
- **Server side (Linux):** TUN device + NAT/nftables aggregation server receiving/sending tunnel packets over UDP; same protocol/session semantics.
- **Shared protocol core:** `multilink-proto` (codec, Noise `IKpsk2` handshake, replay window, session transport, bounded reorder, WDRR scheduler) with no OS/network I/O.
- **Control/UI:** CLI first; privileged Windows service/CLI IPC in M4; desktop UI in M6 (Antigravity owns `apps/desktop/**`).
- **Goal:** maximum practical aggregate application throughput, system-wide via the virtual interface. No arbitrary fixed number of devices or paths.

Do not replace this with a Plexo-style download manager, a proxy, or a simulator-only product. Plexo is research reference only.

## Current workspace map

| Crate / path | Responsibility | Notes |
|---|---|---|
| `crates/multilink-core` | M1 read-only Windows discovery, classification/PnP evidence, config/overrides, doctor, interface-bound TCP probes | Windows APIs behind current code; tests compile/run on Windows; keep `windows-sys` features minimal |
| `crates/multilink-cli` | `multilink` binary: `discover`, `doctor`, `probe` | Read-only; no privileged commands |
| `crates/multilink-proto` | Wire codec, `snow` `IKpsk2` wrapper, replay, transport, reorder, WDRR scheduler | Pure library; no OS I/O; shared by client/server/simulator |
| `crates/multilink-sim` | Seeded virtual-clock simulator and 12 scenarios | Simulator-only feedback/metrics; label all results **simulated** |
| `crates/multilink-client` | Windows client loop: config, DPAPI key files, sockets bound to adapters, reconnect, status | Takes a ready `TunnelDevice`; never creates an adapter or changes Windows settings; loop also compiles and is tested on Linux |
| Planned M3+ | Portable client/server session/engine core, Linux server (`multilink-server`), UDP transport adapters, TUN/Wintun adapters, Windows service, desktop UI | Do not create Windows/priviliged integration before gates |

## Boundaries and separation rules

1. **Portable engine vs platform adapters.** Keep handshake/session/path registry/scheduler/reorder/feedback/tunnel packet processing portable and testable on any OS. Isolate Windows APIs (`wintun`, Win32 route/DNS/IP helper, UDP interface binding) and Linux APIs (tun, nftables, `/proc`, systemd) behind narrow modules/traits. Platform crates depend on protocol/engine, never the reverse.
2. **No OS I/O in `multilink-proto`.** Timestamps/randomness are caller-supplied or injected. Keep deterministic behavior in core logic.
3. **Dynamic path/device model.** Paths are a dynamic set with stable `path_id`s and per-path state; do not bake in fixed counts like 2 or 3 paths in config/UI/engine. Current v1 wire `path_id` is 0–7 and `MAX_PATHS = 8`; treat that as a protocol limit to review/extend (wire change requires ADR/protocol/tests), not a product device limit.
4. **Single source of truth for constants.** Protocol constants live in `multilink-proto` and are mirrored in `docs/PROTOCOL.md`. Any wire/semantic change updates both plus tests and an ADR in `DECISIONS.md`.
5. **Frontend contract.** Backend provides stable, truthful data; `docs/UI_BACKEND_CONTRACT.md` is owned by Antigravity. Do not edit UI files or the contract silently. See `.agents/skills/multilink-ui/SKILL.md`.
6. **No fake data.** Distinguish simulated (virtual clock/model), local (loopback/WSL2/shared uplink), and field (real independent paths). Every status/metric surface must preserve that distinction.
7. **Security and secret boundaries.** Protocol security lives in `multilink-proto`; secrets never appear in logs/diagnostics; privileged operations stay behind G3/G4/G5 gates (`AGENTS.md` §6).

## Data flow (target)

1. **Handshake:** client sends `HANDSHAKE_INIT` (Noise `IKpsk2`, pinned server key, allowlist + PSK on server, INV payload with timestamp/version/caps/label); server authenticates, checks allowlist/version/timestamp/limits, responds with `HANDSHAKE_RESP` carrying server-assigned `session_id`, MTU, caps, label; both derive `TransportState`.
2. **Paths:** after session establishment, client sends encrypted `PATH_HELLO` per path; server authenticates via AEAD, records observed UDP endpoint + local metadata, replies `PATH_ACK`. Re-registration handles NAT rebind/interface change. Client selects paths dynamically; server enforces configured path/session caps with typed error status.
3. **Health/feedback:** periodic encrypted `PING`/`PONG` on every path (1 s default; Suspect after 2 misses, Dead after 3). PONG carries echoed timestamps, per-path counters, queue delay; client derives RTT/loss/delivery rate/queue delay and updates scheduler health/metrics. Dead paths probe every 2 s and recover after 2 consecutive PONGs.
4. **Data plane:** inner IP packets from TUN/Wintun are wrapped as `DATA` (global session `seq`, per-path `path_id`, `flags`, timestamp) → scheduler picks path(s) → UDP datagram; receiver validates header/replay, AEAD decrypts, feeds reorder buffer/control handlers, writes in-order inner packet to TUN/Wintun. No tunnel retransmission; inner protocols recover loss.
5. **Session lifecycle:** reconnect/backoff on server restart or failure; session-scoped state resets on new session; rate/session/idle limits; graceful `SESSION_CLOSE`; clean TUN/socket/thread cleanup.

## Interface/decision checklist

Before changing architecture:

- Which milestone/task does this serve (M2 closure vs M3 vertical slice)?
- Does it require a protocol/wire/state-machine change? If yes → update `docs/PROTOCOL.md`, `multilink-proto`, tests/vectors and `DECISIONS.md` ADR; request independent review for major protocol/security changes.
- Does it affect backend/UI data semantics? Coordinate via `docs/UI_BACKEND_CONTRACT.md` (Antigravity owner); do not edit UI files.
- Does it touch Windows/Linux privileged state? Stop; follow gate plan (`AGENTS.md` §6).
- Is it deterministic/testable without real network first, then local loopback/WSL2? Add unit/property/simulation/integration tests and label evidence.
- Did you update living docs (`PROJECT_STATE.md`, `HANDOVER.md`, `TEST_STRATEGY.md`, etc.) with what is verified vs pending?

## Known accepted limitations to keep visible

- Simulator results are simulated; no real UDP/client/server/Wintun exists as of M2 baseline.
- `snow 0.10.3` internal key state is not Drop-zeroized; only `Debug` redaction and eventually partial zeroization of our own secret types are possible without a design/upstream change.
- Reorder single-gap deadline can compound holds (SIM-007 caveat); NFR-003 overhead denominator and NFR-004 failover reference point are open decisions in `DECISIONS.md`.
