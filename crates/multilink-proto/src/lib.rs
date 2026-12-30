//! MultiLink v1 wire protocol core.
//!
//! This crate implements the protocol foundation described in
//! `docs/PROTOCOL.md`: framing codec, Noise `IKpsk2` handshake wrapper,
//! session transport with replay protection, bounded reorder buffer and a
//! WDRR scheduler with pacing and health feedback. It performs no network or
//! operating-system I/O.

pub mod codec;
pub mod error;
pub mod handshake;
pub mod key_text;
pub mod reorder;
pub mod replay;
pub mod scheduler;
pub mod transport;

pub use codec::{
    Body, Capabilities, EncryptedFrame, ErrorCode, ErrorMessage, InitPayload, InnerPacket,
    InnerType, OuterFrame, OuterType, PathAck, PathAckStatus, PathChallenge, PathHello,
    PathResponse, Ping, Pong, ResponsePayload, SessionClose, SessionCloseReason,
    decode_handshake_init_payload, decode_handshake_response_payload, decode_outer_frame,
    encode_handshake_init_payload, encode_handshake_response_payload, encode_outer_frame,
};
pub use error::{CodecError, HandshakeError, ReorderError, SchedulerError, TransportError};
pub use handshake::{
    ClientHello, Established, HandshakeInitiator, HandshakeResponder, InitiatorConfig, KeyId,
    PrivateKey, Psk, PublicKey, RejectedReply, ResponderConfig, generate_static_keypair, key_id,
    random_bytes,
};
pub use reorder::{
    DeliveredData, ReorderBuffer, ReorderConfig, ReorderStats, ReorderStep, SkipCause,
};
pub use replay::{ReplayDecision, ReplayWindow};
pub use scheduler::{
    DeferReason, DropReason, HealthState, PathConfig, PathMetricsUpdate, PathScheduler,
    PathSnapshot, ScheduleOutcome, ScheduleResult, SchedulerConfig, SchedulerStats,
    SchedulingPolicy,
};
pub use transport::{OpenedPacket, TransportSession, TransportStats};

/// Wire magic bytes (`"ML"`).
pub const MAGIC: [u8; 2] = *b"ML";
/// Protocol version.
pub const PROTOCOL_VERSION: u8 = 1;
/// Protocol version as carried in handshake payloads.
pub const PROTOCOL_VERSION_U16: u16 = 1;
/// Noise prologue exactly as specified by v1.
pub const PROLOGUE: &[u8] = b"MultiLink v1";
/// Noise protocol name.
pub const NOISE_PROTOCOL: &str = "Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s";

/// Default server UDP port.
pub const DEFAULT_PORT: u16 = 51820;

/// Maximum paths per session (path IDs 0..=7).
pub const MAX_PATHS: usize = 8;

/// Largest UDP payload over IPv4; every MultiLink datagram is bounded by this.
pub const MAX_UDP_DATAGRAM: usize = 65_507;

/// Default inner MTU.
pub const DEFAULT_INNER_MTU: u16 = 1400;
/// Fallback inner MTU used when PMTU probing fails.
pub const FALLBACK_INNER_MTU: u16 = 1280;
/// Minimum encodable inner MTU: the IPv4 minimum reassembly buffer (RFC 791).
///
/// Paths with small outer MTUs legitimately produce effective inner MTUs below
/// `FALLBACK_INNER_MTU` once tunnel and UDP/IPv4 headers are subtracted (for
/// example an outer IPv4 MTU of 1280 yields an effective inner MTU of 1202).
pub const MIN_INNER_MTU: u16 = 576;

/// Length of the common prefix (magic, version, type).
pub const PREFIX_LEN: usize = 4;
/// Length of the clear header on encrypted packets (`session_id`, `seq`).
pub const CLEAR_HEADER_LEN: usize = 16;
/// Length of the inner encrypted header.
pub const INNER_HEADER_LEN: usize = 14;
/// AEAD authentication tag length for ChaCha20-Poly1305.
pub const AEAD_TAG_LEN: usize = 16;
/// Length of `key_id`.
pub const KEY_ID_LEN: usize = 4;
/// Static X25519 key length.
pub const KEY_LEN: usize = 32;
/// Required PSK length.
pub const PSK_LEN: usize = 32;

/// Maximum UTF-8 byte length of a handshake/path label.
pub const MAX_LABEL_LEN: usize = 64;
/// Maximum UTF-8 byte length of a diagnostic control text.
pub const MAX_TEXT_LEN: usize = 256;

/// Handshake clock skew tolerance (±120 s in microseconds).
pub const HANDSHAKE_TIMESTAMP_TOLERANCE_US: u64 = 120_000_000;

/// v1 transport sequence/nonce ceiling (2^32 messages per direction).
pub const MAX_TRANSPORT_MESSAGES: u64 = 1 << 32;

/// Replay window size in bits.
pub const REPLAY_WINDOW_BITS: usize = 4096;

/// Default bounded reorder timeout (5 ms).
pub const DEFAULT_REORDER_TIMEOUT_US: u64 = 5_000;
/// Maximum allowed reorder timeout (64 ms).
pub const MAX_REORDER_TIMEOUT_US: u64 = 64_000;
/// Longest time a data packet may wait for earlier ones (200 ms).
pub const DEFAULT_REORDER_MAX_HOLD_US: u64 = 200_000;
/// Default maximum buffered data packets.
pub const DEFAULT_REORDER_MAX_PACKETS: usize = 4096;
/// Default maximum buffered data bytes (32 MB).
pub const DEFAULT_REORDER_MAX_BYTES: usize = 32 * 1024 * 1024;

/// Heartbeat interval on every registered path.
pub const HEARTBEAT_INTERVAL_US: u64 = 1_000_000;
/// A path becomes Suspect after this many missed heartbeats.
pub const HEARTBEAT_SUSPECT_MISSES: u32 = 2;
/// A path becomes Dead after this many missed heartbeats.
pub const HEARTBEAT_DEAD_MISSES: u32 = 3;
/// Consecutive heartbeat successes required to recover a Suspect/Dead path.
pub const HEARTBEAT_RECOVERY_SUCCESSES: u32 = 2;
/// Probe interval for Dead paths.
pub const DEAD_PROBE_INTERVAL_US: u64 = 2_000_000;
