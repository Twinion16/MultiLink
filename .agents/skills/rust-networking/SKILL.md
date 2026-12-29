---
name: rust-networking
description: Rust workspace conventions for MultiLink networking code (async/UDP, timers, errors, bounds, cancellation, tests, dependencies). Use when implementing or reviewing Rust crates, the client/server engine, socket handling, timers or state machines.
---

# Rust Networking (MultiLink)

Use for Rust implementation in `crates/**`, especially M3+ real UDP client/server engines, timers, sockets and state machines.

## Environment and commands

- Windows 11 x64, Rust 1.100.0 (`rust-toolchain.toml`), 2 cores/4 threads, 7.8 GB RAM. Keep builds practical; do not start WSL/Docker/containers concurrently with builds.
- Workspace root: `C:\Users\Laptop\Projects\MultiLink` (backend branch `agent/opencode-core`).
- Verify every change with:
  `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `pwsh -NoProfile -File scripts/check-licenses.ps1`.
- Check `$LASTEXITCODE` explicitly in PowerShell. Do not hide warnings or weaken tests.
- Look up current crate API docs (Context7) before using new `tokio`/`snow`/socket APIs; do not guess from stale memory.

## Current dependencies and policy

- Runtime: `anyhow` (CLI/app error reporting), `clap` derive, `serde` derive, `serde_json`, `snow 0.10.3` (Noise, features std/use-chacha20poly1305/use-blake2/use-curve25519/use-getrandom), `sha2` (key_id), `getrandom`, `windows-sys` (currently only M1 discovery features).
- Dev-only: `criterion`, `proptest` (`default-features = false`, feature `std`), `serde_json` etc.
- Root `Cargo.toml`: `resolver = "2"`, `[profile.dev.package."*"] opt-level = 2` (deps optimized, workspace crates unoptimized). Keep workspace path deps with both `path` and `version = "0.1.0"` so `cargo-deny` wildcard ban stays clean.
- License allowlist: MIT, Apache-2.0, Unlicense, Unicode-3.0, BSD-2-Clause, BSD-3-Clause. Any dependency change → `Cargo.lock`, `THIRD_PARTY_NOTICES.md`, `scripts/check-licenses.ps1` and CI (`cargo-deny`) must pass. Do not add unreviewed crates or pull in heavy runtimes unnecessarily.
- Prefer adding crates only when needed; M3 likely needs async runtime/networking crates (`tokio` etc.) — evaluate minimal features, license and binary size; avoid `unsafe` unless isolated and justified.

## Coding rules

- **Keep protocol core I/O-free.** `multilink-proto` performs no sockets, files, clocks or OS calls. Timestamps/RNG are passed in. New engine/session logic should be portable and testable with fake clock/transport where practical.
- **Typed errors, fail closed.** Use explicit error enums (`CodecError`, `HandshakeError`, etc.) for protocol/parser paths; reserve `anyhow` for app/CLI context. Never `unwrap`/`expect` on untrusted input or runtime network state; use checked/saturating arithmetic for sequence/size/time math.
- **Bounds everywhere.** Validate packet length, path/session/control counts, queue/buffer sizes and timeouts before allocation/state change. Avoid unbounded `Vec`/`HashMap` growth from remote input; enforce configured limits with explicit errors/counters.
- **No wall-clock in core.** Use monotonic microseconds supplied by callers/engines; `std::time::Instant` only at I/O engine boundary if needed. Simulator uses virtual clock.
- **Cancellation and shutdown.** Long-running server/client loops need explicit shutdown/close paths, no orphan tasks, no blocked joins; drop sockets/TUN handles cleanly. Use timeouts and bounded channels.
- **Async discipline (M3+):** don't hold `std::sync` locks across `.await`; prefer `tokio` primitives appropriately; avoid spawning per-packet tasks; batch/serialize per session where possible to keep a 2-core laptop viable.
- **UDP specifics:** remember UDP is connectionless/unreliable; handle `WouldBlock`, ICMP-induced errors (on Windows disable `SIO_UDP_CONNRESET` for long-lived sockets), MTU/datagram bounds (`MAX_UDP_DATAGRAM = 65507`), source-address validation after AEAD, and NAT rebinding via authenticated `PATH_HELLO`. Bind local tests to loopback ephemeral ports only.
- **Secrets:** never derive `Debug` for structs holding raw secret fields without redaction; use explicit `Debug` redaction and avoid logging packet payloads/keys/PSKs/tokens. `PrivateKey`/`Psk` currently only redact Debug; `snow 0.10.3` internal state is not Drop-zeroized.
- **Determinism:** deterministic tests/simulations must not use wall-clock sleeps or unseeded RNG. Property tests keep bounded generators, fixed default seed and `failure_persistence = None`.
- **Style:** follow surrounding module structure/naming (`codec.rs`, `handshake.rs`, `transport.rs`, `reorder.rs`, `scheduler.rs`). Default to readable state machines and explicit event loops over clever generic abstractions. No global mutable state; no `static mut`.
- **Windows/Linux portability:** put OS APIs behind `#[cfg(windows)]` / Linux modules; keep workspace `cargo check` on Windows green even for Linux server code (stub/unavailable error on non-Linux if needed, or separate target crate). Do not add `tokio`/Linux crates to `multilink-proto`.

## Testing guidance

- Unit test parsers with truncation/boundary/malformed cases; add property tests where invariants matter; add deterministic state-machine tests for sessions/paths/heartbeats/reconnect.
- Loopback UDP integration tests (M3): bind `127.0.0.1:0`, use ephemeral ports, handshake, multiple paths, loss/reorder injection via test transport or local proxy, reconnect, shutdown; no admin, no external network. Label results **local** (not field/internet bonding).
- Use `tokio::time::pause/advance` or injectable clock for timing tests where possible; avoid flaky sleeps.
- Keep tests fast enough for the 2-core laptop and CI. Add tests in the same increment as code.

## Review checklist

- [ ] No secrets in logs/Debug; no raw payload/key dumps in errors.
- [ ] All remote inputs length/count validated; no unbounded allocations/state.
- [ ] Failure paths clean up sockets/tasks/state; session reset semantics preserved.
- [ ] Portability: protocol/engine compiles/tests without Windows APIs; platform code isolated.
- [ ] `fmt`, strict `clippy`, `test --workspace`, license script pass; docs updated.
