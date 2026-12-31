# MultiLink Wire Protocol v1 (Draft)

**Status:** Draft v1; direction approved at G0. M2 protocol core (`multilink-proto`) implemented and deterministically simulated (`multilink-sim`); M3 portable session engine (`multilink-engine`) and real UDP loopback transport implemented/tested locally; no Linux TUN/NAT aggregation server, platform interface-bound transport or Wintun yet.
**Last updated:** 2026-12-29
**Audience:** Implementers of `multilink-proto`, client and server.

This document specifies the intended v1 protocol. It is deliberately conservative: it uses the Noise Protocol Framework and standard AEAD primitives, avoids custom cryptography, and keeps the data plane unreliable (no tunnel-level retransmission).

**Implementation status (M2 2026-12-26; property/zeroization/M3 engine follow-ups 2026-12-29):** `crates/multilink-proto` implements the wire codec, the `snow` `IKpsk2` handshake wrapper, replay window, session transport, bounded reorder buffer and WDRR scheduler (80 deterministic unit tests + 15 property tests). `crates/multilink-core` adds 2 config property tests; `crates/multilink-sim` wires the protocol crate into a seeded virtual-clock simulator (12 scenarios, 18 tests). `crates/multilink-engine` adds portable client/server session state machines and nonblocking real UDP loopback wrappers/tests (16 tests); no Linux TUN/NAT aggregation server, platform interface-bound sockets, Wintun adapter or client/server binaries exist yet. Subsections marked "M2 implementation note" record behavior fixed by the implementation and remaining gaps: no fuzz suite yet, only partial secret zeroization (our own secret types wipe via `zeroize`; `snow 0.10.3` internal handshake/transport state is not wiped), and simulator-only feedback/accounting caveats. ADR-0042 resolves the v1 protocol scope/requirement questions; ADR-0041 records the M3 engine/UDP slice.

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
- The server identifies a path by `(session_id, path_id)` and validates the UDP source IP and port before using them (§6.2).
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
  - `9` = `PATH_CHALLENGE` (server to client)
  - `10` = `PATH_RESPONSE` (client to server)
- `path_id`: 0–7. Identifies the path within the session.
- `flags`: reserved, MUST be 0 in v1; receivers ignore unknown bits.
- `timestamp_us`: sender's monotonic timestamp at encryption time, for diagnostics and one-way delay estimates. Not used for replay protection.
- `payload_len`: length of `payload` in bytes.
- `payload`: for `DATA`, a complete IPv4 packet (or IPv6 later). For control messages, the message body.

The inner header is encrypted and authenticated. The receiver MUST validate `payload_len` against the decrypted length and drop mismatches.

### 4.3 Implemented framing and validation (M2 implementation note)

`multilink-proto` encodes and decodes every packet type above with these fixed sizes and rules:

| Item | Size / limit |
|---|---|
| Common prefix (`"ML"`, version `1`, outer type) | 4 bytes |
| Handshake header (prefix + `key_id`) | 8 bytes |
| Clear transport header (`session_id` + `seq`) | 16 bytes (not separately authenticated) |
| Encrypted inner header | 14 bytes (authenticated and encrypted) |
| AEAD tag | 16 bytes |
| `DATA` inner payload | 0 bytes up to the plaintext bound of 65471 bytes including the 14-byte inner header (maximum UDP datagram 65507 bytes) |
| `PING` payload | exactly 56 bytes |
| `PONG` payload | exactly 72 bytes |
| `PATH_HELLO` payload | 24-byte fixed part + label (0–64 UTF-8 bytes) |
| `PATH_ACK` payload | exactly 30 bytes |
| `PATH_CHALLENGE` or `PATH_RESPONSE` payload | exactly 8 bytes |
| `PATH_CLOSE` payload | empty |
| `SESSION_CLOSE` / `ERROR` payload | 6-byte fixed part + text (0–256 UTF-8 bytes) |
| Handshake INIT payload | 31-byte fixed part + client label (0–64 UTF-8 bytes) |
| Handshake RESP payload | 23-byte fixed part + server label (0–64 UTF-8 bytes) |

Validation rules enforced by the codec (typed errors, no panics, no out-of-bounds reads):

- Datagrams larger than 65507 bytes, truncated headers, missing payloads, trailing bytes, `payload_len` mismatches and declared inner payloads over the datagram bound are rejected.
- Magic must be `"ML"`, version must be `1`, outer type must be `1..=4`, inner type `0..=7`; inner type `8` (`REKEY`) and unknown values are rejected. `path_id` must be `0..=7`. MTU fields below `MIN_INNER_MTU = 576` are rejected.
- `flags` and reserved fields are encoded as zero. The codec preserves unknown `flags` bits on decode for forward compatibility, but senders set them to zero and receivers MUST ignore them. Decoders ignore unknown reserved-field values.
- Transport decoding rejects an outer type that disagrees with the authenticated inner type: `DATA` bodies require the `DATA` outer header and all control bodies require `CONTROL`.
- One `DATA` datagram carries **50 bytes of MultiLink protocol overhead** (4 prefix + 16 clear header + 14 inner header + 16 AEAD tag) on top of the inner IPv4 packet.

---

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
- `capabilities`: bit 0 = IPv4, bit 1 = IPv6, bit 2 = FEC, bit 3 = redundant mode, bit 4 = `PATH_VALIDATION` (0x10). The default v1 client sets bits 0 and 4 (0x11).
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
- `server_caps`: same assignments. Both engines MUST advertise and require bit 4. A server rejects an authenticated old INIT before creating a session and emits a handshake rejection. A client refuses an authenticated old reply with a handshake failure naming `PATH_VALIDATION`. There is no fallback.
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

### 5.6 Handshake implementation notes (M2 implementation note)

- `multilink-proto` uses `snow` 0.10.3 with `Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s`, prologue `b"MultiLink v1"`, and a required 32-byte PSK bound at Noise modifier location 2 (`IKpsk2`). The initiator pins the server static public key; the responder takes an explicit allowlist of client static public keys.
- `key_id` is computed as the first 4 bytes of `SHA-256(client static public key)`. The responder uses it only to select a candidate from the allowlist. After the Noise message is processed, it verifies the authenticated remote static key equals that allowlisted key; a matching `key_id` alone is never sufficient.
- The responder authenticates the Noise message before decoding the INIT payload, requires `proto_version == 1`, and validates the client timestamp. The initiator validates the echoed `key_id`, authenticates the RESP, verifies the pinned server static key, decodes the payload, requires `session_id != 0`, and validates the server timestamp.
- The ±120 s timestamp tolerance is inclusive on both sides and is checked against a caller-supplied `now_us` (`abs_diff <= 120_000_000`); the library never reads the wall clock.
- Handshake payloads are bounded by a fixed 512-byte scratch buffer; labels are limited to 64 UTF-8 bytes and control text to 256 UTF-8 bytes. Oversized or malformed payloads fail closed with typed errors.
- `Debug` implementations for private keys and PSKs redact key material. **Partial zeroization (ADR-0040):** `PrivateKey` and `Psk` implement `Zeroize`/`Drop`/`ZeroizeOnDrop`; `StaticKeypair`, `InitiatorConfig` and `ResponderConfig` implement `Zeroize`/`ZeroizeOnDrop`, with secret fields zeroized on drop and temporary keygen/PSK buffers wiped. **Not zeroized:** `snow` 0.10.3 owns the internal `HandshakeState`/`TransportState` secret state (ephemeral/static copies, PSK copies, derived cipher keys) and exposes no Drop/zeroize/clear API; those values remain in ordinary memory, and there is no mlock/crash-dump protection or DPAPI/Linux secret storage yet. Do not describe key handling as fully zeroized or production-hardened. The deterministic fixed-ephemeral helper is test-only and must not be used in production handshakes.

---

## 6. Path management

### 6.1 Path identity

- A path is identified by `path_id` (0–7) within a session.
- The handshake starts on the client's first open path. Retries send the same `HANDSHAKE_INIT` on every open path, so one broken path does not prevent a connection.
- The client chooses path IDs. The server accepts at most `max_paths` registered paths, whatever their IDs.
- A path is bound to a server-observed source address `(IP, port)` and a client local interface.
- A path MAY be re-registered with the same `path_id` after a NAT rebind or interface change. A repeated `path_id` is therefore never an error; status 3 (duplicate) is not used in v1.
- The server applies a `PATH_HELLO` or `PATH_CLOSE` only if its `seq` is higher than the last one applied to that path. A late one cannot move or reopen the path.
- DATA is accepted from any registered address of the session and counted for the path it arrived on. In redundant mode each authentic copy counts once per path. `PING`, `PONG`, `PATH_ACK` and `PATH_CLOSE` are accepted only on the path they describe.
- `PATH_CHALLENGE` and `PATH_RESPONSE` are scoped to one path ID. Check the receiving socket on the client and the exact candidate endpoint on the server. Record every authenticated control sequence in the reorder buffer before these checks, including refused controls.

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
- `mtu`: client's current inner MTU for this path, at most the server's `accepted_mtu`.
- `label`: interface friendly name (diagnostic only, no secrets).

An authenticated HELLO declares a possible endpoint. For a registered path at
its current address the server applies a newer valid HELLO immediately, updates
the MTU and returns an accepted ACK. A rejected HELLO (MTU or path limit) gets
one 80-byte rejection and creates no validation state. A pending new path
reserves one slot. Changing the address of a registered path needs no extra slot.

#### Address validation (ADR-0045)

1. For the first path and every new source IP or port, the server creates one
   candidate per session and path ID. Store the UDP endpoint, HELLO sequence,
   MTU, a fresh random 8-byte token, bytes received and sent, and timers.
   Keep the current endpoint, MTU and health until the new endpoint proves
   reachability. Send only a challenge to the candidate.
2. The challenge payload is the token. The client echoes it unchanged in
   PATH_RESPONSE on the same open path. Each datagram is 58 bytes including
   framing and authentication, excluding UDP and IP. Never record the token
   in diagnostics.
3. A live candidate cannot be replaced by another source. Only a newer
   HELLO from that candidate may retry its challenge, at least 250 ms apart.
   A retry updates the proposed MTU and sequence but keeps the token and
   original five-second deadline. Before proof, total traffic to this address
   is limited to three times the UDP payload bytes received from it.
4. Accept a response only for the same session, path, source IP, port and
   token, strictly before expiry. Use the HELLO sequence for ordering against
   other path changes. Invalid responses have no path or login effect.
   A newer PATH_CLOSE cancels the proof. Once validated, install the endpoint
   and MTU, then send PATH_ACK (accepted, 80 bytes). If it is lost, the next
   HELLO from this active address gets an immediate ACK.
5. Only the first validated path confirms a login, takes the inner route and
   replaces the previous login for the same client key. An unconfirmed login
   expires after at most 10 seconds from creation, regardless of HELLOs.
   The client gives up if no path registers within three heartbeat intervals.

A copied HELLO arriving first can occupy the candidate slot until expiry.
An existing path keeps working. A new path can miss its setup deadline.

Client rules:

- A path carries data only after a `PATH_ACK` with status `accepted`. A rejected path stays unused for the rest of the session.
- An unanswered `PATH_HELLO` is repeated after 250 ms, doubling up to 4 s.
- While a path is `Suspect` or `Dead`, each `PING` is preceded by a `PATH_HELLO`, so that the server learns a changed source address.
- If no path is accepted within three heartbeat intervals, the client drops the session and reconnects.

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

Sent when a path is intentionally removed. Both sides stop sending on the path at once. The server still accepts packets from its address for a grace period (3× heartbeat interval), then frees the path state. The path returns with a newer `PATH_HELLO`.

If the client receives a `PING` for a path it closed, it answers with `PATH_CLOSE` instead of `PONG`.

### 6.5 Path health

- `PING` every 1 s on every registered path, regardless of data activity.
- `PONG` echoes the ping ID and timestamps and carries receiver statistics.
- A path becomes `Suspect` after 2 missed heartbeats (≈2 s) and is removed from scheduling immediately. It becomes `Dead` after 3 misses (≈3 s). Its state is kept so that it can be probed.
- After the first missed heartbeat, two more `PING`s follow 100 ms apart. A path that stays silent, while another path is usable, becomes `Suspect` without waiting for the second missed heartbeat (ADR-0057). `Dead` still needs 3 misses.
- A `PONG` to an older `PING` of the path (up to 10 s) counts as an answer.
- A `Dead` path is probed every 2 s; it becomes `Ready` after 2 consecutive successful `PONG`s.
- A path with loss >20% or queue delay > `min_rtt + 100 ms` for 2 s becomes `Degraded` and its weight is reduced.
- A path marked `Backup` by policy is not used unless all primary paths are unavailable.

## 7. Replay protection

- Each direction maintains a 4096-bit sliding window (ADR-0048).
- Let `max_seq` be the highest accepted sequence number.
- If `seq > max_seq`: accept, shift the window, set the new bit.
- If `max_seq - 4096 < seq <= max_seq`: accept only if the bit is not set; set it.
- If `seq <= max_seq - 4096`: reject as too old.
- Duplicates and replays are dropped and counted.
- The replay check MUST happen before decryption to avoid wasting CPU, but a forged high `seq` must not advance the window until decryption succeeds. Implementation: tentatively check, decrypt, then commit the window update on success.
- A failed decryption MUST NOT update the window.

**M2 implementation note:** `ReplayWindow` is a 4096-bit sliding window covering `[max_seq - 4095, max_seq]`. The first accepted sequence initializes the window; a duplicate inside the window or a sequence older than `max_seq - 4095` is rejected, and any accepted sequence above `max_seq` shifts the window. `TransportSession` validates the outer header, `session_id`, sequence bound and the tentative replay check before AEAD, commits the sequence to the replay window only after successful AEAD verification, and rejects sequences `>= 2^32` (`MAX_TRANSPORT_MESSAGES`). Because commit precedes inner-header validation, an authenticated packet with a malformed inner payload or a valid outer/inner type mismatch is rejected and counted while its sequence stays consumed and never becomes replayable. A failed AEAD never advances the replay window and does not increment the received-packet counter. The replay window is per direction; duplicate copies from redundant scheduling are dropped by this window.

---

## 8. Reordering

- The receiver maintains a reorder buffer for `DATA` packets, keyed by `seq`.
- `next_expected` starts at the first data `seq` received.
- On receiving a data packet:
  - If `seq == next_expected`, deliver it and any contiguous buffered packets.
  - If `seq > next_expected`, buffer it (if within the window) and start a timer.
  - If `seq < next_expected`, drop as late (count `late`).
- If the timer for `next_expected` exceeds `reorder_timeout` (default 5 ms, max 64 ms), skip the gap: advance `next_expected` to the smallest buffered `seq`, deliver contiguous packets, and count `skipped`.
- No packet waits longer than `max_hold` (default 200 ms) after its arrival, however many gaps precede it: gaps are skipped until the oldest waiting packet is delivered (ADR-0048).
- Buffer limits: 4096 packets or 32 MB. On overflow, skip the oldest gap and count `overflow`.
- Control packets are processed immediately after decryption and are not delayed by the data reorder buffer. Their `seq` values are recorded so the data buffer can skip them when advancing (see §9.3).
- Late packets after a skip are dropped, not reinserted.

**M2 implementation note:** `ReorderBuffer` exposes `push_data(seq, data, now_us)`, `note_control(seq, now_us)` and `poll(now_us)`, each returning `ReorderStep` events. The gap deadline starts when the first gap opens and is reset to a fresh `now + timeout` window after contiguous progress or when a new gap opens; consequently each gap in a burst is waited on sequentially rather than concurrently. This can compound hold latency when many gaps are outstanding up to `max_hold`. Before ADR-0048 the hold was limited only by the buffer size (about 2 s in SIM-007 at M2).

- `timeout_us == 0` skips gaps immediately. An incoming packet larger than `max_bytes` is rejected as `oversized_dropped` without being buffered. On buffer overflow the buffer skips the oldest gap (advancing over any recorded controls in that range), increments `gaps_skipped`/`sequences_skipped`/`overflow_skips`, and retries the incoming packet; if it still cannot fit because no buffered packet exists to advance to, it is dropped as oversized.
- Up to `MAX_TRACKED_CONTROL_SEQS = 4096` future control sequence numbers are remembered. If recording another control exceeds that bound, the highest tracked sequence is evicted and counted (`controls_evicted`), so a control slot far in the future can no longer be skipped implicitly.
- Late DATA arriving after `next_expected` has passed it is dropped and counted; delivery order is strictly increasing with no duplicates.

## 9. Control messages

All control messages are encrypted. Types 1–7 and 9–10 consume session `seq` numbers. Type 8 remains reserved.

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

- Each direction maintains a 64-bit `path_seq` per path for data copies, PING and PONG, including the current PING. Both sides exclude path setup, validation, refusals and close messages. The counter and its receive total continue across address changes in the same session. Setup retries can use an address the peer never observed, so counting them would bias later loss estimates.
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

### 9.7 Feedback semantics (M2 simulator implementation note)

The M2 simulator feeds `PathMetricsUpdate` into the scheduler from PONGs:

- **RTT** is measured at the client as `now_us - PING.send_time_us` for the matching `ping_id`.
- **Loss** is interval loss from the cumulative `(path_seq, rx_lost)` counters echoed in PONG: `(rx_lost - previous_rx_lost) / (path_seq - previous_path_seq)`. On the first PONG of a session, or if a counter moves backwards (reset), it falls back to cumulative `rx_lost / path_seq`. A zero denominator yields zero loss. Sample state resets when the session is re-established. Using lifetime loss would leave a recovered path permanently Degraded after an outage.
- **Delivery rate** is sampled only when the server's echoed `rx_bytes` increased since the previous PONG: `delta_bytes * 8 * 1_000_000 / delta_us` bits per second. A zero delta (idle path or outage) produces no rate sample rather than 0 bps, which would collapse pacing to `min_rate_bps` and starve the path after recovery.
- **Queue delay** is the RTT above the minimum RTT of the last 30 to 60 s, measured by the client (ADR-0044). PONG's `queue_delay_us` only echoes the client's own value and is ignored.
- **Speed estimate:** the delivery rate does not set pacing directly. It lowers the path's speed estimate only when the path is overloaded; see ADR-0044. A longer route is told apart from a queue (ADR-0058, proposed).

These rules are implemented in `crates/multilink-engine/src/feedback.rs` and `crates/multilink-proto/src/scheduler.rs`. The simulator (`crates/multilink-sim/src/engine.rs`) feeds the scheduler its modelled queue delay instead. An early simulator pass sampled the delivery rate on every PONG; that caused a path recovering from an outage to stay at the minimum rate and was corrected in M2 (see ADR-0034).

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
- The effective inner MTU is the smallest value among the server's `accepted_mtu` and the MTUs of all accepted paths. Both ends compute it again whenever a path joins or leaves. A path that is only `Suspect` or `Dead` still counts.
- Do not fragment inner IP packets. If an inner packet exceeds the effective MTU, drop it and send an ICMPv4 "fragmentation needed" message to the sender if possible (future); v1 documents the drop and counts it.

**M2 implementation note:** The minimum encodable inner MTU is `MIN_INNER_MTU = 576` bytes (the IPv4 minimum reassembly buffer, RFC 791). The codec rejects MTU fields below 576 in handshake payloads, `PATH_HELLO` and `PATH_ACK`; default 1400 and configured fallback 1280 are unchanged. Because effective path MTU subtracts tunnel and UDP/IP overhead, the effective inner MTU is bounded by `min(configured_inner_mtu, path_mtu - 78)` for IPv4 outer paths and `min(configured_inner_mtu, path_mtu - 98)` for IPv6 outer paths. An outer IPv4 path with MTU 1280 therefore yields effective inner MTU **1202** (an outer IPv6 path of 1280 yields 1182), which is above the 576 floor.

**Overhead accounting (M2):** One `DATA` datagram adds **50 bytes** of MultiLink protocol overhead (4-byte prefix + 16-byte clear header + 14-byte inner header + 16-byte AEAD tag). Using the ratio `overhead / (inner payload + overhead)`:

| Inner payload | Protocol overhead (50 B) | Including outer IPv4 (20 B) + UDP (8 B) headers (78 B total) |
|---:|---:|---:|
| 1400 bytes (default) | 34,482 ppm (3.45%) | 52,774 ppm (5.28%) |
| 1202 bytes (outer IPv4 MTU 1280) | 39,936 ppm (3.99%) | 60,937 ppm (6.09%) |

The 5% NFR-003 target passes at the default 1400-byte inner MTU if only MultiLink protocol overhead is counted, but fails at both 1400 and 1202 if outer IPv4+UDP headers are counted. SIM-006 records both ratios and a warning; the denominator wording of NFR-003 remains an open question (ADR-0036, §15).

## 11. Scheduling

The wire protocol does not mandate a scheduler, but both sides SHOULD implement compatible feedback:

- Measure per-path RTT, jitter, loss, delivery rate and queue delay.
- Use weighted deficit round robin with weights proportional to measured capacity and health.
- Pace each path with a token bucket.
- Cap in-flight bytes per path at `2 × BDP`.
- Reduce weight when queue delay rises above `min_rtt + 100 ms` or loss exceeds 20%.
- Remove `Dead` paths from scheduling; probe them in the background.
- For `redundant` mode, send the same packet on N paths with the same `seq`; the receiver accepts the first copy and drops duplicates via the replay window. (Note: duplicate `seq` values are allowed only in redundant mode; the replay window treats the second copy as a duplicate.)

**M2 implementation note:** `PathScheduler` implements policies `balanced` (default), `throughput`, `latency`, `failover` and `redundant` (default 2 copies, validated `2..=8`). Weights derive from the path speed estimate (ADR-0044) clamped to `[min_rate_bps, capacity_bps]` (`DEFAULT_MIN_RATE_BPS = 1_000`), scaled by health (Ready 100%, Degraded 50% weight and pacing rate). `throughput` squares the normalized weight; `latency` selects the lowest-SRTT eligible path; `failover` selects the lowest-id eligible primary; `redundant` selects up to `redundant_copies` eligible paths. Backup paths enter the eligible pool only when no primary path is schedulable. Each path's token bucket holds one BDP at the effective pacing rate (floor `2 × MSS`) and in-flight bytes are capped at `max(2 × MSS, 2 × BDP)`; `mss_bytes` defaults to 1400. A path becomes Degraded after loss strictly above 20% (`200_000` ppm) or queue delay above `min_rtt + 100 ms` continuously for 2 s, and clears when the condition clears. `Suspect` and `Dead` paths are not schedulable. When no eligible path can accept a packet, it is queued FIFO up to 256 packets / 512 KiB with drop-oldest overflow. The scheduler is deterministic given caller-supplied timestamps and metrics; it performs no I/O.

## 12. Session and path limits

- Max paths per session: 8 (configurable, default 8).
- Max sessions per server: 16 (configurable).
- Max handshakes per second per source IP: 5.
- Max handshakes per second globally: 100.
- Idle session timeout: 120 s without any valid packet.
- Handshake timeout: 5 s per attempt, 5 attempts.
- Path heartbeat: 1 s on every path; `Suspect` after 2 missed, or earlier after unanswered quick probes (section 6.5). `Dead` after 3 missed.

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

**M2 implementation status (2026-12-29, including property-test and partial-zeroization follow-ups):** deterministic unit tests in `crates/multilink-proto` cover codec round trips and malformed inputs, Noise handshake success/failure/timestamp boundaries, replay boundaries, out-of-order transport decrypt and tamper rejection, reorder gaps/timeouts/overflow/control interleaving, scheduler distribution/health/pacing/redundant behavior, and partial secret zeroization (80 tests). Fixed deterministic handshake tests use a test-only fixed ephemeral key helper. `crates/multilink-proto/tests/property.rs` adds 15 property tests (fixed seed `0x4D756C74694C696E`, 64 cases, bounded inputs: arbitrary/mutated handshake and transport datagrams, codec/handshake round trips, canonical re-encoding, replay, reorder and scheduler properties), and `crates/multilink-core/tests/config_property.rs` adds 2 config properties; workspace total is **178 tests** (including 16 in `multilink-engine`: portable client/server session engine + real `127.0.0.1` UDP loopback tests, and 1 independent Noise cipher-suite vector test). `crates/multilink-sim` exercises the real `multilink-proto` handshake, transport, replay, reorder and scheduler in a seeded virtual-clock simulator (12 scenarios, 18 tests); `cargo bench -p multilink-proto` records codec/crypto/reorder/scheduler baselines (see `TEST_STRATEGY.md` §0.1–§0.1.3). **Still pending:** fuzz targets and smoke runs, independent-implementation interop, full zeroization of `snow` internal state, Linux TUN/NAT aggregation server, platform interface-bound transport/Wintun, and execution of the M2/M3 tests on Linux/WSL2 (only Windows was run).

Intended checks:

- Handshake: use `snow`'s Noise test vectors for the chosen pattern; add a fixed-seed test for deterministic messages.
- Packet codec: property tests for round-trip, truncated input, invalid lengths, unknown types.
- Replay window: boundary tests (0, 1, width - 1, width, width + 1, wraparound, duplicates, out-of-order).
- Reorder buffer: in-order, single gap, multiple gaps, timeout, overflow, late packets, control packets interleaved.
- Scheduler: statistical distribution tests with fixed seeds; no flakiness.
- MTU: size calculations for IPv4/IPv6 outer headers; PMTU fallback.
- Interop: client and server built from the same crate; a future independent implementation should be able to interoperate.

## 15. Open protocol questions (resolved interpretations per ADR-0042)

1. **Control sequence space:** keep global session sequence for control+data in v1; controls bypass data reorder and recorded control seq slots are skipped. Separate control space/key deferred.
2. **Replay window:** raised from 1024 to 4096 bits by ADR-0048; revisit after M5 high-BDP measurements.
3. **Redundant mode:** one encrypted datagram with a single session `seq` is sent on N paths; first authenticated copy is delivered and duplicate copies are dropped by the replay window. No separate copy ID in v1; inner `path_id` is the primary selected path and receivers accept authenticated copies from any registered session endpoint.
4. **Reorder timeout:** v1 default 5 ms/max 64 ms with a single sequential gap deadline; total hold limited to 200 ms by ADR-0048 (no ≤10 ms p95 claim); concurrent/adaptive tuning deferred until M3/M5 measurements.
5. **Stateless cookie:** deferred to v1.1; current timestamp + Noise IKpsk2 + rate limits are v1 controls.
6. **Path ID assignment:** client chooses `path_id` 0–7 in v1; server validates configure cap/duplicates. Product path set remains dynamic (no new fixed device cap); >8 paths requires protocol extension.
7. **IPv6:** v1 carries IPv4 inner packets only with explicit IPv6 leak-blocking policy; IPv6 inner carriage deferred; outer IPv6 may carry tunneled IPv4 with effective MTU 1182 at outer 1280.
8. **Multi-user / per-client PSK:** single-tenant v1 server with client static-key allowlist + one deployment PSK; multi-tenant/per-client PSK deferred.
9. **Full key-state zeroization:** our `PrivateKey`/`Psk`/config types wipe on drop (ADR-0040), but `snow 0.10.3` internal `HandshakeState`/`TransportState` state is opaque with no Drop/zeroize API and remains in memory; upstream/fork/wrapper approach and secret storage (DPAPI/Linux permissions) remain open M3/M4 work.
10. **NFR-003 overhead denominator:** resolved ADR-0042 — ≤5% target applies to MultiLink 50-byte protocol overhead (34,482 ppm at 1400; 39,936 ppm at 1202); wire overhead including outer IPv4+UDP is 52,774/60,937 ppm and always reported alongside with >5% warning.
11. **NFR-004 failover reference:** resolved ADR-0042 — operational target measures outage start to Suspect/removal from scheduling (SIM-003: 2,000,000 us); last-successful-PONG-to-Suspect (2,979,222 us) is a separate diagnostic warning.
