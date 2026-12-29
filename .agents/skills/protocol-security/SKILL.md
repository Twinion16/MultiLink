---
name: protocol-security
description: MultiLink wire protocol, Noise IKpsk2 handshake, replay/reorder, secret handling, hardening and fuzzing rules. Use when changing protocol/wire behavior, crypto/key handling, parsers, replay/reorder/transport, security review, or fuzz/vector work.
---

# Protocol Security (MultiLink)

Use for wire format, handshake, transport encryption, replay/reorder, key handling, parser hardening and security-sensitive review. Authoritative spec: `docs/PROTOCOL.md`; decisions: `DECISIONS.md`; tests: `TEST_STRATEGY.md`.

## Non-negotiable protocol facts (v1 unless ADR changes)

- Common prefix: `"ML"`, version `1`, outer type `1=HANDSHAKE_INIT`, `2=HANDSHAKE_RESP`, `3=CONTROL`, `4=DATA`. Big-endian integers; default UDP port **51820**.
- Encrypted datagram: 4-byte prefix + 16-byte clear header (`session_id`, `seq`) + ciphertext/tag starting with encrypted 14-byte inner header (`inner_type`, `path_id`, `flags`, `timestamp_us`, `payload_len`) + 16-byte AEAD tag. **50 bytes MultiLink protocol overhead per DATA**; outer IPv4+UDP adds 28 bytes (IPv6+UDP 48). Clear header is not separately authenticated (accepted trade-off; tamper = DoS, not forgery).
- Inner types: `0 DATA`, `1 PING`, `2 PONG`, `3 PATH_HELLO`, `4 PATH_ACK`, `5 PATH_CLOSE`, `6 SESSION_CLOSE`, `7 ERROR`, `8 REKEY` reserved/rejected in v1. `path_id` 0–7 in v1, `payload_len` must match decrypted length, flags encoded 0/unknown bits preserved on decode and ignored, reserved fields encoded 0/ignored on decode.
- Fixed payload sizes: `PING` 56, `PONG` 72, `PATH_ACK` 30, `PATH_HELLO` 24+label (0–64 UTF-8 bytes), `SESSION_CLOSE`/`ERROR` 6+text (0–256 UTF-8 bytes), `PATH_CLOSE` empty; handshake INIT 31+label, RESP 23+label; label 0–64 UTF-8. Decoders reject truncation, trailing bytes, bad enums/lengths, datagram >`MAX_UDP_DATAGRAM=65507`, plaintext >`MAX_PLAINTEXT_LEN=65471`, inner MTU <`MIN_INNER_MTU=576`.
- Outer type must agree with authenticated inner type: DATA body only under outer DATA; controls only under outer CONTROL. `PathHello`/`PathAck` body `path_id` must equal inner header `path_id`.
- Handshake: `Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s` via `snow 0.10.3`; prologue `"MultiLink v1"`; required 32-byte PSK at modifier location 2; client pins server static public key; server allowlists client static public key and verifies authenticated key after Noise (matching `key_id = SHA-256(client_pubkey)[..4]` is only a lookup hint, never sufficient). Reject `session_id == 0`, version != 1; timestamp tolerance ±120 s inclusive against caller-supplied `now_us` (no wall clock in library). Fixed-ephemeral helper is test-only. Handshake payload scratch buffer 512 bytes.
- Transport sequence: sender stops at `2^32` messages; receiver rejects `seq >= 2^32`. Replay window 1024 bits covers `[max_seq-1023, max_seq]`. Validate framing/`session_id`/type/replay before AEAD; commit replay sequence **only after AEAD success**; failed AEAD never advances window/counters; malformed inner packet after valid AEAD consumes sequence and counts as received.
- Reorder: bounded buffer 4096 packets/32 MB default, timeout default 5 ms/max 64 ms; single sequential gap deadline; track ≤`MAX_TRACKED_CONTROL_SEQS=4096` future control seqs (evict highest); controls bypass data reorder and their seq slots are skipped. Known hold-latency caveat SIM-007 (ADR-0035).
- Feedback: PONG rate only when echoed `rx_bytes` increased; loss interval delta of `(path_seq, rx_lost)` with cumulative fallback/reset; reset baselines on session reset (ADR-0034).
- Path/health: PING every 1 s, Suspect at 2 misses (unschedulable), Dead at 3, Dead probed every 2 s and Ready after 2 PONGs; Degraded if loss >20% or queue delay >min_rtt+100 ms for 2 s; backup paths only when no primary schedulable. v1 defaults: max paths 8 (protocol constraint, dynamic set in product—do not add fixed device caps), max sessions 16, handshake limits 5/s per IP and 100/s global, idle timeout 120 s.

## Secure implementation rules

- **Fail closed and bound everything:** typed errors, no panics/`unwrap` on untrusted input, checked length arithmetic, allocate only after validating declared lengths, cap all session/path/control/queue/buffer state. Treat arbitrary UDP datagrams as hostile.
- **No custom crypto or primitives.** Use `snow` Noise APIs correctly (`write_message`, `set_receiving_nonce(seq)`, `read_message`); sender calls must be serialized in increasing `seq`; never reuse a `seq`/nonce. Do not weaken PSK/key validation or timestamps.
- **Authenticate before state changes.** Rate limiting/session lookup must not enable amplification; verify AEAD before updating path endpoints/session state; clear-header tamper only causes drop/DoS. Server caps/rate limits mandatory before public deployment (G4).
- **Secrets:** never log or print keys, PSKs, tokens, handshake secrets, derived keys or plaintext payloads. `PrivateKey`, `Psk`, `InitiatorConfig`, `ResponderConfig`, `Established`, handshake states redact `Debug`; never add `#[derive(Debug)]` that exposes raw secrets. Use synthetic keys in tests/fixtures. Use OS CSPRNG (`getrandom`) for keys/PSK/session ids/nonces; no weak RNG/timestamps for security tokens. Store secrets securely later (DPAPI on Windows, Linux file perms); never commit them.
- **Zeroization limitation:** our `PrivateKey`/`Psk` arrays are in ordinary memory; partial zeroization of our own secret types is allowed/planned (`zeroize`), but **`snow 0.10.3` owns internal `HandshakeState`/`TransportState` key material and has no Drop/zeroize support**. Do not claim full key zeroization or production-hardened crypto; document the boundary honestly in code/docs/ADR. Temporary copies (e.g. from keygen) should be wiped where feasible.
- **Fuzzing/hardening:** fuzz targets (`FUZZ-PKT-001`, `FUZZ-HS-001`, `FUZZ-CTRL-001`, `FUZZ-CFG-001`) must not require network/admin; a crash is a release blocker. Property tests supplement, never replace, fuzzing. External/crypto test vectors and independent implementation interop are still pending; do not claim them until executed.
- **Open decisions (`DECISIONS.md`):** header AAD/stateless cookie, rekeying/key phases, flow affinity/QoS, zeroization timing, NFR-003 overhead denominator, NFR-004 failover reference point, reorder timer policy, IPv6 block-vs-carry, multi-user/per-client PSK. Resolve with ADR when material; do not silently change constants/behavior.

## Change checklist

- [ ] Wire change → update `docs/PROTOCOL.md`, codec/handshake tests, property tests, simulator if relevant, ADR, and request independent review for major changes.
- [ ] Malformed/truncated/oversized/replayed/tampered inputs rejected without panic/state corruption; replay only commits after AEAD.
- [ ] No secrets/payloads in errors/logs/Debug; zeroization claims match actual implementation and snow limitation.
- [ ] Existing property tests/deterministic tests/simulator remain green; add regression tests for every fixed bug.
- [ ] `fmt`, strict `clippy`, `cargo test --workspace`, license script pass; update `PROJECT_STATE.md`/`TEST_STRATEGY.md` evidence.
