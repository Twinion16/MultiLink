//! Wire codec for MultiLink v1.
//!
//! All integers are big-endian. Decoding never indexes unchecked and returns
//! [`CodecError`] for every malformed input. Encoding validates protocol
//! invariants (path IDs, labels, MTUs, payload lengths) and also returns typed
//! errors.

use crate::error::CodecError;
use crate::{
    AEAD_TAG_LEN, CLEAR_HEADER_LEN, DEFAULT_INNER_MTU, INNER_HEADER_LEN, KEY_ID_LEN, MAGIC,
    MAX_LABEL_LEN, MAX_PATHS, MAX_TEXT_LEN, MAX_UDP_DATAGRAM, MIN_INNER_MTU, PREFIX_LEN,
    PROTOCOL_VERSION,
};

/// Fixed payload length of `PING` in bytes.
pub const PING_PAYLOAD_LEN: usize = 56;
/// Fixed payload length of `PONG` in bytes.
pub const PONG_PAYLOAD_LEN: usize = 72;
/// Fixed payload length of `PATH_ACK` in bytes.
pub const PATH_ACK_PAYLOAD_LEN: usize = 30;
/// Fixed payload length of `PATH_CHALLENGE` in bytes.
pub const PATH_CHALLENGE_PAYLOAD_LEN: usize = 8;
/// Fixed payload length of `PATH_RESPONSE` in bytes.
pub const PATH_RESPONSE_PAYLOAD_LEN: usize = 8;
/// Minimum payload length of `SESSION_CLOSE` and `ERROR` (fixed fields + text length).
pub const CONTROL_TEXT_HEADER_LEN: usize = 6;
/// Minimum encrypted ciphertext length: AEAD tag + inner header.
pub const MIN_CIPHERTEXT_LEN: usize = AEAD_TAG_LEN + INNER_HEADER_LEN;
/// Size of a handshake datagram with an empty payload Noise message would be larger;
/// codec only enforces the common prefix and key ID.
pub const HANDSHAKE_HEADER_LEN: usize = PREFIX_LEN + KEY_ID_LEN;

/// Outer frame type from the common prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum OuterType {
    HandshakeInit = 1,
    HandshakeResp = 2,
    Control = 3,
    Data = 4,
}

impl OuterType {
    /// Parse a wire outer type byte.
    pub fn from_u8(value: u8) -> Result<Self, CodecError> {
        match value {
            1 => Ok(Self::HandshakeInit),
            2 => Ok(Self::HandshakeResp),
            3 => Ok(Self::Control),
            4 => Ok(Self::Data),
            other => Err(CodecError::InvalidOuterType(other)),
        }
    }

    /// Wire value.
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    /// Whether this outer type carries a clear encrypted frame header.
    pub const fn is_encrypted(self) -> bool {
        matches!(self, Self::Control | Self::Data)
    }

    /// Static label for diagnostics.
    pub const fn name(self) -> &'static str {
        match self {
            Self::HandshakeInit => "HANDSHAKE_INIT",
            Self::HandshakeResp => "HANDSHAKE_RESP",
            Self::Control => "CONTROL",
            Self::Data => "DATA",
        }
    }
}

/// Encrypted outer frame (prefix decoded).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncryptedFrame {
    /// `CONTROL` or `DATA`.
    pub outer_type: OuterType,
    /// Server-assigned session ID.
    pub session_id: u64,
    /// Session sequence number / Noise transport nonce.
    pub seq: u64,
    /// Noise transport message including the AEAD tag.
    pub ciphertext: Vec<u8>,
}

/// Decoded outer datagram.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OuterFrame {
    HandshakeInit {
        key_id: [u8; KEY_ID_LEN],
        noise_message: Vec<u8>,
    },
    HandshakeResp {
        key_id: [u8; KEY_ID_LEN],
        noise_message: Vec<u8>,
    },
    Encrypted(EncryptedFrame),
}

/// Borrowed view of a decoded encrypted outer frame (zero-copy).
pub(crate) enum OuterFrameRef<'a> {
    HandshakeInit,
    HandshakeResp,
    Encrypted {
        outer_type: OuterType,
        session_id: u64,
        seq: u64,
        ciphertext: &'a [u8],
    },
}

/// Decode a complete UDP datagram without copying the ciphertext payload.
pub(crate) fn decode_outer_frame_ref(datagram: &[u8]) -> Result<OuterFrameRef<'_>, CodecError> {
    if datagram.len() > MAX_UDP_DATAGRAM {
        return Err(CodecError::DatagramTooLarge {
            len: datagram.len(),
        });
    }
    let mut reader = Reader::new(datagram, "common prefix");
    let magic = reader.array::<2>()?;
    if magic != MAGIC {
        return Err(CodecError::InvalidMagic(magic));
    }
    let version = reader.u8()?;
    if version != PROTOCOL_VERSION {
        return Err(CodecError::UnsupportedVersion(version));
    }
    let outer_type = OuterType::from_u8(reader.u8()?)?;
    match outer_type {
        OuterType::HandshakeInit | OuterType::HandshakeResp => {
            let _key_id = reader.array::<KEY_ID_LEN>()?;
            if reader.rest().is_empty() {
                return Err(CodecError::EmptyPayload {
                    kind: "handshake Noise message",
                });
            }
            if outer_type == OuterType::HandshakeInit {
                Ok(OuterFrameRef::HandshakeInit)
            } else {
                Ok(OuterFrameRef::HandshakeResp)
            }
        }
        OuterType::Control | OuterType::Data => {
            let session_id = reader.u64()?;
            let seq = reader.u64()?;
            let ciphertext = reader.rest();
            if ciphertext.len() < MIN_CIPHERTEXT_LEN {
                return Err(CodecError::Truncated {
                    context: "encrypted ciphertext",
                    needed: MIN_CIPHERTEXT_LEN,
                    available: ciphertext.len(),
                });
            }
            Ok(OuterFrameRef::Encrypted {
                outer_type,
                session_id,
                seq,
                ciphertext,
            })
        }
    }
}

/// Decode a complete UDP datagram into an outer frame.
pub fn decode_outer_frame(datagram: &[u8]) -> Result<OuterFrame, CodecError> {
    if datagram.len() > MAX_UDP_DATAGRAM {
        return Err(CodecError::DatagramTooLarge {
            len: datagram.len(),
        });
    }
    let mut reader = Reader::new(datagram, "common prefix");
    let magic = reader.array::<2>()?;
    if magic != MAGIC {
        return Err(CodecError::InvalidMagic(magic));
    }
    let version = reader.u8()?;
    if version != PROTOCOL_VERSION {
        return Err(CodecError::UnsupportedVersion(version));
    }
    let outer_type = OuterType::from_u8(reader.u8()?)?;
    match outer_type {
        OuterType::HandshakeInit | OuterType::HandshakeResp => {
            let key_id = reader.array::<KEY_ID_LEN>()?;
            let noise_message = reader.rest().to_vec();
            if noise_message.is_empty() {
                return Err(CodecError::EmptyPayload {
                    kind: "handshake Noise message",
                });
            }
            if outer_type == OuterType::HandshakeInit {
                Ok(OuterFrame::HandshakeInit {
                    key_id,
                    noise_message,
                })
            } else {
                Ok(OuterFrame::HandshakeResp {
                    key_id,
                    noise_message,
                })
            }
        }
        OuterType::Control | OuterType::Data => {
            let session_id = reader.u64()?;
            let seq = reader.u64()?;
            let ciphertext = reader.rest().to_vec();
            if ciphertext.len() < MIN_CIPHERTEXT_LEN {
                return Err(CodecError::Truncated {
                    context: "encrypted ciphertext",
                    needed: MIN_CIPHERTEXT_LEN,
                    available: ciphertext.len(),
                });
            }
            Ok(OuterFrame::Encrypted(EncryptedFrame {
                outer_type,
                session_id,
                seq,
                ciphertext,
            }))
        }
    }
}

/// Encode an outer frame into a complete UDP datagram.
pub fn encode_outer_frame(frame: &OuterFrame) -> Result<Vec<u8>, CodecError> {
    match frame {
        OuterFrame::HandshakeInit {
            key_id,
            noise_message,
        }
        | OuterFrame::HandshakeResp {
            key_id,
            noise_message,
        } => {
            if noise_message.is_empty() {
                return Err(CodecError::EmptyPayload {
                    kind: "handshake Noise message",
                });
            }
            let total = HANDSHAKE_HEADER_LEN
                .checked_add(noise_message.len())
                .ok_or(CodecError::DatagramTooLarge { len: usize::MAX })?;
            if total > MAX_UDP_DATAGRAM {
                return Err(CodecError::DatagramTooLarge { len: total });
            }
            let outer_type = match frame {
                OuterFrame::HandshakeInit { .. } => OuterType::HandshakeInit,
                OuterFrame::HandshakeResp { .. } => OuterType::HandshakeResp,
                OuterFrame::Encrypted(_) => unreachable!(),
            };
            let mut out = Vec::with_capacity(total);
            out.extend_from_slice(&MAGIC);
            out.push(PROTOCOL_VERSION);
            out.push(outer_type.as_u8());
            out.extend_from_slice(key_id);
            out.extend_from_slice(noise_message);
            Ok(out)
        }
        OuterFrame::Encrypted(encrypted) => {
            if !encrypted.outer_type.is_encrypted() {
                return Err(CodecError::UnexpectedOuterType("encrypted frame"));
            }
            if encrypted.ciphertext.len() < MIN_CIPHERTEXT_LEN {
                return Err(CodecError::Truncated {
                    context: "encrypted ciphertext",
                    needed: MIN_CIPHERTEXT_LEN,
                    available: encrypted.ciphertext.len(),
                });
            }
            let total = PREFIX_LEN
                .checked_add(CLEAR_HEADER_LEN)
                .and_then(|v| v.checked_add(encrypted.ciphertext.len()))
                .ok_or(CodecError::DatagramTooLarge { len: usize::MAX })?;
            if total > MAX_UDP_DATAGRAM {
                return Err(CodecError::DatagramTooLarge { len: total });
            }
            let mut out = Vec::with_capacity(total);
            out.extend_from_slice(&MAGIC);
            out.push(PROTOCOL_VERSION);
            out.push(encrypted.outer_type.as_u8());
            out.extend_from_slice(&encrypted.session_id.to_be_bytes());
            out.extend_from_slice(&encrypted.seq.to_be_bytes());
            out.extend_from_slice(&encrypted.ciphertext);
            Ok(out)
        }
    }
}

/// Capability bitmask carried in handshake payloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Capabilities(pub u32);

impl Capabilities {
    /// IPv4 inner packets supported.
    pub const IPV4: u32 = 1 << 0;
    /// IPv6 inner packets supported.
    pub const IPV6: u32 = 1 << 1;
    /// Forward error correction supported (reserved).
    pub const FEC: u32 = 1 << 2;
    /// Redundant scheduling mode supported.
    pub const REDUNDANT: u32 = 1 << 3;
    /// Path validation (`PATH_CHALLENGE`/`PATH_RESPONSE`) supported.
    pub const PATH_VALIDATION: u32 = 1 << 4;
    /// Capability bits required from a v1 client.
    pub const V1_CLIENT: Self = Self(Self::IPV4 | Self::PATH_VALIDATION);

    /// Raw bitmask.
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Whether all bits in `mask` are set.
    pub const fn contains(self, mask: u32) -> bool {
        self.0 & mask == mask
    }

    /// Whether IPv4 is advertised.
    pub const fn ipv4(self) -> bool {
        self.contains(Self::IPV4)
    }
}

/// Client `HANDSHAKE_INIT` payload (inside Noise).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitPayload {
    /// Client wall-clock time in microseconds since Unix epoch.
    pub timestamp_us: u64,
    /// 16 random bytes unique per handshake attempt.
    pub client_nonce: [u8; 16],
    /// Protocol version (must be 1).
    pub proto_version: u16,
    /// Capability bitmask.
    pub capabilities: Capabilities,
    /// Human-readable device label, at most 64 UTF-8 bytes; must not contain secrets.
    pub client_label: String,
}

/// Server `HANDSHAKE_RESP` payload (inside Noise).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResponsePayload {
    /// Server-assigned non-zero session ID.
    pub session_id: u64,
    /// Server wall-clock time in microseconds since Unix epoch.
    pub server_time_us: u64,
    /// Server inner MTU.
    pub accepted_mtu: u16,
    /// Server capability bitmask.
    pub server_capabilities: Capabilities,
    /// Optional server label, at most 64 UTF-8 bytes.
    pub server_label: String,
}

/// A complete service/control message body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    /// Complete inner IP packet (IPv4 in v1).
    Data(Vec<u8>),
    /// Heartbeat request.
    Ping(Ping),
    /// Heartbeat response and feedback.
    Pong(Pong),
    /// Register or re-register a path.
    PathHello(PathHello),
    /// Path registration response.
    PathAck(PathAck),
    /// Challenge sent to an unvalidated path address.
    PathChallenge(PathChallenge),
    /// Response proving reachability of an unvalidated path address.
    PathResponse(PathResponse),
    /// Intentionally remove a path.
    PathClose,
    /// Close the session.
    SessionClose(SessionClose),
    /// Protocol error notification.
    Error(ErrorMessage),
}

/// Inner packet type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum InnerType {
    Data = 0,
    Ping = 1,
    Pong = 2,
    PathHello = 3,
    PathAck = 4,
    PathClose = 5,
    SessionClose = 6,
    Error = 7,
    PathChallenge = 9,
    PathResponse = 10,
}

impl InnerType {
    /// Parse an inner type byte. Inner type 8 (`REKEY`) is reserved in v1.
    pub fn from_u8(value: u8) -> Result<Self, CodecError> {
        match value {
            0 => Ok(Self::Data),
            1 => Ok(Self::Ping),
            2 => Ok(Self::Pong),
            3 => Ok(Self::PathHello),
            4 => Ok(Self::PathAck),
            5 => Ok(Self::PathClose),
            6 => Ok(Self::SessionClose),
            7 => Ok(Self::Error),
            8 => Err(CodecError::ReservedInnerType(8)),
            9 => Ok(Self::PathChallenge),
            10 => Ok(Self::PathResponse),
            other => Err(CodecError::InvalidInnerType(other)),
        }
    }

    /// Wire value.
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    /// Readable name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Data => "DATA",
            Self::Ping => "PING",
            Self::Pong => "PONG",
            Self::PathHello => "PATH_HELLO",
            Self::PathAck => "PATH_ACK",
            Self::PathClose => "PATH_CLOSE",
            Self::SessionClose => "SESSION_CLOSE",
            Self::Error => "ERROR",
            Self::PathChallenge => "PATH_CHALLENGE",
            Self::PathResponse => "PATH_RESPONSE",
        }
    }
}

impl Body {
    /// Inner type tag for this body.
    pub const fn inner_type(&self) -> InnerType {
        match self {
            Self::Data(_) => InnerType::Data,
            Self::Ping(_) => InnerType::Ping,
            Self::Pong(_) => InnerType::Pong,
            Self::PathHello(_) => InnerType::PathHello,
            Self::PathAck(_) => InnerType::PathAck,
            Self::PathChallenge(_) => InnerType::PathChallenge,
            Self::PathResponse(_) => InnerType::PathResponse,
            Self::PathClose => InnerType::PathClose,
            Self::SessionClose(_) => InnerType::SessionClose,
            Self::Error(_) => InnerType::Error,
        }
    }

    /// Whether this is a data-plane packet.
    pub const fn is_data(&self) -> bool {
        matches!(self, Self::Data(_))
    }

    /// Encode only the body payload bytes (the inner header is added by
    /// [`InnerPacket::encode`]).
    pub fn encode_payload(&self) -> Result<Vec<u8>, CodecError> {
        match self {
            Self::Data(payload) => {
                if payload.is_empty() {
                    return Err(CodecError::EmptyData);
                }
                if payload.len() > u16::MAX as usize {
                    return Err(CodecError::PayloadTooLarge { len: payload.len() });
                }
                Ok(payload.clone())
            }
            Self::Ping(ping) => Ok(ping.encode_payload()),
            Self::Pong(pong) => Ok(pong.encode_payload()),
            Self::PathHello(hello) => hello.encode_payload(),
            Self::PathAck(ack) => Ok(ack.encode_payload()),
            Self::PathChallenge(challenge) => Ok(challenge.encode_payload()),
            Self::PathResponse(response) => Ok(response.encode_payload()),
            Self::PathClose => Ok(Vec::new()),
            Self::SessionClose(close) => close.encode_payload(),
            Self::Error(error) => error.encode_payload(),
        }
    }

    /// Decode a body payload for a known inner type.
    pub fn decode_payload(inner_type: InnerType, payload: &[u8]) -> Result<Self, CodecError> {
        match inner_type {
            InnerType::Data => {
                if payload.is_empty() {
                    return Err(CodecError::EmptyData);
                }
                Ok(Self::Data(payload.to_vec()))
            }
            InnerType::Ping => Ok(Self::Ping(Ping::decode_payload(payload)?)),
            InnerType::Pong => Ok(Self::Pong(Pong::decode_payload(payload)?)),
            InnerType::PathHello => Ok(Self::PathHello(PathHello::decode_payload(payload)?)),
            InnerType::PathAck => Ok(Self::PathAck(PathAck::decode_payload(payload)?)),
            InnerType::PathChallenge => {
                Ok(Self::PathChallenge(PathChallenge::decode_payload(payload)?))
            }
            InnerType::PathResponse => {
                Ok(Self::PathResponse(PathResponse::decode_payload(payload)?))
            }
            InnerType::PathClose => {
                if !payload.is_empty() {
                    return Err(CodecError::NonEmptyPayload {
                        kind: "PATH_CLOSE",
                        len: payload.len(),
                    });
                }
                Ok(Self::PathClose)
            }
            InnerType::SessionClose => {
                Ok(Self::SessionClose(SessionClose::decode_payload(payload)?))
            }
            InnerType::Error => Ok(Self::Error(ErrorMessage::decode_payload(payload)?)),
        }
    }
}

/// Decrypted inner packet (inner header + decoded body).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InnerPacket {
    /// Path ID 0..=7.
    pub path_id: u8,
    /// Reserved flags; senders set 0 in v1, receivers ignore unknown bits.
    pub flags: u16,
    /// Sender's monotonic timestamp at encryption time, microseconds.
    pub timestamp_us: u64,
    /// Decoded body.
    pub body: Body,
}

impl InnerPacket {
    /// Construct a packet with reserved flags set to zero.
    pub fn new(path_id: u8, timestamp_us: u64, body: Body) -> Self {
        Self {
            path_id,
            flags: 0,
            timestamp_us,
            body,
        }
    }

    /// Encode the inner header and body into `out` (reusing its allocation).
    pub(crate) fn encode_into(&self, out: &mut Vec<u8>) -> Result<(), CodecError> {
        if usize::from(self.path_id) >= MAX_PATHS {
            return Err(CodecError::InvalidPathId(self.path_id));
        }
        match &self.body {
            Body::PathHello(hello) if hello.path_id != self.path_id => {
                return Err(CodecError::PathIdMismatch {
                    header: self.path_id,
                    body: hello.path_id,
                });
            }
            Body::PathAck(ack) if ack.path_id != self.path_id => {
                return Err(CodecError::PathIdMismatch {
                    header: self.path_id,
                    body: ack.path_id,
                });
            }
            _ => {}
        }
        out.clear();
        match &self.body {
            Body::Data(payload) => {
                if payload.is_empty() {
                    return Err(CodecError::EmptyData);
                }
                if payload.len() > u16::MAX as usize {
                    return Err(CodecError::PayloadTooLarge { len: payload.len() });
                }
                out.reserve(INNER_HEADER_LEN + payload.len());
                out.push(InnerType::Data.as_u8());
                out.push(self.path_id);
                out.extend_from_slice(&self.flags.to_be_bytes());
                out.extend_from_slice(&self.timestamp_us.to_be_bytes());
                out.extend_from_slice(&(payload.len() as u16).to_be_bytes());
                out.extend_from_slice(payload);
            }
            _ => {
                let payload = self.body.encode_payload()?;
                if payload.len() > u16::MAX as usize {
                    return Err(CodecError::PayloadTooLarge { len: payload.len() });
                }
                out.reserve(INNER_HEADER_LEN + payload.len());
                out.push(self.body.inner_type().as_u8());
                out.push(self.path_id);
                out.extend_from_slice(&self.flags.to_be_bytes());
                out.extend_from_slice(&self.timestamp_us.to_be_bytes());
                out.extend_from_slice(&(payload.len() as u16).to_be_bytes());
                out.extend_from_slice(&payload);
            }
        }
        Ok(())
    }

    /// Encode the inner header and body into the Noise plaintext.
    pub fn encode(&self) -> Result<Vec<u8>, CodecError> {
        let mut out = Vec::new();
        self.encode_into(&mut out)?;
        Ok(out)
    }

    /// Decode Noise plaintext into an inner packet, validating the inner
    /// length, path ID and body invariants.
    pub fn decode(plaintext: &[u8]) -> Result<Self, CodecError> {
        if plaintext.len() < INNER_HEADER_LEN {
            return Err(CodecError::Truncated {
                context: "inner header",
                needed: INNER_HEADER_LEN,
                available: plaintext.len(),
            });
        }
        let mut reader = Reader::new(&plaintext[..INNER_HEADER_LEN], "inner header");
        let inner_type = InnerType::from_u8(reader.u8()?)?;
        let path_id = reader.u8()?;
        let flags = reader.u16()?;
        let timestamp_us = reader.u64()?;
        let payload_len = usize::from(reader.u16()?);
        if usize::from(path_id) >= MAX_PATHS {
            return Err(CodecError::InvalidPathId(path_id));
        }
        let payload = &plaintext[INNER_HEADER_LEN..];
        if payload.len() != payload_len {
            return Err(CodecError::LengthMismatch {
                declared: payload_len,
                actual: payload.len(),
            });
        }
        let body = Body::decode_payload(inner_type, payload)?;
        match &body {
            Body::PathHello(hello) if hello.path_id != path_id => {
                return Err(CodecError::PathIdMismatch {
                    header: path_id,
                    body: hello.path_id,
                });
            }
            Body::PathAck(ack) if ack.path_id != path_id => {
                return Err(CodecError::PathIdMismatch {
                    header: path_id,
                    body: ack.path_id,
                });
            }
            _ => {}
        }
        Ok(Self {
            path_id,
            flags,
            timestamp_us,
            body,
        })
    }
}

/// `PING` payload (56 bytes on the wire).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ping {
    pub ping_id: u64,
    pub send_time_us: u64,
    pub path_seq: u64,
    pub rx_bytes: u64,
    pub rx_packets: u64,
    pub rx_lost: u64,
    pub queue_delay_us: u32,
}

impl Ping {
    fn encode_payload(self) -> Vec<u8> {
        let mut out = Vec::with_capacity(PING_PAYLOAD_LEN);
        out.extend_from_slice(&self.ping_id.to_be_bytes());
        out.extend_from_slice(&self.send_time_us.to_be_bytes());
        out.extend_from_slice(&self.path_seq.to_be_bytes());
        out.extend_from_slice(&self.rx_bytes.to_be_bytes());
        out.extend_from_slice(&self.rx_packets.to_be_bytes());
        out.extend_from_slice(&self.rx_lost.to_be_bytes());
        out.extend_from_slice(&self.queue_delay_us.to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes());
        debug_assert_eq!(out.len(), PING_PAYLOAD_LEN);
        out
    }

    fn decode_payload(payload: &[u8]) -> Result<Self, CodecError> {
        require_len(payload, PING_PAYLOAD_LEN)?;
        let mut r = Reader::new(payload, "PING payload");
        let ping_id = r.u64()?;
        let send_time_us = r.u64()?;
        let path_seq = r.u64()?;
        let rx_bytes = r.u64()?;
        let rx_packets = r.u64()?;
        let rx_lost = r.u64()?;
        let queue_delay_us = r.u32()?;
        let _reserved = r.u32()?;
        r.finish()?;
        Ok(Self {
            ping_id,
            send_time_us,
            path_seq,
            rx_bytes,
            rx_packets,
            rx_lost,
            queue_delay_us,
        })
    }
}

/// `PONG` payload (72 bytes on the wire).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pong {
    pub ping_id: u64,
    pub echo_time_us: u64,
    pub recv_time_us: u64,
    pub send_time_us: u64,
    pub path_seq: u64,
    pub rx_bytes: u64,
    pub rx_packets: u64,
    pub rx_lost: u64,
    pub queue_delay_us: u32,
}

impl Pong {
    fn encode_payload(self) -> Vec<u8> {
        let mut out = Vec::with_capacity(PONG_PAYLOAD_LEN);
        out.extend_from_slice(&self.ping_id.to_be_bytes());
        out.extend_from_slice(&self.echo_time_us.to_be_bytes());
        out.extend_from_slice(&self.recv_time_us.to_be_bytes());
        out.extend_from_slice(&self.send_time_us.to_be_bytes());
        out.extend_from_slice(&self.path_seq.to_be_bytes());
        out.extend_from_slice(&self.rx_bytes.to_be_bytes());
        out.extend_from_slice(&self.rx_packets.to_be_bytes());
        out.extend_from_slice(&self.rx_lost.to_be_bytes());
        out.extend_from_slice(&self.queue_delay_us.to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes());
        debug_assert_eq!(out.len(), PONG_PAYLOAD_LEN);
        out
    }

    fn decode_payload(payload: &[u8]) -> Result<Self, CodecError> {
        require_len(payload, PONG_PAYLOAD_LEN)?;
        let mut r = Reader::new(payload, "PONG payload");
        let ping_id = r.u64()?;
        let echo_time_us = r.u64()?;
        let recv_time_us = r.u64()?;
        let send_time_us = r.u64()?;
        let path_seq = r.u64()?;
        let rx_bytes = r.u64()?;
        let rx_packets = r.u64()?;
        let rx_lost = r.u64()?;
        let queue_delay_us = r.u32()?;
        let _reserved = r.u32()?;
        r.finish()?;
        Ok(Self {
            ping_id,
            echo_time_us,
            recv_time_us,
            send_time_us,
            path_seq,
            rx_bytes,
            rx_packets,
            rx_lost,
            queue_delay_us,
        })
    }
}

/// `PATH_HELLO` body (24 bytes + label).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathHello {
    pub path_id: u8,
    pub if_index: u32,
    pub local_ip: [u8; 16],
    pub mtu: u16,
    pub label: String,
}

impl PathHello {
    fn encode_payload(&self) -> Result<Vec<u8>, CodecError> {
        validate_path_id(self.path_id)?;
        validate_mtu(self.mtu)?;
        validate_label(&self.label)?;
        let mut out = Vec::with_capacity(24 + self.label.len());
        out.push(self.path_id);
        out.extend_from_slice(&self.if_index.to_be_bytes());
        out.extend_from_slice(&self.local_ip);
        out.extend_from_slice(&self.mtu.to_be_bytes());
        out.push(self.label.len() as u8);
        out.extend_from_slice(self.label.as_bytes());
        Ok(out)
    }

    fn decode_payload(payload: &[u8]) -> Result<Self, CodecError> {
        if payload.len() < 24 {
            return Err(CodecError::Truncated {
                context: "PATH_HELLO payload",
                needed: 24,
                available: payload.len(),
            });
        }
        let mut r = Reader::new(payload, "PATH_HELLO payload");
        let path_id = r.u8()?;
        validate_path_id(path_id)?;
        let if_index = r.u32()?;
        let local_ip = r.array::<16>()?;
        let mtu = r.u16()?;
        validate_mtu(mtu)?;
        let label = r.label()?;
        r.finish()?;
        Ok(Self {
            path_id,
            if_index,
            local_ip,
            mtu,
            label,
        })
    }
}

/// `PATH_CHALLENGE` body (8-byte token).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PathChallenge {
    pub token: [u8; PATH_CHALLENGE_PAYLOAD_LEN],
}

impl std::fmt::Debug for PathChallenge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PathChallenge([redacted])")
    }
}

impl PathChallenge {
    fn encode_payload(self) -> Vec<u8> {
        self.token.to_vec()
    }

    fn decode_payload(payload: &[u8]) -> Result<Self, CodecError> {
        require_len(payload, PATH_CHALLENGE_PAYLOAD_LEN)?;
        let mut token = [0u8; PATH_CHALLENGE_PAYLOAD_LEN];
        token.copy_from_slice(payload);
        Ok(Self { token })
    }
}

/// `PATH_RESPONSE` body (8-byte token).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PathResponse {
    pub token: [u8; PATH_RESPONSE_PAYLOAD_LEN],
}

impl std::fmt::Debug for PathResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PathResponse([redacted])")
    }
}

impl PathResponse {
    fn encode_payload(self) -> Vec<u8> {
        self.token.to_vec()
    }

    fn decode_payload(payload: &[u8]) -> Result<Self, CodecError> {
        require_len(payload, PATH_RESPONSE_PAYLOAD_LEN)?;
        let mut token = [0u8; PATH_RESPONSE_PAYLOAD_LEN];
        token.copy_from_slice(payload);
        Ok(Self { token })
    }
}

/// `PATH_ACK` status codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum PathAckStatus {
    Accepted = 0,
    PathLimit = 1,
    Mtu = 2,
    Duplicate = 3,
}

impl PathAckStatus {
    fn from_u8(value: u8) -> Result<Self, CodecError> {
        match value {
            0 => Ok(Self::Accepted),
            1 => Ok(Self::PathLimit),
            2 => Ok(Self::Mtu),
            3 => Ok(Self::Duplicate),
            other => Err(CodecError::InvalidPathAckStatus(other)),
        }
    }
}

/// `PATH_ACK` body (30 bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathAck {
    pub path_id: u8,
    pub status: PathAckStatus,
    pub observed_ip: [u8; 16],
    pub observed_port: u16,
    pub server_mtu: u16,
    pub server_time_us: u64,
}

impl PathAck {
    fn encode_payload(self) -> Vec<u8> {
        let mut out = Vec::with_capacity(PATH_ACK_PAYLOAD_LEN);
        out.push(self.path_id);
        out.push(self.status as u8);
        out.extend_from_slice(&self.observed_ip);
        out.extend_from_slice(&self.observed_port.to_be_bytes());
        out.extend_from_slice(&self.server_mtu.to_be_bytes());
        out.extend_from_slice(&self.server_time_us.to_be_bytes());
        debug_assert_eq!(out.len(), PATH_ACK_PAYLOAD_LEN);
        out
    }

    fn decode_payload(payload: &[u8]) -> Result<Self, CodecError> {
        require_len(payload, PATH_ACK_PAYLOAD_LEN)?;
        let mut r = Reader::new(payload, "PATH_ACK payload");
        let path_id = r.u8()?;
        validate_path_id(path_id)?;
        let status = PathAckStatus::from_u8(r.u8()?)?;
        let observed_ip = r.array::<16>()?;
        let observed_port = r.u16()?;
        let server_mtu = r.u16()?;
        validate_mtu(server_mtu)?;
        let server_time_us = r.u64()?;
        r.finish()?;
        Ok(Self {
            path_id,
            status,
            observed_ip,
            observed_port,
            server_mtu,
            server_time_us,
        })
    }
}

/// `SESSION_CLOSE` reason codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum SessionCloseReason {
    Normal = 0,
    IdleTimeout = 1,
    AuthFailure = 2,
    ProtocolError = 3,
    ServerShutdown = 4,
    ClientShutdown = 5,
}

impl SessionCloseReason {
    fn from_u8(value: u8) -> Result<Self, CodecError> {
        match value {
            0 => Ok(Self::Normal),
            1 => Ok(Self::IdleTimeout),
            2 => Ok(Self::AuthFailure),
            3 => Ok(Self::ProtocolError),
            4 => Ok(Self::ServerShutdown),
            5 => Ok(Self::ClientShutdown),
            other => Err(CodecError::InvalidSessionCloseReason(other)),
        }
    }
}

/// `SESSION_CLOSE` body (6 bytes + UTF-8 text, at most 256 bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionClose {
    pub reason: SessionCloseReason,
    pub text: String,
}

impl SessionClose {
    fn encode_payload(&self) -> Result<Vec<u8>, CodecError> {
        validate_text(&self.text)?;
        let mut out = Vec::with_capacity(CONTROL_TEXT_HEADER_LEN + self.text.len());
        out.push(self.reason as u8);
        out.extend_from_slice(&[0u8; 3]);
        out.extend_from_slice(&(self.text.len() as u16).to_be_bytes());
        out.extend_from_slice(self.text.as_bytes());
        Ok(out)
    }

    fn decode_payload(payload: &[u8]) -> Result<Self, CodecError> {
        if payload.len() < CONTROL_TEXT_HEADER_LEN {
            return Err(CodecError::Truncated {
                context: "SESSION_CLOSE payload",
                needed: CONTROL_TEXT_HEADER_LEN,
                available: payload.len(),
            });
        }
        let mut r = Reader::new(payload, "SESSION_CLOSE payload");
        let reason = SessionCloseReason::from_u8(r.u8()?)?;
        let _reserved = r.array::<3>()?;
        let text = r.text()?;
        r.finish()?;
        Ok(Self { reason, text })
    }
}

/// `ERROR` code values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum ErrorCode {
    AuthFailed = 1,
    Replay = 2,
    UnknownSession = 3,
    PathLimit = 4,
    MtuTooLarge = 5,
    RateLimited = 6,
    ProtocolError = 7,
    ServerBusy = 8,
    SessionExpired = 9,
}

impl ErrorCode {
    fn from_u16(value: u16) -> Result<Self, CodecError> {
        match value {
            1 => Ok(Self::AuthFailed),
            2 => Ok(Self::Replay),
            3 => Ok(Self::UnknownSession),
            4 => Ok(Self::PathLimit),
            5 => Ok(Self::MtuTooLarge),
            6 => Ok(Self::RateLimited),
            7 => Ok(Self::ProtocolError),
            8 => Ok(Self::ServerBusy),
            9 => Ok(Self::SessionExpired),
            other => Err(CodecError::InvalidErrorCode(other)),
        }
    }
}

/// `ERROR` body (6 bytes + UTF-8 diagnostic text, at most 256 bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorMessage {
    pub code: ErrorCode,
    pub text: String,
}

impl ErrorMessage {
    fn encode_payload(&self) -> Result<Vec<u8>, CodecError> {
        validate_text(&self.text)?;
        let mut out = Vec::with_capacity(CONTROL_TEXT_HEADER_LEN + self.text.len());
        out.extend_from_slice(&(self.code as u16).to_be_bytes());
        out.extend_from_slice(&[0u8; 2]);
        out.extend_from_slice(&(self.text.len() as u16).to_be_bytes());
        out.extend_from_slice(self.text.as_bytes());
        Ok(out)
    }

    fn decode_payload(payload: &[u8]) -> Result<Self, CodecError> {
        if payload.len() < CONTROL_TEXT_HEADER_LEN {
            return Err(CodecError::Truncated {
                context: "ERROR payload",
                needed: CONTROL_TEXT_HEADER_LEN,
                available: payload.len(),
            });
        }
        let mut r = Reader::new(payload, "ERROR payload");
        let code = ErrorCode::from_u16(r.u16()?)?;
        let _reserved = r.u16()?;
        let text = r.text()?;
        r.finish()?;
        Ok(Self { code, text })
    }
}

/// Encode a client `HANDSHAKE_INIT` payload.
pub fn encode_handshake_init_payload(payload: &InitPayload) -> Result<Vec<u8>, CodecError> {
    validate_label(&payload.client_label)?;
    let mut out = Vec::with_capacity(31 + payload.client_label.len());
    out.extend_from_slice(&payload.timestamp_us.to_be_bytes());
    out.extend_from_slice(&payload.client_nonce);
    out.extend_from_slice(&payload.proto_version.to_be_bytes());
    out.extend_from_slice(&payload.capabilities.bits().to_be_bytes());
    out.push(payload.client_label.len() as u8);
    out.extend_from_slice(payload.client_label.as_bytes());
    Ok(out)
}

/// Decode a client `HANDSHAKE_INIT` payload (structural validation only;
/// timestamp and version policy are enforced by the handshake module).
pub fn decode_handshake_init_payload(bytes: &[u8]) -> Result<InitPayload, CodecError> {
    if bytes.len() < 31 {
        return Err(CodecError::Truncated {
            context: "HANDSHAKE_INIT payload",
            needed: 31,
            available: bytes.len(),
        });
    }
    let mut r = Reader::new(bytes, "HANDSHAKE_INIT payload");
    let timestamp_us = r.u64()?;
    let client_nonce = r.array::<16>()?;
    let proto_version = r.u16()?;
    let capabilities = Capabilities(r.u32()?);
    let client_label = r.label()?;
    r.finish()?;
    Ok(InitPayload {
        timestamp_us,
        client_nonce,
        proto_version,
        capabilities,
        client_label,
    })
}

/// Encode a server `HANDSHAKE_RESP` payload.
pub fn encode_handshake_response_payload(payload: &ResponsePayload) -> Result<Vec<u8>, CodecError> {
    validate_mtu(payload.accepted_mtu)?;
    validate_label(&payload.server_label)?;
    let mut out = Vec::with_capacity(23 + payload.server_label.len());
    out.extend_from_slice(&payload.session_id.to_be_bytes());
    out.extend_from_slice(&payload.server_time_us.to_be_bytes());
    out.extend_from_slice(&payload.accepted_mtu.to_be_bytes());
    out.extend_from_slice(&payload.server_capabilities.bits().to_be_bytes());
    out.push(payload.server_label.len() as u8);
    out.extend_from_slice(payload.server_label.as_bytes());
    Ok(out)
}

/// Decode a server `HANDSHAKE_RESP` payload (structural validation only).
pub fn decode_handshake_response_payload(bytes: &[u8]) -> Result<ResponsePayload, CodecError> {
    if bytes.len() < 23 {
        return Err(CodecError::Truncated {
            context: "HANDSHAKE_RESP payload",
            needed: 23,
            available: bytes.len(),
        });
    }
    let mut r = Reader::new(bytes, "HANDSHAKE_RESP payload");
    let session_id = r.u64()?;
    let server_time_us = r.u64()?;
    let accepted_mtu = r.u16()?;
    validate_mtu(accepted_mtu)?;
    let server_capabilities = Capabilities(r.u32()?);
    let server_label = r.label()?;
    r.finish()?;
    Ok(ResponsePayload {
        session_id,
        server_time_us,
        accepted_mtu,
        server_capabilities,
        server_label,
    })
}

fn validate_path_id(path_id: u8) -> Result<(), CodecError> {
    if usize::from(path_id) >= MAX_PATHS {
        Err(CodecError::InvalidPathId(path_id))
    } else {
        Ok(())
    }
}

fn validate_mtu(mtu: u16) -> Result<(), CodecError> {
    if mtu < MIN_INNER_MTU {
        Err(CodecError::InvalidMtu(mtu))
    } else {
        Ok(())
    }
}

fn validate_label(label: &str) -> Result<(), CodecError> {
    if label.len() > MAX_LABEL_LEN {
        Err(CodecError::LabelTooLong { len: label.len() })
    } else {
        Ok(())
    }
}

fn validate_text(text: &str) -> Result<(), CodecError> {
    if text.len() > MAX_TEXT_LEN {
        Err(CodecError::TextTooLong { len: text.len() })
    } else {
        Ok(())
    }
}

fn require_len(payload: &[u8], expected: usize) -> Result<(), CodecError> {
    if payload.len() != expected {
        Err(CodecError::LengthMismatch {
            declared: expected,
            actual: payload.len(),
        })
    } else {
        Ok(())
    }
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    context: &'static str,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8], context: &'static str) -> Self {
        Self {
            data,
            pos: 0,
            context,
        }
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn take(&mut self, needed: usize) -> Result<&'a [u8], CodecError> {
        if needed > self.remaining() {
            return Err(CodecError::Truncated {
                context: self.context,
                needed,
                available: self.remaining(),
            });
        }
        let end = self.pos + needed;
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, CodecError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, CodecError> {
        let bytes = self.array::<2>()?;
        Ok(u16::from_be_bytes(bytes))
    }

    fn u32(&mut self) -> Result<u32, CodecError> {
        let bytes = self.array::<4>()?;
        Ok(u32::from_be_bytes(bytes))
    }

    fn u64(&mut self) -> Result<u64, CodecError> {
        let bytes = self.array::<8>()?;
        Ok(u64::from_be_bytes(bytes))
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], CodecError> {
        let bytes = self.take(N)?;
        let mut out = [0u8; N];
        out.copy_from_slice(bytes);
        Ok(out)
    }

    fn rest(&mut self) -> &'a [u8] {
        let slice = &self.data[self.pos..];
        self.pos = self.data.len();
        slice
    }

    fn label(&mut self) -> Result<String, CodecError> {
        let len = usize::from(self.u8()?);
        if len > MAX_LABEL_LEN {
            return Err(CodecError::LabelTooLong { len });
        }
        let bytes = self.take(len)?;
        let label = std::str::from_utf8(bytes).map_err(|_| CodecError::InvalidLabelUtf8)?;
        Ok(label.to_owned())
    }

    fn text(&mut self) -> Result<String, CodecError> {
        let len = usize::from(self.u16()?);
        if len > MAX_TEXT_LEN {
            return Err(CodecError::TextTooLong { len });
        }
        let bytes = self.take(len)?;
        let text = std::str::from_utf8(bytes).map_err(|_| CodecError::InvalidTextUtf8)?;
        Ok(text.to_owned())
    }

    fn finish(self) -> Result<(), CodecError> {
        if self.remaining() == 0 {
            Ok(())
        } else {
            Err(CodecError::TrailingBytes {
                remaining: self.remaining(),
            })
        }
    }
}

/// Default accepted inner MTU helper for tests and servers.
pub const fn default_accepted_mtu() -> u16 {
    DEFAULT_INNER_MTU
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MAX_UDP_DATAGRAM;

    fn sample_hello(path_id: u8) -> PathHello {
        PathHello {
            path_id,
            if_index: 10,
            local_ip: [0u8; 16],
            mtu: DEFAULT_INNER_MTU,
            label: "Wi-Fi".to_owned(),
        }
    }

    fn sample_ack(path_id: u8) -> PathAck {
        PathAck {
            path_id,
            status: PathAckStatus::Accepted,
            observed_ip: [7u8; 16],
            observed_port: 51820,
            server_mtu: DEFAULT_INNER_MTU,
            server_time_us: 123_456,
        }
    }

    fn sample_bodies() -> Vec<Body> {
        vec![
            Body::Data(vec![0x45, 0, 0, 20, 1, 2, 3, 4]),
            Body::Ping(Ping {
                ping_id: 1,
                send_time_us: 2,
                path_seq: 3,
                rx_bytes: 4,
                rx_packets: 5,
                rx_lost: 6,
                queue_delay_us: 7,
            }),
            Body::Pong(Pong {
                ping_id: 11,
                echo_time_us: 12,
                recv_time_us: 13,
                send_time_us: 14,
                path_seq: 15,
                rx_bytes: 16,
                rx_packets: 17,
                rx_lost: 18,
                queue_delay_us: 19,
            }),
            Body::PathHello(sample_hello(2)),
            Body::PathAck(sample_ack(2)),
            Body::PathClose,
            Body::SessionClose(SessionClose {
                reason: SessionCloseReason::ServerShutdown,
                text: "maintenance".to_owned(),
            }),
            Body::Error(ErrorMessage {
                code: ErrorCode::RateLimited,
                text: "slow down".to_owned(),
            }),
            Body::PathChallenge(PathChallenge { token: [1; 8] }),
            Body::PathResponse(PathResponse { token: [2; 8] }),
        ]
    }

    #[test]
    fn roundtrip_all_inner_packet_types() {
        for (index, body) in sample_bodies().into_iter().enumerate() {
            let packet = InnerPacket {
                path_id: 2,
                flags: 0,
                timestamp_us: 1_000_000 + index as u64,
                body,
            };
            let encoded = packet.encode().expect("encode");
            let decoded = InnerPacket::decode(&encoded).expect("decode");
            assert_eq!(decoded, packet);
        }
    }

    #[test]
    fn wire_sizes_match_protocol_document() {
        assert_eq!(
            InnerPacket::new(0, 0, sample_bodies()[1].clone())
                .encode()
                .unwrap()
                .len(),
            INNER_HEADER_LEN + 56
        );
        assert_eq!(
            InnerPacket::new(0, 0, sample_bodies()[2].clone())
                .encode()
                .unwrap()
                .len(),
            INNER_HEADER_LEN + 72
        );
        assert_eq!(
            InnerPacket::new(2, 0, sample_bodies()[4].clone())
                .encode()
                .unwrap()
                .len(),
            INNER_HEADER_LEN + 30
        );
        assert_eq!(
            InnerPacket::new(0, 0, sample_bodies()[5].clone())
                .encode()
                .unwrap()
                .len(),
            INNER_HEADER_LEN
        );
        let hello = sample_bodies()[3].clone();
        assert_eq!(
            InnerPacket::new(2, 0, hello).encode().unwrap().len(),
            INNER_HEADER_LEN + 24 + 5
        );
        for body in &sample_bodies()[8..] {
            assert_eq!(
                InnerPacket::new(2, 0, body.clone()).encode().unwrap().len(),
                INNER_HEADER_LEN + 8
            );
        }
    }

    #[test]
    fn unknown_flags_are_preserved_by_codec() {
        let mut packet = InnerPacket::new(1, 42, Body::Ping(sample_ping()));
        packet.flags = 0xA5A5;
        let encoded = packet.encode().unwrap();
        let decoded = InnerPacket::decode(&encoded).unwrap();
        assert_eq!(decoded.flags, 0xA5A5);
        assert_eq!(decoded, packet);
    }

    fn sample_ping() -> Ping {
        Ping {
            ping_id: 9,
            send_time_us: 10,
            path_seq: 11,
            rx_bytes: 12,
            rx_packets: 13,
            rx_lost: 14,
            queue_delay_us: 15,
        }
    }

    #[test]
    fn reserved_fields_are_ignored_on_decode() {
        let ping = sample_ping();
        let mut payload = ping.encode_payload();
        payload[52..56].copy_from_slice(&[1, 2, 3, 4]);
        assert_eq!(Ping::decode_payload(&payload).unwrap(), ping);

        let mut close = SessionClose {
            reason: SessionCloseReason::Normal,
            text: "bye".to_owned(),
        }
        .encode_payload()
        .unwrap();
        close[1..4].copy_from_slice(&[9, 9, 9]);
        assert_eq!(
            SessionClose::decode_payload(&close).unwrap().reason,
            SessionCloseReason::Normal
        );

        let mut error = ErrorMessage {
            code: ErrorCode::AuthFailed,
            text: "no".to_owned(),
        }
        .encode_payload()
        .unwrap();
        error[2..4].copy_from_slice(&[7, 7]);
        assert_eq!(
            ErrorMessage::decode_payload(&error).unwrap().code,
            ErrorCode::AuthFailed
        );
    }

    #[test]
    fn roundtrip_handshake_payloads() {
        let init = InitPayload {
            timestamp_us: 1_700_000_000_000_000,
            client_nonce: [7u8; 16],
            proto_version: 1,
            capabilities: Capabilities::V1_CLIENT,
            client_label: "laptop-é".to_owned(),
        };
        let bytes = encode_handshake_init_payload(&init).unwrap();
        assert_eq!(decode_handshake_init_payload(&bytes).unwrap(), init);

        let response = ResponsePayload {
            session_id: 0x1122_3344_5566_7788,
            server_time_us: 1_700_000_000_100_000,
            accepted_mtu: DEFAULT_INNER_MTU,
            server_capabilities: Capabilities(Capabilities::IPV4 | Capabilities::IPV6),
            server_label: "server".to_owned(),
        };
        let bytes = encode_handshake_response_payload(&response).unwrap();
        assert_eq!(decode_handshake_response_payload(&bytes).unwrap(), response);
    }

    #[test]
    fn roundtrip_outer_frames() {
        let init = OuterFrame::HandshakeInit {
            key_id: [1, 2, 3, 4],
            noise_message: vec![9u8; 96],
        };
        let encoded = encode_outer_frame(&init).unwrap();
        assert_eq!(decode_outer_frame(&encoded).unwrap(), init);

        let resp = OuterFrame::HandshakeResp {
            key_id: [5, 6, 7, 8],
            noise_message: vec![3u8; 80],
        };
        let encoded = encode_outer_frame(&resp).unwrap();
        assert_eq!(decode_outer_frame(&encoded).unwrap(), resp);

        for (outer_type, ciphertext) in [
            (OuterType::Data, vec![0xAAu8; MIN_CIPHERTEXT_LEN]),
            (OuterType::Control, vec![0x55u8; 100]),
        ] {
            let frame = OuterFrame::Encrypted(EncryptedFrame {
                outer_type,
                session_id: 0xDEAD_BEEF_CAFE_BABE,
                seq: 42,
                ciphertext,
            });
            let encoded = encode_outer_frame(&frame).unwrap();
            assert_eq!(encoded[0..4], [b'M', b'L', 1, outer_type.as_u8()]);
            assert_eq!(decode_outer_frame(&encoded).unwrap(), frame);
        }
    }

    #[test]
    fn rejects_bad_prefix_and_truncation() {
        assert_eq!(
            decode_outer_frame(&[]),
            Err(CodecError::Truncated {
                context: "common prefix",
                needed: 2,
                available: 0
            })
        );
        assert!(matches!(
            decode_outer_frame(b"XX\x01\x01"),
            Err(CodecError::InvalidMagic([b'X', b'X']))
        ));
        assert!(matches!(
            decode_outer_frame(b"ML\x02\x01"),
            Err(CodecError::UnsupportedVersion(2))
        ));
        assert!(matches!(
            decode_outer_frame(b"ML\x01\x09"),
            Err(CodecError::InvalidOuterType(9))
        ));
        assert!(matches!(
            decode_outer_frame(b"ML\x01\x01\x00"),
            Err(CodecError::Truncated { .. })
        ));
        assert!(matches!(
            decode_outer_frame(b"ML\x01\x01\x00\x00\x00\x00"),
            Err(CodecError::EmptyPayload { .. })
        ));
        let mut short_ct = vec![b'M', b'L', 1, 4];
        short_ct.extend_from_slice(&[0u8; 16]);
        short_ct.extend_from_slice(&[0u8; MIN_CIPHERTEXT_LEN - 1]);
        assert!(matches!(
            decode_outer_frame(&short_ct),
            Err(CodecError::Truncated {
                context: "encrypted ciphertext",
                ..
            })
        ));
        let oversized = vec![0u8; MAX_UDP_DATAGRAM + 1];
        assert_eq!(
            decode_outer_frame(&oversized),
            Err(CodecError::DatagramTooLarge {
                len: MAX_UDP_DATAGRAM + 1
            })
        );
    }

    #[test]
    fn encode_rejects_oversized_datagram_and_empty_noise() {
        let frame = OuterFrame::HandshakeInit {
            key_id: [0; 4],
            noise_message: Vec::new(),
        };
        assert_eq!(
            encode_outer_frame(&frame),
            Err(CodecError::EmptyPayload {
                kind: "handshake Noise message"
            })
        );
        let frame = OuterFrame::Encrypted(EncryptedFrame {
            outer_type: OuterType::Data,
            session_id: 1,
            seq: 0,
            ciphertext: vec![0u8; MAX_UDP_DATAGRAM],
        });
        assert_eq!(
            encode_outer_frame(&frame),
            Err(CodecError::DatagramTooLarge {
                len: PREFIX_LEN + CLEAR_HEADER_LEN + MAX_UDP_DATAGRAM
            })
        );
        let frame = OuterFrame::Encrypted(EncryptedFrame {
            outer_type: OuterType::HandshakeInit,
            session_id: 1,
            seq: 0,
            ciphertext: vec![0u8; 40],
        });
        assert_eq!(
            encode_outer_frame(&frame),
            Err(CodecError::UnexpectedOuterType("encrypted frame"))
        );
    }

    #[test]
    fn rejects_inner_header_errors() {
        let valid = InnerPacket::new(0, 5, Body::Data(vec![0x45]))
            .encode()
            .unwrap();
        // Truncated header.
        assert!(matches!(
            InnerPacket::decode(&valid[..INNER_HEADER_LEN - 1]),
            Err(CodecError::Truncated {
                context: "inner header",
                ..
            })
        ));
        // Declared length mismatch (too high and trailing bytes).
        let mut changed = valid.clone();
        changed[12..14].copy_from_slice(&2u16.to_be_bytes());
        assert_eq!(
            InnerPacket::decode(&changed),
            Err(CodecError::LengthMismatch {
                declared: 2,
                actual: 1
            })
        );
        changed[12..14].copy_from_slice(&0u16.to_be_bytes());
        assert_eq!(
            InnerPacket::decode(&changed),
            Err(CodecError::LengthMismatch {
                declared: 0,
                actual: 1
            })
        );
        // Invalid path id.
        let mut bad_path = valid.clone();
        bad_path[1] = MAX_PATHS as u8;
        assert_eq!(
            InnerPacket::decode(&bad_path),
            Err(CodecError::InvalidPathId(8))
        );
        // Unknown inner types.
        let mut bad_type = valid.clone();
        bad_type[0] = 11;
        assert_eq!(
            InnerPacket::decode(&bad_type),
            Err(CodecError::InvalidInnerType(11))
        );
        let mut rekey = valid;
        rekey[0] = 8;
        assert_eq!(
            InnerPacket::decode(&rekey),
            Err(CodecError::ReservedInnerType(8))
        );
    }

    #[test]
    fn rejects_invalid_bodies() {
        // Empty DATA.
        assert_eq!(
            InnerPacket::new(0, 0, Body::Data(Vec::new())).encode(),
            Err(CodecError::EmptyData)
        );
        // PATH_CLOSE must have no payload even when the inner length header
        // declares the extra byte.
        let mut close = InnerPacket::new(0, 0, Body::PathClose).encode().unwrap();
        close.push(1);
        assert_eq!(
            InnerPacket::decode(&close),
            Err(CodecError::LengthMismatch {
                declared: 0,
                actual: 1
            })
        );
        close[12..14].copy_from_slice(&1u16.to_be_bytes());
        assert_eq!(
            InnerPacket::decode(&close),
            Err(CodecError::NonEmptyPayload {
                kind: "PATH_CLOSE",
                len: 1
            })
        );
        // Fixed body lengths.
        let ping = InnerPacket::new(0, 0, Body::Ping(sample_ping()))
            .encode()
            .unwrap();
        assert!(InnerPacket::decode(&ping[..INNER_HEADER_LEN + PING_PAYLOAD_LEN - 1]).is_err());
        let pong = InnerPacket::new(0, 0, sample_bodies()[2].clone())
            .encode()
            .unwrap();
        assert!(InnerPacket::decode(&pong[..INNER_HEADER_LEN + PONG_PAYLOAD_LEN - 1]).is_err());
        let ack = InnerPacket::new(2, 0, Body::PathAck(sample_ack(2)))
            .encode()
            .unwrap();
        assert!(InnerPacket::decode(&ack[..INNER_HEADER_LEN + PATH_ACK_PAYLOAD_LEN - 1]).is_err());
        for body in [sample_bodies()[8].clone(), sample_bodies()[9].clone()] {
            let encoded = InnerPacket::new(2, 0, body).encode().unwrap();
            assert_eq!(encoded.len(), INNER_HEADER_LEN + 8);
            assert!(InnerPacket::decode(&encoded[..INNER_HEADER_LEN + 7]).is_err());
        }
    }

    #[test]
    fn rejects_invalid_enum_and_path_values() {
        assert_eq!(
            PathAckStatus::from_u8(4),
            Err(CodecError::InvalidPathAckStatus(4))
        );
        assert_eq!(
            SessionCloseReason::from_u8(6),
            Err(CodecError::InvalidSessionCloseReason(6))
        );
        assert_eq!(ErrorCode::from_u16(0), Err(CodecError::InvalidErrorCode(0)));
        assert_eq!(
            ErrorCode::from_u16(10),
            Err(CodecError::InvalidErrorCode(10))
        );
        assert_eq!(
            InnerPacket::new(8, 0, Body::PathClose).encode(),
            Err(CodecError::InvalidPathId(8))
        );
        let mismatch = InnerPacket::new(1, 0, Body::PathHello(sample_hello(2)));
        assert_eq!(
            mismatch.encode(),
            Err(CodecError::PathIdMismatch { header: 1, body: 2 })
        );
        let mismatch_ack = InnerPacket::new(1, 0, Body::PathAck(sample_ack(2)));
        assert_eq!(
            mismatch_ack.encode(),
            Err(CodecError::PathIdMismatch { header: 1, body: 2 })
        );
        // Also reject mismatch when decoding raw body.
        let hello_bytes = sample_hello(2).encode_payload().unwrap();
        let body = Body::decode_payload(InnerType::PathHello, &hello_bytes).unwrap();
        assert!(matches!(body, Body::PathHello(ref h) if h.path_id == 2));
    }

    #[test]
    fn validates_labels_texts_and_mtu_limits() {
        let mut hello = sample_hello(0);
        hello.label = "é".repeat(32); // 64 bytes
        assert!(hello.encode_payload().is_ok());
        hello.label = "é".repeat(32) + "x";
        assert_eq!(
            hello.encode_payload(),
            Err(CodecError::LabelTooLong { len: 65 })
        );
        hello.label = "ok".to_owned();
        hello.mtu = MIN_INNER_MTU - 1;
        assert_eq!(
            hello.encode_payload(),
            Err(CodecError::InvalidMtu(MIN_INNER_MTU - 1))
        );
        hello.mtu = 1202;
        assert!(hello.encode_payload().is_ok());
        // Invalid UTF-8 label on decode.
        let mut raw = Vec::new();
        raw.extend_from_slice(&[0u8; 24]);
        raw[0] = 0;
        raw[21..23].copy_from_slice(&DEFAULT_INNER_MTU.to_be_bytes());
        raw[23] = 2;
        raw.extend_from_slice(&[0xFF, 0xFE]);
        assert_eq!(
            PathHello::decode_payload(&raw),
            Err(CodecError::InvalidLabelUtf8)
        );
        // Text bounds.
        let too_long = "a".repeat(MAX_TEXT_LEN + 1);
        assert_eq!(
            SessionClose {
                reason: SessionCloseReason::Normal,
                text: too_long.clone()
            }
            .encode_payload(),
            Err(CodecError::TextTooLong {
                len: MAX_TEXT_LEN + 1
            })
        );
        assert_eq!(
            ErrorMessage {
                code: ErrorCode::ProtocolError,
                text: too_long
            }
            .encode_payload(),
            Err(CodecError::TextTooLong {
                len: MAX_TEXT_LEN + 1
            })
        );
        // Invalid UTF-8 text on decode.
        let mut raw_error = Vec::new();
        raw_error.extend_from_slice(&1u16.to_be_bytes());
        raw_error.extend_from_slice(&[0u8; 2]);
        raw_error.extend_from_slice(&2u16.to_be_bytes());
        raw_error.extend_from_slice(&[0xFF, 0xFE]);
        assert_eq!(
            ErrorMessage::decode_payload(&raw_error),
            Err(CodecError::InvalidTextUtf8)
        );
        let mut raw_init = encode_handshake_init_payload(&InitPayload {
            timestamp_us: 0,
            client_nonce: [0; 16],
            proto_version: 1,
            capabilities: Capabilities::V1_CLIENT,
            client_label: String::new(),
        })
        .unwrap();
        raw_init.pop();
        raw_init.push(65); // label_len > 64
        assert_eq!(
            decode_handshake_init_payload(&raw_init),
            Err(CodecError::LabelTooLong { len: 65 })
        );
        raw_init.pop();
        raw_init.push(20);
        raw_init.extend_from_slice(&[b'a'; 10]);
        assert_eq!(
            decode_handshake_init_payload(&raw_init),
            Err(CodecError::Truncated {
                context: "HANDSHAKE_INIT payload",
                needed: 20,
                available: 10
            })
        );
    }

    #[test]
    fn response_payload_rejects_invalid_mtu_and_trailing_bytes() {
        let payload = ResponsePayload {
            session_id: 1,
            server_time_us: 2,
            accepted_mtu: DEFAULT_INNER_MTU,
            server_capabilities: Capabilities::V1_CLIENT,
            server_label: "srv".to_owned(),
        };
        let mut bytes = encode_handshake_response_payload(&payload).unwrap();
        bytes.push(0);
        assert_eq!(
            decode_handshake_response_payload(&bytes),
            Err(CodecError::TrailingBytes { remaining: 1 })
        );
        bytes.pop();
        bytes[16..18].copy_from_slice(&(MIN_INNER_MTU - 1).to_be_bytes());
        assert_eq!(
            decode_handshake_response_payload(&bytes),
            Err(CodecError::InvalidMtu(MIN_INNER_MTU - 1))
        );
        assert_eq!(
            encode_handshake_response_payload(&ResponsePayload {
                accepted_mtu: 0,
                ..payload.clone()
            }),
            Err(CodecError::InvalidMtu(0))
        );
    }
}
