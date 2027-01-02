//! Session transport encryption/decryption with strict replay protection.
//!
//! A [`TransportSession`] is derived from an authenticated Noise handshake.
//! Each direction uses a monotonic 64-bit sequence number that is also the
//! Noise transport nonce. Senders stop at `2^32` messages as required by v1;
//! receivers reject any sequence at or above that ceiling. A sequence number
//! is committed to the replay window only after AEAD authentication succeeds.

use snow::TransportState;
use zeroize::Zeroize;

use crate::codec::{
    Body, InnerPacket, MIN_CIPHERTEXT_LEN, OuterFrameRef, OuterType, decode_outer_frame_ref,
};
use crate::error::TransportError;
use crate::error::{InnerTypeName, OuterTypeName};
use crate::handshake::Established;
use crate::replay::{ReplayDecision, ReplayWindow};
use crate::{
    AEAD_TAG_LEN, CLEAR_HEADER_LEN, MAGIC, MAX_TRANSPORT_MESSAGES, MAX_UDP_DATAGRAM, PREFIX_LEN,
    PROTOCOL_VERSION,
};

const ENCRYPTED_HEADER_LEN: usize = PREFIX_LEN + CLEAR_HEADER_LEN;

/// Maximum plaintext accepted per encrypted datagram.
///
/// `MAX_UDP_DATAGRAM - common prefix - clear header - AEAD tag`.
pub const MAX_PLAINTEXT_LEN: usize =
    MAX_UDP_DATAGRAM - PREFIX_LEN - CLEAR_HEADER_LEN - AEAD_TAG_LEN;

/// Successfully authenticated and decoded inner packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenedPacket {
    /// Session ID from the clear header.
    pub session_id: u64,
    /// Sequence number from the clear header.
    pub seq: u64,
    /// Decrypted inner packet.
    pub packet: InnerPacket,
}

/// Per-session transport counters. Counters are monotonic and public.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TransportStats {
    /// Datagrams successfully encrypted and encoded.
    pub sent: usize,
    /// Datagrams successfully authenticated and decoded.
    pub received: usize,
    /// Malformed or unsupported outer/inner encodings.
    pub codec_errors: usize,
    /// Rejected authenticated-session mismatches.
    pub wrong_session: usize,
    /// Rejected unexpected outer frame types.
    pub wrong_outer_type: usize,
    /// Rejected sequence numbers inside the window that were already seen.
    pub replay_duplicates: usize,
    /// Rejected sequence numbers older than the replay window.
    pub replay_too_old: usize,
    /// Rejected sequence numbers at or above the 2^32 transport ceiling.
    pub sequence_out_of_range: usize,
    /// Failed AEAD authentications (forged/corrupted/tampered packets).
    pub aead_failures: usize,
    /// Valid outer type that disagrees with the authenticated inner type.
    pub type_mismatches: usize,
    /// Send attempts rejected because the 2^32 sequence ceiling was reached.
    pub send_exhausted: usize,
}

/// Established session transport state in one direction of a duplex peer.
pub struct TransportSession {
    session_id: u64,
    is_initiator: bool,
    state: TransportState,
    replay: ReplayWindow,
    send_seq: u64,
    stats: TransportStats,
    /// Reusable plaintext scratch buffers wiped on drop.
    send_scratch: Vec<u8>,
    recv_scratch: Vec<u8>,
}

impl Drop for TransportSession {
    fn drop(&mut self) {
        self.send_scratch.zeroize();
        self.recv_scratch.zeroize();
    }
}

impl std::fmt::Debug for TransportSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TransportSession")
            .field("session_id", &self.session_id)
            .field("is_initiator", &self.is_initiator)
            .field("send_seq", &self.send_seq)
            .field("replay", &self.replay)
            .field("stats", &self.stats)
            .finish_non_exhaustive()
    }
}

impl TransportSession {
    /// Derive transport state from a completed Noise handshake.
    pub fn from_established(established: Established) -> Self {
        let Established {
            session_id,
            transport,
            is_initiator,
            ..
        } = established;
        Self {
            session_id,
            is_initiator,
            state: transport,
            replay: ReplayWindow::new(),
            send_seq: 0,
            stats: TransportStats::default(),
            send_scratch: Vec::with_capacity(MAX_PLAINTEXT_LEN.min(2048)),
            recv_scratch: Vec::with_capacity(MAX_PLAINTEXT_LEN.min(2048)),
        }
    }

    /// Session ID bound to every encrypted frame in this session.
    pub const fn session_id(&self) -> u64 {
        self.session_id
    }

    /// Whether this endpoint was the Noise initiator (client).
    pub const fn is_initiator(&self) -> bool {
        self.is_initiator
    }

    /// Next outbound sequence number (also the next Noise send nonce).
    pub const fn send_seq(&self) -> u64 {
        self.send_seq
    }

    /// Next inbound Noise nonce after the last successful decryption.
    pub fn receiving_nonce(&self) -> u64 {
        self.state.receiving_nonce()
    }

    /// Statistics accumulated so far.
    pub const fn stats(&self) -> &TransportStats {
        &self.stats
    }

    /// Current replay window state.
    pub const fn replay_window(&self) -> &ReplayWindow {
        &self.replay
    }

    /// Encode, authenticate and encrypt one inner packet.
    ///
    /// On any error the sequence number and Noise sending nonce are unchanged
    /// (except for an internal state inconsistency that cannot occur in normal
    /// operation, which is reported as [`TransportError::NonceDesync`]).
    pub fn send(&mut self, packet: &InnerPacket) -> Result<Vec<u8>, TransportError> {
        if self.send_seq >= MAX_TRANSPORT_MESSAGES {
            self.stats.send_exhausted += 1;
            return Err(TransportError::SessionExhausted);
        }
        if self.state.sending_nonce() != self.send_seq {
            return Err(TransportError::NonceDesync {
                expected: self.send_seq,
                actual: self.state.sending_nonce(),
            });
        }
        if let Err(err) = packet.encode_into(&mut self.send_scratch) {
            self.stats.codec_errors += 1;
            return Err(err.into());
        }
        let plaintext_len = self.send_scratch.len();
        if plaintext_len > MAX_PLAINTEXT_LEN {
            return Err(TransportError::DatagramTooLarge {
                len: ENCRYPTED_HEADER_LEN + plaintext_len + AEAD_TAG_LEN,
            });
        }
        let outer_type = match &packet.body {
            Body::Data(_) => OuterType::Data,
            _ => OuterType::Control,
        };
        let total_len = ENCRYPTED_HEADER_LEN + plaintext_len + AEAD_TAG_LEN;
        let mut datagram = vec![0u8; total_len];
        datagram[0..2].copy_from_slice(&MAGIC);
        datagram[2] = PROTOCOL_VERSION;
        datagram[3] = outer_type.as_u8();
        datagram[4..12].copy_from_slice(&self.session_id.to_be_bytes());
        datagram[12..20].copy_from_slice(&self.send_seq.to_be_bytes());
        let written = match self
            .state
            .write_message(&self.send_scratch, &mut datagram[ENCRYPTED_HEADER_LEN..])
        {
            Ok(written) => written,
            Err(err) => {
                return Err(TransportError::Noise(err.to_string()));
            }
        };
        datagram.truncate(ENCRYPTED_HEADER_LEN + written);
        if self.state.sending_nonce() != self.send_seq + 1 {
            return Err(TransportError::NonceDesync {
                expected: self.send_seq + 1,
                actual: self.state.sending_nonce(),
            });
        }
        self.send_seq += 1;
        self.stats.sent += 1;
        Ok(datagram)
    }

    /// Authenticate another copy of a DATA datagram that was already received.
    ///
    /// Returns the payload length. The replay window and statistics do not
    /// change; the caller must ensure that a copy is not counted twice.
    pub fn authenticate_copy(&mut self, datagram: &[u8]) -> Option<usize> {
        let Ok(OuterFrameRef::Encrypted {
            outer_type,
            session_id,
            seq,
            ciphertext,
        }) = decode_outer_frame_ref(datagram)
        else {
            return None;
        };
        if session_id != self.session_id
            || outer_type != OuterType::Data
            || seq >= MAX_TRANSPORT_MESSAGES
            || ciphertext.len() < MIN_CIPHERTEXT_LEN
            || self.replay.check(seq) != ReplayDecision::Duplicate
        {
            return None;
        }
        self.recv_scratch.resize(ciphertext.len() - AEAD_TAG_LEN, 0);
        self.state.set_receiving_nonce(seq);
        let len = self
            .state
            .read_message(ciphertext, &mut self.recv_scratch)
            .ok()?;
        match InnerPacket::decode(&self.recv_scratch[..len]).ok()?.body {
            Body::Data(data) => Some(data.len()),
            _ => None,
        }
    }

    /// Decode, check replay, authenticate, decrypt and decode one datagram.
    ///
    /// The sequence number is committed to the replay window only after AEAD
    /// verification. A rejected datagram never advances the replay window.
    pub fn receive(&mut self, datagram: &[u8]) -> Result<OpenedPacket, TransportError> {
        let frame = match decode_outer_frame_ref(datagram) {
            Ok(frame) => frame,
            Err(err) => {
                self.stats.codec_errors += 1;
                return Err(err.into());
            }
        };
        let (outer_type, session_id, seq, ciphertext) = match frame {
            OuterFrameRef::Encrypted {
                outer_type,
                session_id,
                seq,
                ciphertext,
            } => (outer_type, session_id, seq, ciphertext),
            OuterFrameRef::HandshakeInit => {
                self.stats.wrong_outer_type += 1;
                return Err(TransportError::WrongOuterType(OuterTypeName(
                    OuterType::HandshakeInit.name(),
                )));
            }
            OuterFrameRef::HandshakeResp => {
                self.stats.wrong_outer_type += 1;
                return Err(TransportError::WrongOuterType(OuterTypeName(
                    OuterType::HandshakeResp.name(),
                )));
            }
        };
        if session_id != self.session_id {
            self.stats.wrong_session += 1;
            return Err(TransportError::WrongSession {
                expected: self.session_id,
                actual: session_id,
            });
        }
        if seq >= MAX_TRANSPORT_MESSAGES {
            self.stats.sequence_out_of_range += 1;
            return Err(TransportError::SequenceOutOfRange(seq));
        }
        match self.replay.check(seq) {
            ReplayDecision::Accept => {}
            ReplayDecision::Duplicate => {
                self.stats.replay_duplicates += 1;
                return Err(TransportError::ReplayDuplicate(seq));
            }
            ReplayDecision::TooOld => {
                self.stats.replay_too_old += 1;
                return Err(TransportError::ReplayTooOld(seq));
            }
        }
        if ciphertext.len() < MIN_CIPHERTEXT_LEN {
            self.stats.codec_errors += 1;
            return Err(TransportError::Codec(crate::CodecError::Truncated {
                context: "encrypted ciphertext",
                needed: MIN_CIPHERTEXT_LEN,
                available: ciphertext.len(),
            }));
        }
        self.recv_scratch.resize(ciphertext.len() - AEAD_TAG_LEN, 0);
        self.state.set_receiving_nonce(seq);
        let payload_len = match self.state.read_message(ciphertext, &mut self.recv_scratch) {
            Ok(len) => len,
            Err(_) => {
                self.stats.aead_failures += 1;
                return Err(TransportError::AeadFailure);
            }
        };
        if self.state.receiving_nonce() != seq + 1 {
            return Err(TransportError::NonceDesync {
                expected: seq + 1,
                actual: self.state.receiving_nonce(),
            });
        }
        // The frame is authentic now; burn the sequence even if the inner
        // plaintext violates protocol invariants.
        if !self.replay.commit(seq) {
            return Err(TransportError::ReplayDuplicate(seq));
        }
        let packet = match InnerPacket::decode(&self.recv_scratch[..payload_len]) {
            Ok(packet) => packet,
            Err(err) => {
                self.stats.codec_errors += 1;
                return Err(err.into());
            }
        };
        let expected_outer = if matches!(packet.body, Body::Data(_)) {
            OuterType::Data
        } else {
            OuterType::Control
        };
        if outer_type != expected_outer {
            self.stats.type_mismatches += 1;
            return Err(TransportError::TypeMismatch {
                outer: outer_type.name(),
                inner: InnerTypeName(packet.body.inner_type().name()),
            });
        }
        self.stats.received += 1;
        Ok(OpenedPacket {
            session_id: self.session_id,
            seq,
            packet,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{
        Capabilities, EncryptedFrame, InitPayload, OuterFrame, Ping, ResponsePayload,
        decode_outer_frame, encode_outer_frame,
    };
    use crate::handshake::{
        InitiatorConfig, Psk, ResponderConfig, accept_handshake, generate_static_keypair,
        start_handshake,
    };
    use crate::{DEFAULT_INNER_MTU, PROTOCOL_VERSION_U16, SessionClose, SessionCloseReason};

    const NOW: u64 = 1_800_000_000_000_000;
    const SESSION_ID: u64 = 0x0102_0304_0506_0708;

    fn established_pair() -> (TransportSession, TransportSession) {
        let client = generate_static_keypair().unwrap();
        let server = generate_static_keypair().unwrap();
        let psk = Psk::from_bytes([0x3Cu8; 32]);
        let initiator_config = InitiatorConfig::new(&client, server.public, psk.clone());
        let responder_config = ResponderConfig::new(&server, vec![client.public], psk);
        let payload = InitPayload {
            timestamp_us: NOW,
            client_nonce: [0x44u8; 16],
            proto_version: PROTOCOL_VERSION_U16,
            capabilities: Capabilities::V1_CLIENT,
            client_label: "transport-test-client".to_owned(),
        };
        let (hello, initiator) = start_handshake(&initiator_config, &payload).unwrap();
        let responder = accept_handshake(&responder_config, &hello.frame, NOW).unwrap();
        let (response, server_established) = responder
            .respond(ResponsePayload {
                session_id: SESSION_ID,
                server_time_us: NOW,
                accepted_mtu: DEFAULT_INNER_MTU,
                server_capabilities: Capabilities(Capabilities::IPV4 | Capabilities::IPV6),
                server_label: "transport-test-server".to_owned(),
            })
            .unwrap();
        let client_established = initiator.finish(&response.frame, NOW).unwrap();
        (
            TransportSession::from_established(client_established),
            TransportSession::from_established(server_established),
        )
    }

    fn data_packet(path_id: u8, byte: u8) -> InnerPacket {
        InnerPacket::new(path_id, NOW, Body::Data(vec![byte; 64]))
    }

    #[test]
    fn metadata_is_preserved_from_handshake() {
        let (client, server) = established_pair();
        assert_eq!(client.session_id(), SESSION_ID);
        assert!(client.is_initiator());
        assert!(!server.is_initiator());
        assert_eq!(client.send_seq(), 0);
        assert_eq!(client.receiving_nonce(), 0);
        assert!(client.stats().sent == 0 && server.stats().received == 0);
    }

    #[test]
    fn path_validation_datagrams_have_fixed_sizes() {
        use crate::{PathChallenge, PathResponse};
        let (mut client, mut server) = established_pair();
        let token = [42; 8];
        let challenge = InnerPacket::new(1, NOW, Body::PathChallenge(PathChallenge { token }));
        let response = InnerPacket::new(1, NOW, Body::PathResponse(PathResponse { token }));
        let wire = server.send(&challenge).unwrap();
        assert_eq!(wire.len(), 58);
        assert_eq!(client.receive(&wire).unwrap().packet, challenge);
        let wire = client.send(&response).unwrap();
        assert_eq!(wire.len(), 58);
        assert_eq!(server.receive(&wire).unwrap().packet, response);
        assert!(!format!("{response:?}").contains("42, 42"));
    }

    #[test]
    fn round_trips_in_both_directions_with_incrementing_sequences() {
        let (mut client, mut server) = established_pair();
        for seq in 0..5u64 {
            let packet = data_packet((seq % 8) as u8, seq as u8);
            let datagram = client.send(&packet).unwrap();
            assert!(datagram.len() <= MAX_UDP_DATAGRAM);
            let opened = server.receive(&datagram).unwrap();
            assert_eq!(opened.session_id, SESSION_ID);
            assert_eq!(opened.seq, seq);
            assert_eq!(opened.packet, packet);
            assert_eq!(client.send_seq(), seq + 1);
            assert_eq!(server.receiving_nonce(), seq + 1);
        }
        // Reverse direction has an independent sequence space starting at 0.
        let close = InnerPacket::new(
            0,
            NOW,
            Body::SessionClose(SessionClose {
                reason: SessionCloseReason::Normal,
                text: "bye".to_owned(),
            }),
        );
        let datagram = server.send(&close).unwrap();
        let opened = client.receive(&datagram).unwrap();
        assert_eq!(opened.seq, 0);
        assert_eq!(opened.packet, close);
        assert_eq!(client.stats().sent, 5);
        assert_eq!(client.stats().received, 1);
        assert_eq!(server.stats().received, 5);
        assert_eq!(server.stats().sent, 1);
    }

    #[test]
    fn identical_packets_get_distinct_sequences_and_ciphertexts() {
        let (mut client, mut server) = established_pair();
        let packet = data_packet(0, 0xAB);
        let first = client.send(&packet).unwrap();
        let second = client.send(&packet).unwrap();
        assert_ne!(first, second);
        let first_frame = decode_outer_frame(&first).unwrap();
        let second_frame = decode_outer_frame(&second).unwrap();
        match (first_frame, second_frame) {
            (OuterFrame::Encrypted(a), OuterFrame::Encrypted(b)) => {
                assert_eq!((a.seq, a.outer_type), (0, OuterType::Data));
                assert_eq!((b.seq, b.outer_type), (1, OuterType::Data));
                assert_ne!(a.ciphertext, b.ciphertext);
            }
            _ => panic!("expected encrypted frames"),
        }
        assert_eq!(server.receive(&first).unwrap().seq, 0);
        assert_eq!(server.receive(&second).unwrap().seq, 1);
    }

    #[test]
    fn control_packets_use_control_outer_type() {
        let (mut client, mut server) = established_pair();
        let packet = InnerPacket::new(
            1,
            NOW,
            Body::Ping(Ping {
                ping_id: 77,
                send_time_us: NOW,
                path_seq: 1,
                rx_bytes: 0,
                rx_packets: 0,
                rx_lost: 0,
                queue_delay_us: 0,
            }),
        );
        let datagram = client.send(&packet).unwrap();
        match decode_outer_frame(&datagram).unwrap() {
            OuterFrame::Encrypted(frame) => assert_eq!(frame.outer_type, OuterType::Control),
            _ => panic!("expected encrypted frame"),
        }
        assert_eq!(server.receive(&datagram).unwrap().packet, packet);
    }

    #[test]
    fn tampered_tag_fails_aead_without_committing_sequence() {
        let (mut client, mut server) = established_pair();
        let datagram = client.send(&data_packet(0, 1)).unwrap();
        let mut tampered = datagram.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0x01;
        assert_eq!(
            server.receive(&tampered).unwrap_err(),
            TransportError::AeadFailure
        );
        assert!(server.replay_window().is_empty());
        assert_eq!(server.stats().aead_failures, 1);
        assert_eq!(server.stats().received, 0);
        // The original authentic datagram still decrypts and commits seq 0.
        let opened = server.receive(&datagram).unwrap();
        assert_eq!(opened.seq, 0);
        assert_eq!(server.replay_window().max_seq(), Some(0));
        // Replaying it is now rejected.
        assert_eq!(
            server.receive(&datagram).unwrap_err(),
            TransportError::ReplayDuplicate(0)
        );
        assert_eq!(server.stats().replay_duplicates, 1);
    }

    #[test]
    fn tampered_ciphertext_body_fails_aead_and_keeps_nonce_path_usable() {
        let (mut client, mut server) = established_pair();
        let first = client.send(&data_packet(0, 1)).unwrap();
        let second = client.send(&data_packet(0, 2)).unwrap();
        let mut corrupted = first.clone();
        // Flip a byte in the ciphertext portion (after prefix 4 + clear 16).
        corrupted[20] ^= 0x80;
        assert_eq!(
            server.receive(&corrupted).unwrap_err(),
            TransportError::AeadFailure
        );
        assert!(server.replay_window().is_empty());
        // Higher sequence still works after a failed lower sequence.
        assert_eq!(server.receive(&second).unwrap().seq, 1);
        assert_eq!(server.receive(&first).unwrap().seq, 0);
    }

    #[test]
    fn out_of_order_and_replays_are_handled_by_window() {
        let (mut client, mut server) = established_pair();
        let d0 = client.send(&data_packet(0, 0)).unwrap();
        let d1 = client.send(&data_packet(0, 1)).unwrap();
        let d2 = client.send(&data_packet(0, 2)).unwrap();
        assert_eq!(server.receive(&d2).unwrap().seq, 2);
        assert_eq!(server.receive(&d0).unwrap().seq, 0);
        assert_eq!(server.receive(&d1).unwrap().seq, 1);
        assert_eq!(
            server.receive(&d2).unwrap_err(),
            TransportError::ReplayDuplicate(2)
        );
    }

    #[test]
    fn too_old_sequence_is_rejected_without_decrypting() {
        let (mut client, mut server) = established_pair();
        let old = client.send(&data_packet(0, 0)).unwrap();
        let width = crate::REPLAY_WINDOW_BITS as u64;
        for _ in 1..=width {
            let _ = client.send(&data_packet(0, 0)).unwrap();
        }
        let newest = client.send(&data_packet(0, 9)).unwrap();
        assert_eq!(server.receive(&newest).unwrap().seq, width + 1);
        assert_eq!(
            server.receive(&old).unwrap_err(),
            TransportError::ReplayTooOld(0)
        );
        assert_eq!(server.stats().replay_too_old, 1);
    }

    #[test]
    fn wrong_session_is_rejected_before_aead() {
        let (mut client, mut server) = established_pair();
        let datagram = client.send(&data_packet(0, 0)).unwrap();
        let mut frame = match decode_outer_frame(&datagram).unwrap() {
            OuterFrame::Encrypted(frame) => frame,
            _ => panic!("expected encrypted frame"),
        };
        frame.session_id = SESSION_ID + 1;
        let wrong = encode_outer_frame(&OuterFrame::Encrypted(frame)).unwrap();
        assert_eq!(
            server.receive(&wrong).unwrap_err(),
            TransportError::WrongSession {
                expected: SESSION_ID,
                actual: SESSION_ID + 1
            }
        );
        assert!(server.replay_window().is_empty());
        assert_eq!(server.stats().aead_failures, 0);
        assert_eq!(server.stats().wrong_session, 1);
        assert_eq!(server.receive(&datagram).unwrap().seq, 0);
    }

    #[test]
    fn wrong_outer_type_including_handshake_frames_is_rejected() {
        let (mut client, mut server) = established_pair();
        let (hello, _) = start_handshake(
            &InitiatorConfig::new(
                &generate_static_keypair().unwrap(),
                generate_static_keypair().unwrap().public,
                Psk::from_bytes([1u8; 32]),
            ),
            &InitPayload {
                timestamp_us: NOW,
                client_nonce: [0u8; 16],
                proto_version: PROTOCOL_VERSION_U16,
                capabilities: Capabilities::V1_CLIENT,
                client_label: String::new(),
            },
        )
        .unwrap();
        assert_eq!(
            server
                .receive(&encode_outer_frame(&hello.frame).unwrap())
                .unwrap_err(),
            TransportError::WrongOuterType(OuterTypeName("HANDSHAKE_INIT"))
        );
        assert_eq!(server.stats().wrong_outer_type, 1);

        // Valid control packet re-labelled as DATA authenticates but is rejected
        // for outer/inner type mismatch; sequence is burned.
        let control = client
            .send(&InnerPacket::new(
                0,
                NOW,
                Body::Ping(Ping {
                    ping_id: 0,
                    send_time_us: NOW,
                    path_seq: 0,
                    rx_bytes: 0,
                    rx_packets: 0,
                    rx_lost: 0,
                    queue_delay_us: 0,
                }),
            ))
            .unwrap();
        let mut frame = match decode_outer_frame(&control).unwrap() {
            OuterFrame::Encrypted(frame) => frame,
            _ => panic!(),
        };
        assert_eq!(frame.outer_type, OuterType::Control);
        frame.outer_type = OuterType::Data;
        let relabelled = encode_outer_frame(&OuterFrame::Encrypted(frame)).unwrap();
        assert_eq!(
            server.receive(&relabelled).unwrap_err(),
            TransportError::TypeMismatch {
                outer: "DATA",
                inner: InnerTypeName("PING")
            }
        );
        assert_eq!(server.replay_window().max_seq(), Some(0));
        assert_eq!(
            server.receive(&control).unwrap_err(),
            TransportError::ReplayDuplicate(0)
        );
        assert_eq!(
            server.receive(&[]).unwrap_err(),
            TransportError::Codec(crate::CodecError::Truncated {
                context: "common prefix",
                needed: 2,
                available: 0
            })
        );
        assert_eq!(server.stats().type_mismatches, 1);
    }

    #[test]
    fn sequence_ceiling_is_enforced_on_receive_and_send() {
        let (mut client, mut server) = established_pair();
        let normal = client.send(&data_packet(0, 0)).unwrap();
        let frame = match decode_outer_frame(&normal).unwrap() {
            OuterFrame::Encrypted(frame) => frame,
            _ => panic!(),
        };
        let too_big = OuterFrame::Encrypted(EncryptedFrame {
            seq: MAX_TRANSPORT_MESSAGES,
            ciphertext: frame.ciphertext.clone(),
            ..frame
        });
        let datagram = encode_outer_frame(&too_big).unwrap();
        assert_eq!(
            server.receive(&datagram).unwrap_err(),
            TransportError::SequenceOutOfRange(MAX_TRANSPORT_MESSAGES)
        );
        assert!(server.replay_window().is_empty());
        assert_eq!(server.stats().sequence_out_of_range, 1);

        // Locally force the sender sequence marker to verify the guard does
        // not touch cipher state or produce output.
        let mut session = established_pair().0;
        session.send_seq = MAX_TRANSPORT_MESSAGES;
        assert_eq!(
            session.send(&data_packet(0, 0)).unwrap_err(),
            TransportError::SessionExhausted
        );
        assert_eq!(session.send_seq, MAX_TRANSPORT_MESSAGES);
        assert_eq!(session.stats().sent, 0);
        assert_eq!(session.stats().send_exhausted, 1);
    }

    #[test]
    fn oversized_inner_packet_is_rejected_without_consuming_sequence() {
        let (mut client, mut server) = established_pair();
        let oversized = InnerPacket::new(0, NOW, Body::Data(vec![0u8; MAX_PLAINTEXT_LEN]));
        let err = client.send(&oversized).unwrap_err();
        assert!(matches!(err, TransportError::DatagramTooLarge { .. }));
        assert_eq!(client.send_seq(), 0);
        assert_eq!(client.stats().sent, 0);
        // A normal packet still gets sequence 0 and decrypts.
        let datagram = client.send(&data_packet(0, 3)).unwrap();
        assert_eq!(server.receive(&datagram).unwrap().seq, 0);
    }

    #[test]
    fn malformed_inner_packet_after_valid_aead_burns_sequence() {
        let (mut client, mut server) = established_pair();
        // Encrypt a structurally invalid inner header with the real Noise
        // state (all-zero inner type DATA, zero-length payload).
        let mut ciphertext = vec![0u8; 14 + AEAD_TAG_LEN];
        let written = client
            .state
            .write_message(&[0u8; 14], &mut ciphertext)
            .unwrap();
        ciphertext.truncate(written);
        let frame = OuterFrame::Encrypted(EncryptedFrame {
            outer_type: OuterType::Data,
            session_id: SESSION_ID,
            seq: 0,
            ciphertext,
        });
        let datagram = encode_outer_frame(&frame).unwrap();
        assert_eq!(
            server.receive(&datagram).unwrap_err(),
            TransportError::Codec(crate::CodecError::EmptyData)
        );
        assert_eq!(server.replay_window().max_seq(), Some(0));
        assert_eq!(server.stats().codec_errors, 1);
        assert_eq!(
            server.receive(&datagram).unwrap_err(),
            TransportError::ReplayDuplicate(0)
        );
    }

    #[test]
    fn truncated_datagrams_never_commit_sequence() {
        let (mut client, mut server) = established_pair();
        let datagram = client.send(&data_packet(0, 1)).unwrap();
        for cut in 0..datagram.len() {
            let err = server.receive(&datagram[..cut]).unwrap_err();
            assert!(matches!(
                err,
                TransportError::Codec(_) | TransportError::AeadFailure
            ));
            assert!(server.replay_window().is_empty());
        }
        assert_eq!(server.receive(&datagram).unwrap().seq, 0);
    }
}
