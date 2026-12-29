---
name: multilink-ui
description: MultiLink backend/desktop UI contract and data semantics owned jointly with Antigravity. Use when defining or reviewing backend status/metrics/diagnostics used by the desktop UI or coordinating UI-facing changes.
---

# MultiLink UI Boundary (backend contract)

Use when backend data will be consumed by the desktop app or when discussing `docs/UI_BACKEND_CONTRACT.md`.

## Ownership

- **Antigravity owns:** `apps/desktop/**`, UI-specific components/styling, `docs/UI_BACKEND_CONTRACT.md`, frontend tests and desktop UX documentation.
- **OpenCode (backend) owns:** `crates/**`, Rust protocol/networking/session/metrics/diagnostics, backend docs/CI.
- **Never edit Antigravity's files** (including `docs/UI_BACKEND_CONTRACT.md`) from backend work. If a backend field/semantics change is needed, coordinate with Antigravity through the contract rather than silently changing names/meaning.
- Keep the backend interfaces stable and documented: adapter discovery, connection status, per-path throughput, combined throughput, latency, packet loss, active path info, server status, connect/disconnect lifecycle, errors and diagnostics.

## Truthfulness and labeling rules

- Never report simulated, synthetic, cached or stale values as real live application/network values. Every metric/status carries timestamp/freshness and evidence source (`simulated`, `local`, `field`/live or `stale`/`unavailable` as appropriate) so UI can label it correctly.
- Absent/unavailable data must be explicit (`null`/error state), never invented zeros that look measured.
- Per-path and combined throughput must be distinguishable; define units (bps/bytes, per second window), interval/window and timestamp clearly.
- Connection lifecycle states must be explicit and truthful (e.g. disconnected, discovering, connecting/handshaking, connected, degraded, reconnecting, disconnecting, error) with actionable error text that never contains secrets/keys/PSKs/payloads/private addresses unless explicitly safe.
- Path set is dynamic and may contain more than 2–3 paths/adapters; do not hard-code a fixed device/path count in backend status, config or contract. Existing v1 wire `MAX_PATHS=8` is a protocol limit to review/extend, not a UI/product cap.
- Server status/metrics must not expose secrets or raw session keys; logs/diagnostics require redaction and user preview (M6).

## Suggested data domains (coordinate exact schema in contract)

- **Adapters:** discovered adapters/classes/evidence, interface index/LUID/alias, up/down, link speed, selected/eligible status, warnings (duplicate subnets/shared gateway/manual overrides).
- **Connection:** lifecycle state, session id (opaque/non-secret), server endpoint metadata, connected-since, uptime, reconnect/backoff info, error/diagnostics.
- **Paths:** per path id/label/interface, health (`Ready`/`Suspect`/`Dead`/`Degraded`), backup flag, RTT/SRTT, jitter, loss, queue delay, delivery rate, scheduled/delivered bytes/packets, in-flight/queued, last-seen, endpoint sharing warnings.
- **Aggregate:** combined throughput (measured), protocol/wire overhead, packet/byte totals, queue drops, reorder/skip/late counters, freshness/timestamp.
- **Lifecycle actions:** connect/disconnect/retry/diagnostics; privileged changes must show dry-run/confirmation and are M4/G3; UI is an unprivileged client of the future service, never creates adapters/changes routes itself.

## Backend implementation guidance

- When M3/M4 engines expose status, use serializable structs (serde) with explicit units/optional fields and no raw secrets; add JSON contract tests and stable error codes.
- Keep metrics accounting consistent with protocol/simulator (`run-wide vs session-scoped` semantics documented; distinguish per-path vs aggregate; preserve simulated label for simulator output).
- Any backend change affecting UI contract requires coordinated update (Antigravity edits `docs/UI_BACKEND_CONTRACT.md`); backend must not break existing consumers silently.
- Never fabricate example values in production paths; test fixtures use synthetic data and are labeled synthetic/test.
