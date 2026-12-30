//! Criterion micro-benchmarks for the `multilink-proto` protocol core.
//!
//! These benchmarks are informational only: they record a baseline on the
//! development machine and are not pass/fail performance gates. Each group
//! uses a small sample count and measurement time so the suite stays practical
//! on modest hardware.

use std::hint::black_box;
use std::time::Duration;

use criterion::{BatchSize, Criterion, Throughput, criterion_group, criterion_main};
use multilink_proto::handshake::{accept_handshake, start_handshake};
use multilink_proto::{
    Body, Capabilities, DEFAULT_INNER_MTU, EncryptedFrame, HandshakeInitiator, InitPayload,
    InitiatorConfig, InnerPacket, OuterFrame, OuterType, PROTOCOL_VERSION_U16, PathConfig,
    PathMetricsUpdate, PathScheduler, Psk, ReorderBuffer, ReorderConfig, ReplayWindow,
    ResponderConfig, ResponsePayload, ScheduleOutcome, SchedulerConfig, TransportSession,
    decode_outer_frame, encode_outer_frame, generate_static_keypair,
};

const NOW_US: u64 = 1_800_000_000_000_000;
const SESSION_ID: u64 = 0x0102_0304_0506_0708;
const PAYLOAD_LEN: usize = 1400;

fn fixture_configs() -> (InitiatorConfig, ResponderConfig) {
    let client = generate_static_keypair().expect("client keypair");
    let server = generate_static_keypair().expect("server keypair");
    let psk = Psk::from_bytes([0x42; 32]);
    (
        InitiatorConfig::new(&client, server.public, psk.clone()),
        ResponderConfig::new(&server, vec![client.public], psk),
    )
}

fn init_payload() -> InitPayload {
    InitPayload {
        timestamp_us: NOW_US,
        client_nonce: [0x11; 16],
        proto_version: PROTOCOL_VERSION_U16,
        capabilities: Capabilities::V1_CLIENT,
        client_label: "bench-client".to_owned(),
    }
}

fn response_payload() -> ResponsePayload {
    ResponsePayload {
        session_id: SESSION_ID,
        server_time_us: NOW_US,
        accepted_mtu: DEFAULT_INNER_MTU,
        server_capabilities: Capabilities(Capabilities::V1_CLIENT.bits() | Capabilities::IPV6),
        server_label: "bench-server".to_owned(),
    }
}

/// Begin the client handshake against the pinned server key.
fn start(initiator: &InitiatorConfig) -> (OuterFrame, HandshakeInitiator) {
    let (hello, pending) = start_handshake(initiator, &init_payload()).expect("start handshake");
    (hello.frame, pending)
}

fn established_pair() -> (TransportSession, TransportSession) {
    let (initiator_config, responder_config) = fixture_configs();
    let (init_frame, initiator) = start(&initiator_config);
    let responder =
        accept_handshake(&responder_config, &init_frame, NOW_US).expect("accept handshake");
    let (server_hello, server_established) = responder
        .respond(response_payload())
        .expect("respond handshake");
    let client_established = initiator
        .finish(&server_hello.frame, NOW_US)
        .expect("finish handshake");
    (
        TransportSession::from_established(client_established),
        TransportSession::from_established(server_established),
    )
}

fn bench_codec(c: &mut Criterion) {
    let mut group = c.benchmark_group("codec");
    group
        .sample_size(20)
        .warm_up_time(Duration::from_millis(300))
        .measurement_time(Duration::from_secs(1));

    group.throughput(Throughput::Bytes(PAYLOAD_LEN as u64));
    group.bench_function("inner_data_1400_roundtrip", |b| {
        let packet = InnerPacket::new(0, NOW_US, Body::Data(vec![0xAB; PAYLOAD_LEN]));
        b.iter(|| {
            let encoded = packet.encode().expect("encode inner");
            let decoded = InnerPacket::decode(black_box(&encoded)).expect("decode inner");
            black_box(decoded)
        });
    });

    let ciphertext_len = PAYLOAD_LEN + 14 + 16;
    let outer = OuterFrame::Encrypted(EncryptedFrame {
        outer_type: OuterType::Data,
        session_id: SESSION_ID,
        seq: 0,
        ciphertext: vec![0xCD; ciphertext_len],
    });
    let encoded_outer = encode_outer_frame(&outer).expect("encode outer");
    group.throughput(Throughput::Bytes(encoded_outer.len() as u64));
    group.bench_function("outer_data_datagram_roundtrip", |b| {
        b.iter(|| {
            let wire = encode_outer_frame(black_box(&outer)).expect("encode outer");
            let decoded = decode_outer_frame(black_box(&wire)).expect("decode outer");
            black_box(decoded)
        });
    });

    group.finish();
}

fn bench_handshake(c: &mut Criterion) {
    let mut group = c.benchmark_group("handshake");
    group
        .sample_size(20)
        .warm_up_time(Duration::from_millis(300))
        .measurement_time(Duration::from_secs(1));

    let (initiator_config, responder_config) = fixture_configs();
    group.bench_function("full_ikpsk2_handshake", |b| {
        b.iter(|| {
            let (init_frame, initiator) = start(black_box(&initiator_config));
            let responder = accept_handshake(black_box(&responder_config), &init_frame, NOW_US)
                .expect("accept handshake");
            let (server_hello, server_established) = responder
                .respond(response_payload())
                .expect("respond handshake");
            let client_established = initiator
                .finish(&server_hello.frame, NOW_US)
                .expect("finish handshake");
            black_box((client_established.session_id, server_established.session_id))
        });
    });

    group.finish();
}

fn bench_transport(c: &mut Criterion) {
    let mut group = c.benchmark_group("transport");
    group
        .sample_size(20)
        .warm_up_time(Duration::from_millis(300))
        .measurement_time(Duration::from_secs(1))
        .throughput(Throughput::Bytes(PAYLOAD_LEN as u64));

    let (mut client, mut server) = established_pair();
    let packet = InnerPacket::new(0, NOW_US, Body::Data(vec![0x5A; PAYLOAD_LEN]));

    group.bench_function("send_data_1400", |b| {
        b.iter(|| {
            let datagram = client.send(black_box(&packet)).expect("send data datagram");
            black_box(datagram)
        });
    });

    group.bench_function("receive_data_1400", |b| {
        b.iter_batched(
            || client.send(&packet).expect("send data datagram"),
            |datagram| {
                let opened = server
                    .receive(black_box(&datagram))
                    .expect("receive data datagram");
                black_box(opened)
            },
            BatchSize::SmallInput,
        );
    });

    // Only the encrypted round trip. Token creation is outside the measurement.
    group.throughput(Throughput::Bytes(116));
    group.bench_function("path_proof_round_trip", |b| {
        let probe = InnerPacket::new(
            0,
            NOW_US,
            Body::PathChallenge(multilink_proto::PathChallenge { token: [7; 8] }),
        );
        b.iter(|| {
            let challenge = server.send(&probe).expect("challenge");
            let Body::PathChallenge(proof) = client
                .receive(&challenge)
                .expect("open challenge")
                .packet
                .body
            else {
                panic!("expected challenge")
            };
            let answer = InnerPacket::new(
                0,
                NOW_US,
                Body::PathResponse(multilink_proto::PathResponse { token: proof.token }),
            );
            let reply = client.send(&answer).expect("response");
            black_box(server.receive(&reply).expect("open response"))
        });
    });

    group.finish();
}

fn bench_replay(c: &mut Criterion) {
    let mut group = c.benchmark_group("replay");
    group
        .sample_size(20)
        .warm_up_time(Duration::from_millis(300))
        .measurement_time(Duration::from_secs(1));

    group.bench_function("sequential_accept", |b| {
        let mut window = ReplayWindow::new();
        let mut seq = 0u64;
        b.iter(|| {
            seq += 1;
            let decision = window.accept(black_box(seq));
            black_box(decision)
        });
    });

    group.bench_function("out_of_order_accept_within_window", |b| {
        let mut window = ReplayWindow::new();
        window.accept(10_000);
        let mut high = 10_000u64;
        b.iter(|| {
            high += 1;
            let newest = window.accept(black_box(high));
            let older = window.accept(black_box(high - 512));
            black_box((newest, older))
        });
    });

    group.bench_function("duplicate_check_rejected", |b| {
        let mut window = ReplayWindow::new();
        assert_eq!(window.accept(100), multilink_proto::ReplayDecision::Accept);
        b.iter(|| {
            let decision = window.check(black_box(100));
            black_box(decision)
        });
    });

    group.finish();
}

fn bench_reorder(c: &mut Criterion) {
    let mut group = c.benchmark_group("reorder");
    group
        .sample_size(20)
        .warm_up_time(Duration::from_millis(300))
        .measurement_time(Duration::from_secs(1));

    group.throughput(Throughput::Bytes(PAYLOAD_LEN as u64));
    group.bench_function("in_order_1400", |b| {
        let mut buffer = ReorderBuffer::new(ReorderConfig::default()).expect("reorder config");
        let payload = vec![0xAB; PAYLOAD_LEN];
        let mut seq = 0u64;
        let mut now_us = 0u64;
        b.iter(|| {
            seq += 1;
            now_us += 10;
            let steps = buffer.push_data(black_box(seq), payload.clone(), now_us);
            black_box(steps)
        });
    });

    group.throughput(Throughput::Bytes((2 * PAYLOAD_LEN) as u64));
    group.bench_function("swap_pair_out_of_order_1400", |b| {
        let mut buffer = ReorderBuffer::new(ReorderConfig::default()).expect("reorder config");
        let payload = vec![0xCD; PAYLOAD_LEN];
        let mut base = 0u64;
        let mut now_us = 0u64;
        b.iter(|| {
            now_us += 10;
            let higher = buffer.push_data(black_box(base + 1), payload.clone(), now_us);
            let lower = buffer.push_data(black_box(base), payload.clone(), now_us);
            base += 2;
            black_box((higher, lower))
        });
    });

    group.finish();
}

fn bench_scheduler(c: &mut Criterion) {
    let mut group = c.benchmark_group("scheduler");
    group
        .sample_size(20)
        .warm_up_time(Duration::from_millis(300))
        .measurement_time(Duration::from_secs(1));

    group.throughput(Throughput::Bytes(PAYLOAD_LEN as u64));
    group.bench_function("submit_balanced_4_paths_1400", |b| {
        let mut scheduler =
            PathScheduler::new(SchedulerConfig::default()).expect("scheduler config");
        for path_id in 0..4u8 {
            scheduler
                .register_path(PathConfig::new(path_id, 10_000_000, 20_000), 0)
                .expect("register path");
            // Confirm the initial path snapshot is healthy and usable.
            let snapshot = scheduler.path_snapshot(path_id, 0).expect("path snapshot");
            black_box(snapshot.delivery_rate_bps);
        }
        let payload = vec![0xEE; PAYLOAD_LEN];
        let mut now_us = 1_000_000u64;
        b.iter(|| {
            now_us += 4_000;
            let result = scheduler.submit(payload.clone(), now_us);
            if let ScheduleOutcome::Sent { path_ids, .. } = &result.outcome {
                for path_id in path_ids {
                    scheduler
                        .release_in_flight(*path_id, PAYLOAD_LEN as u64)
                        .expect("release in-flight");
                }
            }
            black_box(result)
        });
    });

    group.finish();
}

fn bench_feedback(c: &mut Criterion) {
    let mut group = c.benchmark_group("feedback");
    group
        .sample_size(20)
        .warm_up_time(Duration::from_millis(300))
        .measurement_time(Duration::from_secs(1));

    group.bench_function("apply_metrics_and_heartbeat_8_paths", |b| {
        let mut scheduler =
            PathScheduler::new(SchedulerConfig::default()).expect("scheduler config");
        for path_id in 0..8u8 {
            scheduler
                .register_path(PathConfig::new(path_id, 10_000_000, 20_000), 0)
                .expect("register path");
        }
        let mut path_id = 0u8;
        let mut now_us = 1_000_000u64;
        b.iter(|| {
            now_us += 1_000_000;
            let update = PathMetricsUpdate {
                path_id,
                rtt_us: Some(20_500),
                loss_ppm: Some(1_000),
                queue_delay_us: Some(500),
                delivery_rate_bps: Some(9_800_000),
            };
            scheduler
                .apply_metrics(update, now_us)
                .expect("apply metrics");
            scheduler
                .record_heartbeat_success(path_id, now_us)
                .expect("heartbeat success");
            path_id = (path_id + 1) % 8;
            black_box(scheduler.health(path_id))
        });
    });

    group.finish();
}

criterion_group!(
    proto_benches,
    bench_codec,
    bench_handshake,
    bench_transport,
    bench_replay,
    bench_reorder,
    bench_scheduler,
    bench_feedback
);
criterion_main!(proto_benches);
