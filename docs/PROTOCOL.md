# MultiLink Wire Protocol v1 (Draft)

**Status:** Draft v1; direction approved at G0. Not implemented.
**Last updated:** 2026-11-24
**Audience:** Implementers of `multilink-proto`, client and server.

This document specifies the intended v1 protocol. It is deliberately conservative: it uses the Noise Protocol Framework and standard AEAD primitives, avoids custom cryptography, and keeps the data plane unreliable (no tunnel-level retransmission).

---

## 1. Design goals

- Carry IPv4 packets between a Windows client and a Linux server.
- Use multiple independent UDP paths in one authenticated session.
- Encrypt and authenticate every packet.
- Support per-packet scheduling, replay protection and bounded reordering.
- Survive path failure and NAT rebinding without breaking the session.
- Be implementable with `snow` (Noise) and `tokio`, and testable without Windows APIs.
- Leave room for IPv6, FEC, rekeying and multi-user servers without a wire-format rewrite.

## 2. Conventions

- All multi-byte integers are **big-endian** on the wire.
- `u8`, `u16`, `u32`, `u64` are unsigned integers.
- `bytes[N]` is a fixed-length byte array.
- "MUST", "SHOULD", "MAY" follow RFC 2119.
- Timestamps are microseconds unless stated otherwise.
- The protocol version is **1**.

## 3. Transport and port

- Transport: UDP.
- Default server port: **51820**.
- One server UDP socket is sufficient for v1. The server identifies a path by `(source IP, source port, session_id, path_id)`.
- The client uses one UDP socket per path, bound to the path's local interface.
- No TCP fallback. TCP-over-TCP is explicitly avoided.

## 4. Packet types

Every UDP datagram starts with a 4-byte common prefix:

```
 0                   1                   2                   3
 +-------------------+-------------------+-------------------+-------------------+
 | magic 'M'         | magic 'L'         | version (1)       | type (1)          |
 +-------------------+-------------------+-------------------+-------------------+
```

- `magic` = ASCII `"ML"` (`0x4D 0x4C`).
- `version` = `1`.
- `type`:
  - `1` = `HANDSHAKE_INIT` (client → server)
  - `2` = `HANDSHAKE_RESP` (server → client)
  - `3` = `CONTROL` (encrypted)
  - `4` = `DATA` (encrypted)

Unknown magic/version/type: drop silently (rate-limited logging).

### 4.1 Encrypted packet header

After the common prefix, `CONTROL` and `DATA` packets have a 16-byte clear header:

```
 +-------------------+-------------------+-----------------------------------+
 | session_id (8)    | seq (8)           | ciphertext ... | tag (16)         |
 +-------------------+-------------------+-----------------------------------+
```

Total clear overhead: 4 + 16 = **20 bytes**, plus the 16-byte AEAD tag.

- `session_id`: 64-bit value assigned by the server at handshake.
- `seq`: 64-bit session sequence number, unique per direction. It is the Noise transport nonce for this packet.
- `ciphertext`: Noise transport message (`snow::TransportState::write_message`).
- `tag`: included by Noise (ChaCha20-Poly1305, 16 bytes).

The clear header is **not** separately authenticated. Tampering with `session_id` or `seq` causes AEAD failure or selects the wrong session; tampering with `type` causes the decrypted inner type to be inconsistent and the packet is dropped. An attacker can cause denial of service, not forgery. This is an accepted trade-off; a future version may add a header MAC.

### 4.2 Encrypted payload

The plaintext inside the Noise message starts with a 14-byte inner header:

```
 +-------------------+-------------------+-------------------+-------------------+
 | inner_type (1)    | path_id (1)       | flags (2)         | timestamp_us (8)  |
 +-------------------+-------------------+-------------------+-------------------+
 | payload_len (2)   | payload ...                                                |
 +-------------------+------------------------------------------------------------+
```

- `inner_type`:
  - `0` = `DATA`
  - `1` = `PING`
  - `2` = `PONG`
  - `3` = `PATH_HELLO`
  - `4` = `PATH_ACK`
  - `5` = `PATH_CLOSE`
  - `6` = `SESSION_CLOSE`
  - `7` = `ERROR`
  - `8` = `REKEY` (reserved; not used in v1)
- `path_id`: 0–7. Identifies the path within the session.
- `flags`: reserved, MUST be 0 in v1; receivers ignore unknown bits.
- `timestamp_us`: sender's monotonic timestamp at encryption time, for diagnostics and one-way delay estimates. Not used for replay protection.
- `payload_len`: length of `payload` in bytes.
- `payload`: for `DATA`, a complete IPv4 packet (or IPv6 later). For control messages, the message body.

The inner header is encrypted and authenticated. The receiver MUST validate `payload_len` against the decrypted length and drop mismatches.

## 5. Handshake

### 5.1 Pattern and primitives

- Noise pattern: **`Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s`**.
- Prologue: ASCII `"MultiLink v1"`.
- Client knows the server's static public key (pinned in config).
- Server knows the client's static public key (allowlist) and a 32-byte pre-shared key (PSK).
- The PSK is optional in the protocol but **required** in v1 configurations. It provides defense in depth and binds the session to a deployment secret.
- Handshake messages are standard Noise messages; `snow` is the reference implementation.

### 5.2 Handshake packet format

`HANDSHAKE_INIT` and `HANDSHAKE_RESP`:

```
 +-------------------+-------------------+-------------------+-------------------+
 | magic 'M' 'L'     | version (1)       | type (1)          | key_id (4)        |
 +-------------------+-------------------+-------------------+-------------------+
 | noise_message ...                                                           |
 +-----------------------------------------------------------------------------+
```

- `key_id`: first 4 bytes of `SHA-256(client_static_public_key)`, used by the server to select the client configuration. It is not secret.
- `noise_message`: the Noise handshake message (message 1 for INIT, message 2 for RESP).

The client static key is transmitted inside the Noise message (encrypted to the server's static key). The server MUST verify it against the allowlist after the handshake; `key_id` is only a lookup hint.

### 5.3 Handshake payloads

Client INIT payload (inside Noise):

```
 +-------------------+-------------------+-------------------+-------------------+
 | timestamp_us (8)  | client_nonce (16) | proto_version (2) | capabilities (4)  |
 +-------------------+-------------------+-------------------+-------------------+
 | client_label_len (1) | client_label ... (UTF-8, 0-64 bytes)                 |
 +---------------------------------------------------------------------------------+
```

- `timestamp_us`: client wall-clock time in microseconds since Unix epoch. Server rejects if outside ±120 s.
- `client_nonce`: 16 random bytes, unique per handshake attempt. Used for logging/correlation; not a key.
- `proto_version`: `1`.
- `capabilities`: bitmask (bit 0 = IPv4, bit 1 = IPv6, bit 2 = FEC, bit 3 = redundant mode). v1 clients set bit 0.
- `client_label`: human-readable device label (for the server dashboard). MUST NOT contain secrets.

Server RESP payload (inside Noise):

```
 +-------------------+-------------------+-------------------+-------------------+
 | session_id (8)    | server_time_us (8)| accepted_mtu (2)  | server_caps (4)   |
 +-------------------+-------------------+-------------------+-------------------+
 | server_label_len (1) | server_label ... (UTF-8, 0-64 bytes)                |
 +---------------------------------------------------------------------------------+
```

- `session_id`: 64-bit CSPRNG value, unique among active sessions.
- `server_time_us`: server wall clock, for coarse clock-offset diagnostics.
- `accepted_mtu`: server's inner MTU (default 1400).
- `server_caps`: bitmask, same meaning as client capabilities.
- `server_label`: optional server name/region.

### 5.4 Handshake state machine

```mermaid
stateDiagram-v2
  [*] --> Idle
  Idle --> InitSent: send HANDSHAKE_INIT
  InitSent --> Established: receive HANDSHAKE_RESP + verify
  InitSent --> Failed: timeout / auth fail / bad payload
  Failed --> Idle: backoff
  Established --> Closing: SESSION_CLOSE / fatal error
  Closing --> [*]
```

- Client retransmits `HANDSHAKE_INIT` with exponential backoff (250 ms, 500 ms, 1 s, 2 s, 4 s; max 5 attempts).
- Server keeps no handshake state until it receives a valid INIT; it may use a stateless cookie in a future version.
- Server rejects handshakes with invalid timestamp, unknown `key_id`, wrong PSK, or malformed Noise messages.
- After `HANDSHAKE_RESP`, both sides switch to `TransportState`. The first transport packet from the client SHOULD be a `PATH_HELLO` for path 0.

### 5.5 Session sequence and nonce

- Each direction has its own Noise `TransportState` and its own `seq` counter starting at 0.
- The sender MUST call `write_message` in increasing `seq` order. It sets `seq = sending_nonce()` before encryption.
- The receiver MUST call `set_receiving_nonce(seq)` before `read_message`. This permits out-of-order delivery.
- `seq` MUST NOT be reused in a session. If the counter approaches `2^32`, the session MUST be re-established (v1) or rekeyed (future).
- Replay protection is separate from the nonce (see §7).

## 6. Path management

### 6.1 Path identity

- A path is identified by `path_id` (0–7) within a session.
- `path_id` 0 is the initial path used for the handshake.
- The client chooses path IDs; the server rejects duplicates or IDs ≥ `max_paths`.
- A path is bound to a server-observed source address `(IP, port)` and a client local interface.
- A path MAY be re-registered with the same `path_id` after a NAT rebind or interface change.

### 6.2 PATH_HELLO

Sent by the client on a path after the session is established (and after any rebind):

```
 +-------------------+-------------------+-------------------+-------------------+
 | path_id (1)       | if_index (4)      | local_ip (16)     | mtu (2)           |
 +-------------------+-------------------+-------------------+-------------------+
 | label_len (1)     | label ... (UTF-8)                                         |
 +---------------------------------------------------------------------------------+
```

- `local_ip`: 16 bytes; IPv4-mapped IPv6 format for IPv4 (`::ffff:a.b.c.d`), or the native IPv6 address.
- `if_index`: Windows interface index (diagnostic only; the server does not trust it).
- `mtu`: client's current inner MTU for this path.
- `label`: interface friendly name (diagnostic only, no secrets).

The server MUST authenticate the packet via the session AEAD before updating the path endpoint. It records the UDP source address and replies with `PATH_ACK`.

### 6.3 PATH_ACK

```
 +-------------------+-------------------+-------------------+-------------------+
 | path_id (1)       | status (1)        | observed_ip (16)  | observed_port (2) |
 +-------------------+-------------------+-------------------+-------------------+
 | server_mtu (2)    | server_time_us (8)|                                   |
 +---------------------------------------------------------------------------------+
```

- `status`: 0 = accepted, 1 = rejected (path limit), 2 = rejected (MTU), 3 = rejected (duplicate).
- `observed_ip`/`observed_port`: the source address the server saw. The client uses this to detect public-IP sharing between paths.
- `server_mtu`: the server's accepted inner MTU.

### 6.4 PATH_CLOSE

Sent when a path is intentionally removed. The server frees the path state after a short grace period (3× heartbeat interval) to allow in-flight packets.

### 6.5 Path health

- `PING` every 1 s on every registered path, regardless of data activity.
- `PONG` echoes the ping ID and timestamps and carries receiver statistics.
- A path becomes `Suspect` after 2 missed heartbeats (≈2 s) and is removed from scheduling immediately. It becomes `Dead` after 3 misses (≈3 s) and its path state is released.
- A `Dead` path is probed every 2 s; it becomes `Ready` after 2 consecutive successful `PONG`s.
- A path with loss >20% or queue delay > `min_rtt + 100 ms` for 2 s becomes `Degraded` and its weight is reduced.
- A path marked `Backup` by policy is not used unless all primary paths are unavailable.

## 7. Replay protection

- Each direction maintains a 1024-bit sliding window.
- Let `max_seq` be the highest accepted sequence number.
- If `seq > max_seq`: accept, shift the window, set the new bit.
- If `max_seq - 1024 < seq <= max_seq`: accept only if the bit is not set; set it.
- If `seq <= max_seq - 1024`: reject as too old.
- Duplicates and replays are dropped and counted.
- The replay check MUST happen before decryption to avoid wasting CPU, but a forged high `seq` must not advance the window until decryption succeeds. Implementation: tentatively check, decrypt, then commit the window update on success.
- A failed decryption MUST NOT update the window.

## 8. Reordering

- The receiver maintains a reorder buffer for `DATA` packets, keyed by `seq`.
- `next_expected` starts at the first data `seq` received.
- On receiving a data packet:
  - If `seq == next_expected`, deliver it and any contiguous buffered packets.
  - If `seq > next_expected`, buffer it (if within the window) and start a timer.
  - If `seq < next_expected`, drop as late (count `late`).
- If the timer for `next_expected` exceeds `reorder_timeout` (default 5 ms, max 64 ms), skip the gap: advance `next_expected` to the smallest buffered `seq`, deliver contiguous packets, and count `skipped`.
- Buffer limits: 4096 packets or 32 MB. On overflow, skip the oldest gap and count `overflow`.
- Control packets are processed immediately after decryption and are not delayed by the data reorder buffer. Their `seq` values are recorded so the data buffer can skip them when advancing (see §9.3).
- Late packets after a skip are dropped, not reinserted.

## 9. Control messages

All control messages use `inner_type` values 1–8 and are encrypted. They consume session `seq` numbers.

### 9.1 PING

```
 +-------------------+-------------------+-------------------+-------------------+
 | ping_id (8)       | send_time_us (8)  | path_seq (8)      | rx_bytes (8)      |
 +-------------------+-------------------+-------------------+-------------------+
 | rx_packets (8)    | rx_lost (8)       | queue_delay_us (4)| reserved (4)      |
 +---------------------------------------------------------------------------------+
```

- `ping_id`: random or monotonic identifier.
- `send_time_us`: sender's monotonic clock.
- `path_seq`: the sender's per-path packet counter (see §9.3).
- `rx_*`: receiver-side counters for the opposite direction (feedback).
- `queue_delay_us`: receiver's estimate of queueing delay on this path (from timestamp deltas), or 0 if unknown.

### 9.2 PONG

```
 +-------------------+-------------------+-------------------+-------------------+
 | ping_id (8)       | echo_time_us (8)  | recv_time_us (8)  | send_time_us (8)  |
 +-------------------+-------------------+-------------------+-------------------+
 | path_seq (8)      | rx_bytes (8)      | rx_packets (8)    | rx_lost (8)       |
 +-------------------+-------------------+-------------------+-------------------+
 | queue_delay_us (4)| reserved (4)      |                                   |
 +---------------------------------------------------------------------------------+
```

- `echo_time_us` copies the PING's `send_time_us`.
- `recv_time_us` is when the PING arrived; `send_time_us` is when the PONG was sent.
- The client computes RTT = `now - echo_time_us` (same clock) and may estimate one-way delay if clocks are synchronized.
- The server also sends PINGs; the client replies with PONG using the same format.

### 9.3 Per-path sequence

- Each direction maintains a 64-bit `path_seq` counter per path, incremented for every packet sent on that path (data and control).
- The receiver tracks the highest `path_seq` and a bitmap of recent values to estimate loss and reordering per path.
- A gap in `path_seq` is not a request for retransmission; it is only a measurement.

### 9.4 SESSION_CLOSE

```
 +-------------------+-------------------+-----------------------------------+
 | reason (1)        | reserved (3)      | text_len (2) | text ...           |
 +-------------------+-------------------+-----------------------------------+
```

Reasons: 0 = normal, 1 = idle timeout, 2 = auth failure, 3 = protocol error, 4 = server shutdown, 5 = client shutdown.

The receiver frees session state after a short grace period (3× PTO) to allow in-flight packets.

### 9.5 ERROR

```
 +-------------------+-------------------+-----------------------------------+
 | code (2)          | reserved (2)      | text_len (2) | text ...           |
 +-------------------+-------------------+-----------------------------------+
```

Codes:
- 1 = `AUTH_FAILED`
- 2 = `REPLAY`
- 3 = `UNKNOWN_SESSION`
- 4 = `PATH_LIMIT`
- 5 = `MTU_TOO_LARGE`
- 6 = `RATE_LIMITED`
- 7 = `PROTOCOL_ERROR`
- 8 = `SERVER_BUSY`
- 9 = `SESSION_EXPIRED`

Error text is diagnostic only and MUST NOT contain secrets.

### 9.6 REKEY (reserved)

Not used in v1. A future version will rekey using Noise's `rekey_*` functions with an explicit epoch and key-phase handling. Until then, sessions are re-established before the sequence counter approaches its limit.

## 10. MTU and packet size

Default inner MTU: **1400 bytes**.

Worst-case outer size for an IPv4 inner packet on an IPv6 outer path:

| Component | Bytes |
|---|---|
| Clear header (magic/version/type + session/seq) | 20 |
| Inner header | 14 |
| Inner IPv4 packet | 1400 |
| AEAD tag | 16 |
| UDP header | 8 |
| Outer IPv6 header | 40 |
| **Total** | **1498** |

This fits a 1500-byte path MTU with 2 bytes to spare. If a path has a smaller MTU (for example, PPPoE 1492), the effective inner MTU is reduced to `path_mtu - 98` (for IPv6 outer) or `path_mtu - 78` (for IPv4 outer), rounded down. The default 1400 is chosen for safety and typical 1500-byte paths.

Path MTU discovery:
- Send padded `PING` packets with the DF bit set, increasing size until failure.
- Cache the result per path; re-probe after 10 minutes or on path change.
- If probing fails repeatedly, fall back to 1280.
- Do not fragment inner IP packets. If an inner packet exceeds the effective MTU, drop it and send an ICMPv4 "fragmentation needed" message to the sender if possible (future); v1 documents the drop and counts it.

## 11. Scheduling

The wire protocol does not mandate a scheduler, but both sides SHOULD implement compatible feedback:

- Measure per-path RTT, jitter, loss, delivery rate and queue delay.
- Use weighted deficit round robin with weights proportional to measured capacity and health.
- Pace each path with a token bucket.
- Cap in-flight bytes per path at `2 × BDP`.
- Reduce weight when queue delay rises above `min_rtt + 100 ms` or loss exceeds 20%.
- Remove `Dead` paths from scheduling; probe them in the background.
- For `redundant` mode, send the same packet on N paths with the same `seq`; the receiver accepts the first copy and drops duplicates via the replay window. (Note: duplicate `seq` values are allowed only in redundant mode; the replay window treats the second copy as a duplicate.)

## 12. Session and path limits

- Max paths per session: 8 (configurable, default 8).
- Max sessions per server: 16 (configurable).
- Max handshakes per second per source IP: 5.
- Max handshakes per second globally: 100.
- Idle session timeout: 120 s without any valid packet.
- Handshake timeout: 5 s per attempt, 5 attempts.
- Path heartbeat: 1 s on every path; `Suspect` after 2 missed, `Dead` after 3 missed.

## 13. Security considerations

- The Noise handshake provides mutual authentication, forward secrecy and identity hiding.
- The PSK is required in v1; it must be 32 random bytes, stored securely.
- The server static private key must never leave the server.
- The client static private key must be protected with DPAPI on Windows.
- The clear header is not authenticated; tampering causes AEAD failure or session mismatch. This is a DoS vector, not a forgery vector.
- Replay protection is mandatory.
- Handshake timestamps limit replay of handshake messages; Noise ephemeral keys provide freshness.
- The server MUST NOT echo error text that contains keys, PSKs, or internal paths.
- Rate limits and session caps are mandatory for a public deployment.
- A future version should add a stateless cookie/retry mechanism to reduce handshake DoS and amplification.
- A future version should add rekeying and key-phase handling.
- A future version should consider header authentication (AAD) if the clear-header tampering surface is deemed unacceptable.

## 14. Test vectors and interoperability

- Handshake: use `snow`'s Noise test vectors for the chosen pattern; add a fixed-seed test for deterministic messages.
- Packet codec: property tests for round-trip, truncated input, invalid lengths, unknown types.
- Replay window: boundary tests (0, 1, 1023, 1024, 1025, wraparound, duplicates, out-of-order).
- Reorder buffer: in-order, single gap, multiple gaps, timeout, overflow, late packets, control packets interleaved.
- Scheduler: statistical distribution tests with fixed seeds; no flakiness.
- MTU: size calculations for IPv4/IPv6 outer headers; PMTU fallback.
- Interop: client and server built from the same crate; a future independent implementation should be able to interoperate.

## 15. Open protocol questions

1. Should control packets use a separate sequence space/key to avoid coupling with data reordering?
2. Is a 1024-packet replay window sufficient for high-BDP paths?
3. Should redundant mode use a separate "copy ID" instead of duplicate `seq`?
4. Is a 5 ms default reorder timeout too aggressive for 5G paths (50–150 ms RTT)?
5. Should the handshake include a stateless cookie from day one?
6. Should the server assign path IDs instead of the client to avoid collisions?
7. Should the protocol carry IPv6 in v1 or defer it?
8. Should the server support multiple clients with per-client PSKs in v1?
