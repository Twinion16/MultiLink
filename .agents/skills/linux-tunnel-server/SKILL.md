---
name: linux-tunnel-server
description: Linux TUN/NAT aggregation server design, WSL2 constraints and server code. Use when implementing or testing the server, TUN/NAT/nftables scripts, Linux networking, or local integration harnesses.
---

# Linux Tunnel Server (MultiLink)

Use for M3 server work, Linux networking scripts, WSL2/Kali testing and future VPS deployment planning (G4).

## Environment constraints (verified)

- The WSL2 distro `multilink-dev` (Debian 13, on drive E:) has the build and network tools and Rust 1.100.0. `/tmp` is emptied whenever WSL stops. Leave `docker-desktop` alone.
- Installing more packages, changing the WSL configuration or creating another distro needs an approved plan (see `AGENTS.md` §6).
- This is a 2-core/4-thread, 7.8 GB laptop; do not run WSL2, Docker and MSVC builds together.
- WSL2 shares the Windows host uplink; WSL2/local results are **local/shared-uplink**, never independent-path or internet aggregation evidence. `localhost` UDP forwarding into WSL2 is not guaranteed; use the VM IP or mirrored networking when needed (verify first).
- No VPS, public UDP exposure, firewall changes or paid services before G4 approval. No admin changes on Windows.

## Target server architecture

- Binary/package: `multilink-server` (M3), same protocol crate `multilink-proto`.
- TUN device `multilink0` (Layer 3), server tunnel address `10.77.0.1/24`; client tunnel address `10.77.0.2/24` (proposed). Server reads/writes raw IP packets from TUN, wraps/unwraps as MultiLink `DATA` inner payloads.
- Single UDP socket on port **51820** for v1; identify a path by `session_id` and `path_id`; its source address may change (docs/PROTOCOL.md §6.1). Do not reject a repeated path ID, and do not require DATA to arrive from the address of the path named in its header: that breaks NAT changes and redundant mode.
- **Session/path manager:** authenticate `HANDSHAKE_INIT` using server static key + PSK + client public-key allowlist (`key_id` is only a lookup hint; verify after Noise); enforce protocol version 1, ±120 s timestamp tolerance with caller-supplied `now_us`, `session_id != 0`, rate limits (v1 defaults: max 5 handshakes/s per source IP, 100/s global, max 16 sessions configurable, max paths configurable—do not bake a new fixed product device/path cap; v1 wire `path_id` 0–7/`MAX_PATHS = 8` is a protocol constraint to review/extend), idle timeout 120 s.
- Track per-session/per-path endpoint, health/metrics, `PATH_HELLO`/`PATH_ACK` registration (including NAT rebind/interface change), `PING`/`PONG` heartbeat/feedback, `SESSION_CLOSE`/`ERROR`, reconnect handling and cleanup. Control packets processed immediately after AEAD, never delayed by data reorder; their `seq` recorded for reorder skipping.
- **Data plane:** global session `seq`, per-path header/path_id, replay window per direction, AEAD encrypt/decrypt via `TransportSession`/`snow` `TransportState`, bounded reorder buffer (default 5 ms/max 64 ms, 4096 pkts/32 MB) before writing in-order inner IP packets to TUN. No tunnel retransmission.
- **Feedback:** implement the PONG semantics from `docs/PROTOCOL.md` §9.7 / ADR-0034 (RTT, interval loss with cumulative fallback/reset, delivery rate only when echoed `rx_bytes` increases, queue delay). Echo per-session monotonic counters.
- Separate platform-independent server core/session logic from Linux TUN/nftables/signal code where practical so it can be tested on Windows with fake TUN/UDP transports and compiled/linted on both platforms.

## NAT / forwarding / nftables script rules

- M3-T3 script must print exact commands, require explicit confirmation, and have rollback; never run `nft flush ruleset` on a machine you do not own or blindly wipe unrelated rules. Use owned table/chain names (e.g. `inet multilink`) and only modify/delete what MultiLink owns.
- Enable IPv4 forwarding, masquerade `10.77.0.0/24` out the WAN interface, clamp MSS/MTU appropriately; document interface discovery and parameters. Do not alter host DNS/firewall beyond owned rules without consent. IPv6 at v1 is proposed blocked/leak-tested (open decision; capture at M4/G3).
- Logs must never contain keys, PSKs, plaintext payloads or secrets. Metrics/status JSON should expose sessions, paths, throughput, loss, RTT, health with clear simulation/local distinction.

## Current code (2026-12-30)

- `crates/multilink-server`: `config` and `keys` (TOML, separate key files), `service` (one turn of the loop, portable, tested with a fake device), `linux` (TUN, `ppoll`, signals), `journal` (JSON log), `status` (JSON file). Decisions: ADR-0051.
- `scripts/linux/server-network.sh`: `show`, `apply`, `remove`.
- End-to-end tests in `crates/multilink-server/tests/netns` need root: `cargo test --release -p multilink-server --test netns -- --ignored`.
- Results and known limits: `docs/M3_LOCAL_TEST_REPORT.md`.

## M3 vertical slices (see `IMPLEMENTATION_PLAN.md`)

1. M3-T1 Linux UDP server skeleton + TUN `multilink0`, config, graceful shutdown.
2. M3-T2 session/path manager (handshake, allowlist, path registry, limits).
3. M3-T3 nftables/forwarding script + docs (confirmation + rollback).
4. M3-T4 real UDP client engine integration; two local paths; scheduler/reorder wired.
5. M3-T5 integration tests: 2 paths, path loss, reconnect, reorder, MTU, metrics (INT-001..012).
6. M3-T6 metrics, structured logs, status JSON (no secrets).

**M3 exit criteria:** client+server run in WSL2 with TUN/NAT; two local paths carry one TCP flow in order; path kill fails over within target while session survives; server restart reconnects within target; throughput/overhead measured in local topology and labeled local/shared-uplink; no Windows system changes.

## Local integration rules

- Prefer unprivileged loopback UDP tests first (Windows or Linux) to verify session/path/encryption/reconnect logic without TUN/admin.
- TUN/nftables/`tc netem` changes only inside WSL2/Linux namespace with recorded commands and restore; do not touch Windows routes/DNS/firewall.
- Docker (if later used): `--cap-add=NET_ADMIN --device /dev/net/tun`, never `--privileged`, no baked secrets.
- Record evidence with commit, date, commands, topology and label **local**; never claim independent internet aggregation from localhost/WSL2.
