//! Property-based tests for the protocol core (TEST_STRATEGY.md §5).
//!
//! Properties use a bounded, deterministic default configuration (fixed RNG
//! seed, bounded input sizes and case count) so the full verification suite
//! stays reproducible and fast on modest hardware. `PROPTEST_CASES` and
//! `PROPTEST_RNG_SEED` environment variables can override the defaults for
//! longer runs.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use multilink_proto::codec::MIN_CIPHERTEXT_LEN;
use multilink_proto::handshake::{accept_handshake, start_handshake};
use multilink_proto::reorder::MAX_TRACKED_CONTROL_SEQS;
use multilink_proto::{
    Body, Capabilities, DEFAULT_INNER_MTU, EncryptedFrame, ErrorCode, ErrorMessage, HealthState,
    InitPayload, InitiatorConfig, InnerPacket, InnerType, MIN_INNER_MTU, OuterFrame, OuterType,
    PROTOCOL_VERSION_U16, PathAck, PathAckStatus, PathChallenge, PathConfig, PathHello,
    PathResponse, PathScheduler, Ping, Pong, Psk, ReorderBuffer, ReorderConfig, ReorderStep,
    ReplayDecision, ReplayWindow, ResponderConfig, ResponsePayload, ScheduleOutcome,
    SchedulerConfig, SchedulingPolicy, SessionClose, SessionCloseReason, TransportSession,
    decode_handshake_init_payload, decode_handshake_response_payload, decode_outer_frame,
    encode_handshake_init_payload, encode_handshake_response_payload, encode_outer_frame,
    generate_static_keypair,
};
use proptest::collection::vec as prop_vec;
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

const DEFAULT_SEED: u64 = 0x4D75_6C74_694C_696E;
const DEFAULT_CASES: u32 = 64;
const NOW: u64 = 1_800_000_000_000_000;
const SESSION_ID: u64 = 0x0102_0304_0506_0708;

fn test_config() -> ProptestConfig {
    let mut cfg = ProptestConfig::default();
    if matches!(cfg.rng_seed, RngSeed::Random) {
        cfg.rng_seed = RngSeed::Fixed(DEFAULT_SEED);
    }
    if std::env::var_os("PROPTEST_CASES").is_none() {
        cfg.cases = DEFAULT_CASES;
    }
    // Keep test runs from writing regression files into the working tree;
    // failures still print the seed and minimal failing input.
    cfg.failure_persistence = None;
    cfg
}

fn label_strategy() -> impl Strategy<Value = String> {
    // Any Rust char is at most 4 UTF-8 bytes, so 16 chars is at most 64 bytes.
    prop_vec(any::<char>(), 0..=16).prop_map(|chars| chars.into_iter().collect())
}

fn text_strategy() -> impl Strategy<Value = String> {
    // 64 chars is at most 256 UTF-8 bytes.
    prop_vec(any::<char>(), 0..=64).prop_map(|chars| chars.into_iter().collect())
}

fn valid_mtu_strategy() -> impl Strategy<Value = u16> {
    MIN_INNER_MTU..=u16::MAX
}

fn session_close_reason_strategy() -> impl Strategy<Value = SessionCloseReason> {
    prop_oneof![
        Just(SessionCloseReason::Normal),
        Just(SessionCloseReason::IdleTimeout),
        Just(SessionCloseReason::AuthFailure),
        Just(SessionCloseReason::ProtocolError),
        Just(SessionCloseReason::ServerShutdown),
        Just(SessionCloseReason::ClientShutdown),
    ]
}

fn error_code_strategy() -> impl Strategy<Value = ErrorCode> {
    prop_oneof![
        Just(ErrorCode::AuthFailed),
        Just(ErrorCode::Replay),
        Just(ErrorCode::UnknownSession),
        Just(ErrorCode::PathLimit),
        Just(ErrorCode::MtuTooLarge),
        Just(ErrorCode::RateLimited),
        Just(ErrorCode::ProtocolError),
        Just(ErrorCode::ServerBusy),
        Just(ErrorCode::SessionExpired),
    ]
}

fn ping_strategy() -> impl Strategy<Value = Ping> {
    (
        any::<u64>(),
        any::<u64>(),
        any::<u64>(),
        any::<u64>(),
        any::<u64>(),
        any::<u64>(),
        any::<u32>(),
    )
        .prop_map(
            |(ping_id, send_time_us, path_seq, rx_bytes, rx_packets, rx_lost, queue_delay_us)| {
                Ping {
                    ping_id,
                    send_time_us,
                    path_seq,
                    rx_bytes,
                    rx_packets,
                    rx_lost,
                    queue_delay_us,
                }
            },
        )
}

fn pong_strategy() -> impl Strategy<Value = Pong> {
    (
        any::<u64>(),
        any::<u64>(),
        any::<u64>(),
        any::<u64>(),
        any::<u64>(),
        any::<u64>(),
        any::<u64>(),
        any::<u64>(),
        any::<u32>(),
    )
        .prop_map(
            |(
                ping_id,
                echo_time_us,
                recv_time_us,
                send_time_us,
                path_seq,
                rx_bytes,
                rx_packets,
                rx_lost,
                queue_delay_us,
            )| Pong {
                ping_id,
                echo_time_us,
                recv_time_us,
                send_time_us,
                path_seq,
                rx_bytes,
                rx_packets,
                rx_lost,
                queue_delay_us,
            },
        )
}

fn path_hello_strategy(path_id: u8) -> impl Strategy<Value = PathHello> {
    (
        any::<u32>(),
        any::<[u8; 16]>(),
        valid_mtu_strategy(),
        label_strategy(),
    )
        .prop_map(move |(if_index, local_ip, mtu, label)| PathHello {
            path_id,
            if_index,
            local_ip,
            mtu,
            label,
        })
}

fn path_ack_strategy(path_id: u8) -> impl Strategy<Value = PathAck> {
    (
        prop_oneof![
            Just(PathAckStatus::Accepted),
            Just(PathAckStatus::PathLimit),
            Just(PathAckStatus::Mtu),
            Just(PathAckStatus::Duplicate),
        ],
        any::<[u8; 16]>(),
        any::<u16>(),
        valid_mtu_strategy(),
        any::<u64>(),
    )
        .prop_map(
            move |(status, observed_ip, observed_port, server_mtu, server_time_us)| PathAck {
                path_id,
                status,
                observed_ip,
                observed_port,
                server_mtu,
                server_time_us,
            },
        )
}

fn body_strategy_for_path(path_id: u8) -> impl Strategy<Value = Body> {
    prop_oneof![
        prop_vec(any::<u8>(), 1..=64).prop_map(Body::Data),
        ping_strategy().prop_map(Body::Ping),
        pong_strategy().prop_map(Body::Pong),
        path_hello_strategy(path_id).prop_map(Body::PathHello),
        path_ack_strategy(path_id).prop_map(Body::PathAck),
        any::<[u8; 8]>().prop_map(|token| Body::PathChallenge(PathChallenge { token })),
        any::<[u8; 8]>().prop_map(|token| Body::PathResponse(PathResponse { token })),
        Just(Body::PathClose),
        (session_close_reason_strategy(), text_strategy())
            .prop_map(|(reason, text)| Body::SessionClose(SessionClose { reason, text })),
        (error_code_strategy(), text_strategy())
            .prop_map(|(code, text)| Body::Error(ErrorMessage { code, text })),
    ]
}

fn inner_packet_strategy() -> impl Strategy<Value = InnerPacket> {
    (0u8..8, any::<u16>(), any::<u64>()).prop_flat_map(|(path_id, flags, timestamp_us)| {
        body_strategy_for_path(path_id).prop_map(move |body| InnerPacket {
            path_id,
            flags,
            timestamp_us,
            body,
        })
    })
}

fn outer_frame_strategy() -> impl Strategy<Value = OuterFrame> {
    prop_oneof![
        (any::<[u8; 4]>(), prop_vec(any::<u8>(), 1..=256)).prop_map(|(key_id, noise_message)| {
            OuterFrame::HandshakeInit {
                key_id,
                noise_message,
            }
        }),
        (any::<[u8; 4]>(), prop_vec(any::<u8>(), 1..=256)).prop_map(|(key_id, noise_message)| {
            OuterFrame::HandshakeResp {
                key_id,
                noise_message,
            }
        }),
        (
            prop_oneof![Just(OuterType::Control), Just(OuterType::Data)],
            any::<u64>(),
            any::<u64>(),
            prop_vec(any::<u8>(), MIN_CIPHERTEXT_LEN..=256),
        )
            .prop_map(|(outer_type, session_id, seq, ciphertext)| {
                OuterFrame::Encrypted(EncryptedFrame {
                    outer_type,
                    session_id,
                    seq,
                    ciphertext,
                })
            }),
    ]
}

fn init_payload_strategy() -> impl Strategy<Value = InitPayload> {
    (
        any::<u64>(),
        any::<[u8; 16]>(),
        any::<u16>(),
        any::<u32>(),
        label_strategy(),
    )
        .prop_map(
            |(timestamp_us, client_nonce, proto_version, capabilities, client_label)| InitPayload {
                timestamp_us,
                client_nonce,
                proto_version,
                capabilities: Capabilities(capabilities),
                client_label,
            },
        )
}

fn response_payload_strategy() -> impl Strategy<Value = ResponsePayload> {
    (
        any::<u64>(),
        any::<u64>(),
        valid_mtu_strategy(),
        any::<u32>(),
        label_strategy(),
    )
        .prop_map(
            |(session_id, server_time_us, accepted_mtu, server_capabilities, server_label)| {
                ResponsePayload {
                    session_id,
                    server_time_us,
                    accepted_mtu,
                    server_capabilities: Capabilities(server_capabilities),
                    server_label,
                }
            },
        )
}

struct HandshakeFixture {
    initiator: InitiatorConfig,
    responder: ResponderConfig,
}

fn handshake_fixture() -> &'static HandshakeFixture {
    static FIXTURE: OnceLock<HandshakeFixture> = OnceLock::new();
    FIXTURE.get_or_init(|| {
        let client = generate_static_keypair().expect("client keypair");
        let server = generate_static_keypair().expect("server keypair");
        let psk = Psk::from_bytes([0x3Cu8; 32]);
        HandshakeFixture {
            initiator: InitiatorConfig::new(&client, server.public, psk.clone()),
            responder: ResponderConfig::new(&server, vec![client.public], psk),
        }
    })
}

fn client_payload() -> InitPayload {
    InitPayload {
        timestamp_us: NOW,
        client_nonce: [0x11u8; 16],
        proto_version: PROTOCOL_VERSION_U16,
        capabilities: Capabilities::V1_CLIENT,
        client_label: "property-client".to_owned(),
    }
}

fn server_payload(session_id: u64) -> ResponsePayload {
    ResponsePayload {
        session_id,
        server_time_us: NOW,
        accepted_mtu: DEFAULT_INNER_MTU,
        server_capabilities: Capabilities(Capabilities::IPV4 | Capabilities::IPV6),
        server_label: "property-server".to_owned(),
    }
}

fn established_transport_pair() -> (TransportSession, TransportSession) {
    let fixture = handshake_fixture();
    let (hello, initiator) =
        start_handshake(&fixture.initiator, &client_payload()).expect("start handshake");
    let responder =
        accept_handshake(&fixture.responder, &hello.frame, NOW).expect("accept handshake");
    let (response, server_established) = responder
        .respond(server_payload(SESSION_ID))
        .expect("complete responder handshake");
    let client_established = initiator
        .finish(&response.frame, NOW)
        .expect("complete initiator handshake");
    (
        TransportSession::from_established(client_established),
        TransportSession::from_established(server_established),
    )
}

#[derive(Debug, Clone)]
enum ReorderEvent {
    Data {
        seq: u64,
        len: usize,
        advance_us: u64,
    },
    Control {
        seq: u64,
        advance_us: u64,
    },
    Poll {
        advance_us: u64,
    },
}

fn reorder_seq_strategy() -> impl Strategy<Value = u64> {
    prop_oneof![
        4 => 0u64..=64,
        1 => 0u64..=4096,
    ]
}

fn reorder_config_strategy() -> impl Strategy<Value = ReorderConfig> {
    (0u64..=10_000, 1usize..=16, 1usize..=2048).prop_map(|(timeout_us, max_packets, max_bytes)| {
        ReorderConfig::new(timeout_us, max_packets, max_bytes)
            .expect("bounded reorder config parameters are valid")
    })
}

fn reorder_events_strategy() -> impl Strategy<Value = Vec<ReorderEvent>> {
    prop_vec(
        prop_oneof![
            6 => (reorder_seq_strategy(), 0usize..=1024, 0u64..=5_000)
                .prop_map(|(seq, len, advance_us)| ReorderEvent::Data { seq, len, advance_us }),
            2 => (reorder_seq_strategy(), 0u64..=5_000)
                .prop_map(|(seq, advance_us)| ReorderEvent::Control { seq, advance_us }),
            2 => (0u64..=5_000).prop_map(|advance_us| ReorderEvent::Poll { advance_us }),
        ],
        0..=160,
    )
}

fn path_configs_strategy() -> impl Strategy<Value = Vec<PathConfig>> {
    prop_vec((0u8..8, 1_000_000u64..=2_000_000, 5_000u64..=20_000), 1..=4).prop_map(|items| {
        let mut seen = BTreeSet::new();
        items
            .into_iter()
            .filter(|(path_id, _, _)| seen.insert(*path_id))
            .map(|(path_id, capacity_bps, base_rtt_us)| {
                PathConfig::new(path_id, capacity_bps, base_rtt_us)
            })
            .collect()
    })
}

#[derive(Debug, Clone)]
enum SchedEvent {
    Submit { advance_us: u64, len: usize },
    Poll { advance_us: u64 },
    ReleaseAndPoll { advance_us: u64 },
}

fn advance_us_strategy() -> impl Strategy<Value = u64> {
    prop_oneof![
        3 => Just(0u64),
        4 => 1u64..=5_000,
        2 => 5_001u64..=50_000,
    ]
}

fn sched_events_strategy() -> impl Strategy<Value = Vec<SchedEvent>> {
    prop_vec(
        prop_oneof![
            6 => (advance_us_strategy(), 1usize..=1400)
                .prop_map(|(advance_us, len)| SchedEvent::Submit { advance_us, len }),
            2 => advance_us_strategy().prop_map(|advance_us| SchedEvent::Poll { advance_us }),
            2 => advance_us_strategy()
                .prop_map(|advance_us| SchedEvent::ReleaseAndPoll { advance_us }),
        ],
        0..=120,
    )
}

proptest! {
    #![proptest_config(test_config())]

    // PROP-PROTO-001: any byte sequence decodes to a typed error or a valid
    // packet; never panics.

    #[test]
    fn prop_proto_001_arbitrary_outer_bytes_decode_safely(
        bytes in prop_vec(any::<u8>(), 0..=512),
    ) {
        if let Ok(frame) = decode_outer_frame(&bytes) {
            let reencoded = encode_outer_frame(&frame).expect("decoded outer frame re-encodes");
            prop_assert_eq!(reencoded, bytes, "accepted outer frames must be canonical");
        }
    }

    #[test]
    fn prop_proto_001_arbitrary_inner_bytes_decode_safely(
        bytes in prop_vec(any::<u8>(), 0..=512),
    ) {
        if let Ok(packet) = InnerPacket::decode(&bytes) {
            let canonical = packet.encode().expect("decoded inner packet re-encodes");
            let decoded_again = InnerPacket::decode(&canonical)
                .expect("canonical inner packet bytes decode");
            prop_assert_eq!(&decoded_again, &packet);
            prop_assert_eq!(
                decoded_again.encode().expect("canonical packet re-encodes"),
                canonical
            );
        }
    }

    #[test]
    fn prop_proto_001_arbitrary_body_payloads_decode_safely(
        type_byte in any::<u8>(),
        payload in prop_vec(any::<u8>(), 0..=300),
    ) {
        if let Ok(inner_type) = InnerType::from_u8(type_byte)
            && let Ok(body) = Body::decode_payload(inner_type, &payload)
        {
            let canonical = body.encode_payload().expect("decoded body re-encodes");
            let decoded_again = Body::decode_payload(inner_type, &canonical)
                .expect("canonical body bytes decode");
            prop_assert_eq!(&decoded_again, &body);
        }
    }

    #[test]
    fn prop_proto_001_arbitrary_handshake_payloads_decode_safely(
        bytes in prop_vec(any::<u8>(), 0..=600),
    ) {
        if let Ok(payload) = decode_handshake_init_payload(&bytes) {
            let reencoded = encode_handshake_init_payload(&payload)
                .expect("decoded INIT payload re-encodes");
            prop_assert_eq!(
                &reencoded,
                &bytes,
                "accepted INIT payloads must be canonical"
            );
        }
        if let Ok(payload) = decode_handshake_response_payload(&bytes) {
            let reencoded = encode_handshake_response_payload(&payload)
                .expect("decoded RESP payload re-encodes");
            prop_assert_eq!(
                &reencoded,
                &bytes,
                "accepted RESP payloads must be canonical"
            );
        }
    }

    #[test]
    fn prop_proto_001_arbitrary_handshake_messages_fail_closed(
        key_id_bytes in any::<[u8; 4]>(),
        noise_message in prop_vec(any::<u8>(), 1..=600),
    ) {
        let fixture = handshake_fixture();
        let init = OuterFrame::HandshakeInit {
            key_id: key_id_bytes,
            noise_message: noise_message.clone(),
        };
        prop_assert!(
            accept_handshake(&fixture.responder, &init, NOW).is_err(),
            "arbitrary INIT bytes must never authenticate"
        );

        let (_hello, initiator) =
            start_handshake(&fixture.initiator, &client_payload()).expect("start handshake");
        let response = OuterFrame::HandshakeResp {
            key_id: key_id_bytes,
            noise_message,
        };
        prop_assert!(
            initiator.finish(&response, NOW).is_err(),
            "arbitrary RESP bytes must never authenticate"
        );
    }

    #[test]
    fn prop_proto_001_mutated_handshake_messages_fail_closed(
        index in 0usize..1024,
        bit in 0u8..8,
    ) {
        let fixture = handshake_fixture();

        let (hello, _initiator) =
            start_handshake(&fixture.initiator, &client_payload()).expect("start handshake");
        let key_id_bytes = hello.key_id.to_bytes();
        let mut noise = match &hello.frame {
            OuterFrame::HandshakeInit { noise_message, .. } => noise_message.clone(),
            other => panic!("unexpected client frame: {other:?}"),
        };
        let position = index % noise.len();
        noise[position] ^= 1u8 << bit;
        let mutated_init = OuterFrame::HandshakeInit {
            key_id: key_id_bytes,
            noise_message: noise,
        };
        prop_assert!(
            accept_handshake(&fixture.responder, &mutated_init, NOW).is_err(),
            "a one-bit mutation of HANDSHAKE_INIT must be rejected"
        );

        let (hello, initiator) =
            start_handshake(&fixture.initiator, &client_payload()).expect("start handshake");
        let responder =
            accept_handshake(&fixture.responder, &hello.frame, NOW).expect("accept handshake");
        let (server_hello, _server_established) = responder
            .respond(server_payload(SESSION_ID))
            .expect("complete responder handshake");
        let key_id_bytes = server_hello.key_id.to_bytes();
        let mut noise = match &server_hello.frame {
            OuterFrame::HandshakeResp { noise_message, .. } => noise_message.clone(),
            other => panic!("unexpected server frame: {other:?}"),
        };
        let position = index % noise.len();
        noise[position] ^= 1u8 << bit;
        let mutated_response = OuterFrame::HandshakeResp {
            key_id: key_id_bytes,
            noise_message: noise,
        };
        prop_assert!(
            initiator.finish(&mutated_response, NOW).is_err(),
            "a one-bit mutation of HANDSHAKE_RESP must be rejected"
        );
    }

    #[test]
    fn prop_proto_001_arbitrary_datagrams_do_not_corrupt_transport(
        bytes in prop_vec(any::<u8>(), 0..=300),
    ) {
        let (mut client, mut server) = established_transport_pair();
        let result = server.receive(&bytes);
        prop_assert!(result.is_err(), "arbitrary datagram unexpectedly accepted");
        prop_assert!(server.replay_window().is_empty());
        prop_assert_eq!(server.stats().received, 0);

        let packet = InnerPacket::new(0, NOW, Body::Data(vec![0xAB; 32]));
        let datagram = client.send(&packet).expect("send valid packet");
        let opened = server
            .receive(&datagram)
            .expect("valid packet must still decrypt after rejected garbage");
        prop_assert_eq!(opened.seq, 0);
        prop_assert_eq!(&opened.packet, &packet);
        prop_assert!(server.receive(&datagram).is_err(), "replay must be rejected");
        prop_assert_eq!(server.stats().received, 1);
    }

    // PROP-PROTO-002: encode(decode(x)) == x for valid packets.

    #[test]
    fn prop_proto_002_outer_frames_roundtrip(frame in outer_frame_strategy()) {
        let encoded = encode_outer_frame(&frame).expect("valid outer frame encodes");
        let decoded = decode_outer_frame(&encoded).expect("encoded outer frame decodes");
        prop_assert_eq!(&decoded, &frame);
        let reencoded = encode_outer_frame(&decoded).expect("decoded outer frame re-encodes");
        prop_assert_eq!(reencoded, encoded);
    }

    #[test]
    fn prop_proto_002_inner_packets_roundtrip(packet in inner_packet_strategy()) {
        let encoded = packet.encode().expect("valid inner packet encodes");
        let decoded = InnerPacket::decode(&encoded).expect("encoded inner packet decodes");
        prop_assert_eq!(&decoded, &packet);
        let reencoded = decoded.encode().expect("decoded inner packet re-encodes");
        prop_assert_eq!(reencoded, encoded);
    }

    #[test]
    fn prop_proto_002_handshake_payloads_roundtrip(
        init in init_payload_strategy(),
        response in response_payload_strategy(),
    ) {
        let encoded_init = encode_handshake_init_payload(&init).expect("valid INIT encodes");
        let decoded_init =
            decode_handshake_init_payload(&encoded_init).expect("encoded INIT decodes");
        prop_assert_eq!(&decoded_init, &init);
        prop_assert_eq!(
            encode_handshake_init_payload(&decoded_init).expect("decoded INIT re-encodes"),
            encoded_init
        );

        let encoded_response =
            encode_handshake_response_payload(&response).expect("valid RESP encodes");
        let decoded_response =
            decode_handshake_response_payload(&encoded_response).expect("encoded RESP decodes");
        prop_assert_eq!(&decoded_response, &response);
        prop_assert_eq!(
            encode_handshake_response_payload(&decoded_response)
                .expect("decoded RESP re-encodes"),
            encoded_response
        );
    }

    // PROP-REPLAY-001: a sequence accepted by the window is never accepted twice.

    #[test]
    fn prop_replay_001_accepted_sequences_are_never_accepted_twice(
        ops in prop_vec(
            prop_oneof![4 => 0u64..=4096, 1 => any::<u64>()],
            0..=256,
        ),
    ) {
        let mut window = ReplayWindow::new();
        let mut accepted = BTreeSet::new();
        for seq in ops {
            let snapshot = window.clone();
            let checked = window.check(seq);
            prop_assert_eq!(&window, &snapshot, "check() must not mutate the window");
            let decision = window.accept(seq);
            prop_assert_eq!(decision, checked, "accept() must agree with check()");

            // commit() on a clone must apply exactly the same transition.
            let mut via_commit = snapshot.clone();
            let committed = via_commit.commit(seq);
            prop_assert_eq!(committed, decision == ReplayDecision::Accept);
            prop_assert_eq!(&via_commit, &window);

            match decision {
                ReplayDecision::Accept => {
                    prop_assert!(
                        accepted.insert(seq),
                        "sequence {} was accepted by the window twice",
                        seq
                    );
                }
                ReplayDecision::Duplicate => {
                    prop_assert!(
                        accepted.contains(&seq),
                        "sequence {} reported duplicate but was never accepted",
                        seq
                    );
                }
                ReplayDecision::TooOld => {}
            }
            prop_assert_eq!(window.max_seq(), accepted.iter().next_back().copied());
            prop_assert_eq!(window.is_empty(), accepted.is_empty());
            prop_assert_ne!(
                window.check(seq),
                ReplayDecision::Accept,
                "sequence {} remains acceptable after being decided",
                seq
            );
        }
    }

    // PROP-REORDER-001: delivered packets are unique and in strictly
    // increasing sequence order.

    #[test]
    fn prop_reorder_001_delivered_sequences_are_unique_and_ordered(
        reorder_config in reorder_config_strategy(),
        events in reorder_events_strategy(),
    ) {
        let mut buffer = ReorderBuffer::new(reorder_config).expect("valid config");
        let mut now_us = 0u64;
        let mut delivered: Vec<(u64, usize)> = Vec::new();
        for event in &events {
            let steps = match event {
                ReorderEvent::Data { seq, len, advance_us } => {
                    now_us += advance_us;
                    buffer.push_data(*seq, vec![(*seq & 0xff) as u8; *len], now_us)
                }
                ReorderEvent::Control { seq, advance_us } => {
                    now_us += advance_us;
                    buffer.note_control(*seq, now_us)
                }
                ReorderEvent::Poll { advance_us } => {
                    now_us += advance_us;
                    buffer.poll(now_us)
                }
            };
            for step in steps {
                if let ReorderStep::Delivered(data) = step {
                    delivered.push((data.seq, data.data.len()));
                }
            }
        }

        let mut seen = BTreeSet::new();
        let mut last: Option<u64> = None;
        let mut delivered_bytes = 0usize;
        for (seq, len) in &delivered {
            prop_assert!(
                seen.insert(*seq),
                "sequence {} was delivered more than once",
                seq
            );
            if let Some(previous) = last {
                prop_assert!(
                    *seq > previous,
                    "sequence {} was delivered after {}",
                    seq,
                    previous
                );
            }
            last = Some(*seq);
            delivered_bytes += *len;
        }
        let stats = buffer.stats();
        prop_assert_eq!(stats.data_delivered, delivered.len() as u64);
        prop_assert_eq!(stats.bytes_delivered, delivered_bytes as u64);
    }

    // PROP-REORDER-002: buffer size never exceeds the configured cap.

    #[test]
    fn prop_reorder_002_buffer_never_exceeds_configured_caps(
        reorder_config in reorder_config_strategy(),
        events in reorder_events_strategy(),
    ) {
        let mut buffer = ReorderBuffer::new(reorder_config).expect("valid config");
        let mut now_us = 0u64;
        let mut observed_peak_packets = 0usize;
        let mut observed_peak_bytes = 0usize;
        let mut observed_peak_controls = 0usize;
        for event in &events {
            match event {
                ReorderEvent::Data { seq, len, advance_us } => {
                    now_us += advance_us;
                    let _steps =
                        buffer.push_data(*seq, vec![(*seq & 0xff) as u8; *len], now_us);
                }
                ReorderEvent::Control { seq, advance_us } => {
                    now_us += advance_us;
                    let _steps = buffer.note_control(*seq, now_us);
                }
                ReorderEvent::Poll { advance_us } => {
                    now_us += advance_us;
                    let _steps = buffer.poll(now_us);
                }
            }
            observed_peak_packets = observed_peak_packets.max(buffer.buffered_packets());
            observed_peak_bytes = observed_peak_bytes.max(buffer.buffered_bytes());
            observed_peak_controls = observed_peak_controls.max(buffer.pending_controls());
            prop_assert!(
                buffer.buffered_packets() <= reorder_config.max_packets,
                "buffered packets {} exceed cap {}",
                buffer.buffered_packets(),
                reorder_config.max_packets
            );
            prop_assert!(
                buffer.buffered_bytes() <= reorder_config.max_bytes,
                "buffered bytes {} exceed cap {}",
                buffer.buffered_bytes(),
                reorder_config.max_bytes
            );
            prop_assert!(
                buffer.pending_controls() <= MAX_TRACKED_CONTROL_SEQS,
                "pending controls {} exceed cap {}",
                buffer.pending_controls(),
                MAX_TRACKED_CONTROL_SEQS
            );
            let stats = buffer.stats();
            prop_assert_eq!(
                stats.data_received,
                stats.data_delivered
                    + stats.duplicate_packets
                    + stats.late_packets
                    + stats.oversized_dropped
                    + buffer.buffered_packets() as u64,
                "DATA accounting must conserve packets"
            );
        }
        let stats = buffer.stats();
        // Peaks are recorded inside each call; a single call may insert and
        // then expire data before returning, so post-call observation can be
        // lower than the recorded high-water mark.
        prop_assert!(stats.peak_buffered_packets <= reorder_config.max_packets);
        prop_assert!(stats.peak_buffered_bytes <= reorder_config.max_bytes);
        prop_assert!(stats.peak_buffered_packets >= observed_peak_packets);
        prop_assert!(stats.peak_buffered_bytes >= observed_peak_bytes);
        prop_assert!(observed_peak_packets <= reorder_config.max_packets);
        prop_assert!(observed_peak_bytes <= reorder_config.max_bytes);
        prop_assert!(observed_peak_controls <= MAX_TRACKED_CONTROL_SEQS);
    }

    // PROP-SCHED-001: every ready path receives traffic over a long run.
    // Restricted to Balanced and Throughput because Failover/Latency
    // intentionally prefer a subset and Redundant limits copy count;
    // those policies are covered by deterministic unit tests.

    #[test]
    fn prop_sched_001_every_ready_path_receives_traffic(
        paths in path_configs_strategy(),
        policy in prop_oneof![
            Just(SchedulingPolicy::Balanced),
            Just(SchedulingPolicy::Throughput),
        ],
        packet_lens in prop_vec(300usize..=1400, 180..=240),
    ) {
        let mut scheduler =
            PathScheduler::new(SchedulerConfig::with_policy(policy)).expect("valid config");
        for path in &paths {
            scheduler.register_path(*path, 0).expect("register path");
        }
        let mut now_us = 0u64;
        for (index, &len) in packet_lens.iter().enumerate() {
            if index > 0 {
                // 25 ms refills at least 1 Mbit/s worth of tokens, above max MSS.
                now_us += 25_000;
            }
            let snapshots = scheduler.snapshots(now_us);
            for snapshot in snapshots {
                if snapshot.inflight_bytes > 0 {
                    scheduler
                        .release_in_flight(snapshot.path_id, snapshot.inflight_bytes)
                        .expect("registered path");
                }
            }
            let result = scheduler.submit(vec![(index % 251) as u8; len], now_us);
            prop_assert!(
                matches!(&result.outcome, ScheduleOutcome::Sent { .. }),
                "expected immediate dispatch, got {:?}",
                result.outcome
            );
        }
        let snapshots = scheduler.snapshots(now_us);
        prop_assert_eq!(snapshots.len(), paths.len());
        for snapshot in &snapshots {
            prop_assert_eq!(snapshot.health, HealthState::Ready);
            prop_assert!(
                snapshot.scheduled_packets > 0,
                "ready path {} received no traffic in {} packets",
                snapshot.path_id,
                packet_lens.len()
            );
        }
        let stats = scheduler.stats();
        prop_assert_eq!(stats.packets_submitted, packet_lens.len() as u64);
        prop_assert_eq!(stats.packets_sent, packet_lens.len() as u64);
        prop_assert_eq!(stats.packets_queued, 0);
        prop_assert_eq!(stats.queue_dropped_packets, 0);
        let total_scheduled: u64 = snapshots.iter().map(|s| s.scheduled_packets).sum();
        prop_assert_eq!(total_scheduled, stats.packets_sent);
    }

    // PROP-SCHED-002: no path exceeds its in-flight cap.

    #[test]
    fn prop_sched_002_no_path_exceeds_inflight_cap(
        paths in path_configs_strategy(),
        policy in prop_oneof![
            Just(SchedulingPolicy::Balanced),
            Just(SchedulingPolicy::Throughput),
            Just(SchedulingPolicy::Latency),
            Just(SchedulingPolicy::Failover),
            Just(SchedulingPolicy::Redundant),
        ],
        events in sched_events_strategy(),
    ) {
        let mut scheduler =
            PathScheduler::new(SchedulerConfig::with_policy(policy)).expect("valid config");
        for path in &paths {
            scheduler.register_path(*path, 0).expect("register path");
        }
        let mut now_us = 0u64;
        for (event_index, event) in events.iter().enumerate() {
            match event {
                SchedEvent::Submit { advance_us, len } => {
                    now_us += advance_us;
                    let _result = scheduler
                        .submit(vec![(event_index % 251) as u8; *len], now_us);
                }
                SchedEvent::Poll { advance_us } => {
                    now_us += advance_us;
                    let _results = scheduler.poll(now_us);
                }
                SchedEvent::ReleaseAndPoll { advance_us } => {
                    now_us += advance_us;
                    let snapshots = scheduler.snapshots(now_us);
                    for snapshot in snapshots {
                        if snapshot.inflight_bytes > 0 {
                            scheduler
                                .release_in_flight(snapshot.path_id, snapshot.inflight_bytes)
                                .expect("registered path");
                        }
                    }
                    let _results = scheduler.poll(now_us);
                }
            }
            let snapshots = scheduler.snapshots(now_us);
            for snapshot in &snapshots {
                prop_assert!(
                    snapshot.inflight_bytes <= snapshot.inflight_cap_bytes,
                    "path {} in-flight {} exceeds cap {}",
                    snapshot.path_id,
                    snapshot.inflight_bytes,
                    snapshot.inflight_cap_bytes
                );
                prop_assert!(
                    snapshot.tokens_bytes <= snapshot.token_capacity_bytes,
                    "path {} tokens {} exceed bucket {}",
                    snapshot.path_id,
                    snapshot.tokens_bytes,
                    snapshot.token_capacity_bytes
                );
                prop_assert!(
                    snapshot.inflight_bytes <= snapshot.scheduled_bytes,
                    "path {} in-flight {} exceeds cumulative scheduled bytes {}",
                    snapshot.path_id,
                    snapshot.inflight_bytes,
                    snapshot.scheduled_bytes
                );
            }
            prop_assert!(scheduler.queue_len() <= scheduler.config().queue_max_packets);
            prop_assert!(scheduler.queue_bytes() <= scheduler.config().queue_max_bytes);
            let stats = scheduler.stats();
            prop_assert!(stats.packets_sent <= stats.packets_submitted);
        }
    }
}
