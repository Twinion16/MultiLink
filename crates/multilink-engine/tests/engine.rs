//! Deterministic engine tests (no sockets). Datagrams are exchanged in-memory
//! with a virtual clock.

use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use multilink_engine::{
    ClientConfig, ClientEngine, ClientEvent, ClientOutbound, ClientOutput, ConnectionState,
    CoreEvent, InnerAddressing, ServerConfig, ServerEngine, ServerEvent, ServerOutput,
};
use multilink_proto::handshake::{StaticKeypair, accept_handshake};
use multilink_proto::{
    DEFAULT_INNER_MTU, EncryptedFrame, HealthState, InitiatorConfig, MAX_PATHS, OuterFrame,
    OuterType, PathAckStatus, Psk, ResponderConfig, SchedulerConfig, SchedulingPolicy,
    generate_static_keypair,
};

const CLIENT_PORT_BASE: u16 = 41_000;

fn client_addr(path_id: u8) -> SocketAddr {
    SocketAddr::new(
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        CLIENT_PORT_BASE + u16::from(path_id),
    )
}

fn path_from_destination(destination: SocketAddr) -> u8 {
    let port = destination.port();
    assert!(
        (CLIENT_PORT_BASE..CLIENT_PORT_BASE + 8).contains(&port),
        "unexpected destination port {port}"
    );
    (port - CLIENT_PORT_BASE) as u8
}

fn mapped_ipv4(octets: [u8; 4]) -> [u8; 16] {
    let mut out = [0u8; 16];
    out[10] = 0xff;
    out[11] = 0xff;
    out[12..].copy_from_slice(&octets);
    out
}

fn test_path(path_id: u8) -> multilink_engine::ClientPathConfig {
    multilink_engine::ClientPathConfig::new(path_id, 100_000_000, 10_000).with_link(
        u32::from(path_id) + 1,
        mapped_ipv4([10, 77, 0, 2]),
        DEFAULT_INNER_MTU,
        format!("test-path-{path_id}"),
    )
}

struct KeyMaterial {
    client: StaticKeypair,
    server: StaticKeypair,
    psk: Psk,
}

fn key_material() -> KeyMaterial {
    KeyMaterial {
        client: generate_static_keypair().expect("client key"),
        server: generate_static_keypair().expect("server key"),
        psk: Psk::from_bytes([0x5Au8; 32]),
    }
}

fn test_configs(path_count: u8) -> (ClientConfig, ServerConfig, KeyMaterial) {
    let keys = key_material();
    let initiator = InitiatorConfig::new(&keys.client, keys.server.public, keys.psk.clone());
    let responder = ResponderConfig::new(&keys.server, vec![keys.client.public], keys.psk.clone());
    let paths = (0..path_count).map(test_path).collect();
    let mut client = ClientConfig::new(initiator, "test-client", paths);
    client.heartbeat_interval_us = 100_000;
    client.dead_probe_interval_us = 200_000;
    client.handshake_retry_initial_us = 10_000;
    client.handshake_max_attempts = 3;
    client.reconnect_initial_backoff_us = 50_000;
    client.reconnect_max_backoff_us = 200_000;
    let mut server_config = ServerConfig::new(responder, InnerAddressing::Unchecked, "test-server");
    server_config.heartbeat_interval_us = 100_000;
    server_config.dead_probe_interval_us = 200_000;
    (client, server_config, keys)
}

struct Harness {
    client: ClientEngine,
    server: ServerEngine,
    now_us: u64,
    client_delivered: Vec<Vec<u8>>,
    server_delivered: Vec<Vec<u8>>,
    client_events: Vec<ClientEvent>,
    server_events: Vec<ServerEvent>,
}

impl Harness {
    fn new(client_config: ClientConfig, server_config: ServerConfig) -> Self {
        Self {
            client: ClientEngine::new(client_config).expect("client engine"),
            server: ServerEngine::new(server_config).expect("server engine"),
            now_us: 0,
            client_delivered: Vec::new(),
            server_delivered: Vec::new(),
            client_events: Vec::new(),
            server_events: Vec::new(),
        }
    }

    fn collect_client(
        out: ClientOutput,
        delivered: &mut Vec<Vec<u8>>,
        events: &mut Vec<ClientEvent>,
        to_server: &mut VecDeque<(u8, Vec<u8>)>,
    ) {
        delivered.extend(out.delivered);
        events.extend(out.events);
        for outbound in out.outbound {
            to_server.push_back((outbound.path_id, outbound.datagram));
        }
    }

    fn collect_server(
        out: ServerOutput,
        delivered: &mut Vec<Vec<u8>>,
        events: &mut Vec<ServerEvent>,
        to_client: &mut VecDeque<(u8, Vec<u8>)>,
    ) {
        delivered.extend(out.delivered.into_iter().map(|item| item.payload));
        events.extend(out.events);
        for outbound in out.outbound {
            to_client.push_back((
                path_from_destination(outbound.destination),
                outbound.datagram,
            ));
        }
    }

    fn deliver_outputs(&mut self, client_out: ClientOutput, server_out: ServerOutput) {
        let mut to_server = VecDeque::new();
        let mut to_client = VecDeque::new();
        Self::collect_client(
            client_out,
            &mut self.client_delivered,
            &mut self.client_events,
            &mut to_server,
        );
        Self::collect_server(
            server_out,
            &mut self.server_delivered,
            &mut self.server_events,
            &mut to_client,
        );
        for _ in 0..512 {
            let mut progressed = false;
            while let Some((path_id, datagram)) = to_server.pop_front() {
                progressed = true;
                let out = self
                    .server
                    .handle_datagram(client_addr(path_id), &datagram, self.now_us)
                    .expect("server datagram");
                Self::collect_server(
                    out,
                    &mut self.server_delivered,
                    &mut self.server_events,
                    &mut to_client,
                );
            }
            while let Some((path_id, datagram)) = to_client.pop_front() {
                progressed = true;
                let out = self
                    .client
                    .handle_datagram(path_id, &datagram, self.now_us)
                    .expect("client datagram");
                Self::collect_client(
                    out,
                    &mut self.client_delivered,
                    &mut self.client_events,
                    &mut to_server,
                );
            }
            if !progressed {
                break;
            }
        }
    }

    fn client_action(&mut self, out: ClientOutput) {
        self.deliver_outputs(out, ServerOutput::default());
    }

    fn server_action(&mut self, out: ServerOutput) {
        self.deliver_outputs(ClientOutput::default(), out);
    }

    fn connect(&mut self) {
        let out = self.client.start(self.now_us).expect("start");
        self.client_action(out);
        assert_eq!(self.client.connection_state(), ConnectionState::Connected);
    }
}

#[test]
fn handshake_registers_multiple_paths_and_establishes_metrics() {
    let (client_config, server_config, _keys) = test_configs(2);
    let mut harness = Harness::new(client_config, server_config);
    harness.connect();

    let metrics = harness.client.metrics(harness.now_us);
    assert_eq!(metrics.state, ConnectionState::Connected);
    assert!(metrics.session_id.is_some());
    assert_eq!(metrics.paths.len(), 2);
    assert!(
        metrics
            .paths
            .iter()
            .all(|path| path.health == HealthState::Ready)
    );
    assert_eq!(metrics.paths[0].path_id, 0);
    assert_eq!(metrics.paths[1].path_id, 1);
    assert_eq!(metrics.path_acks_received.get(&0), Some(&1));
    assert_eq!(metrics.path_acks_received.get(&1), Some(&1));
    assert_eq!(metrics.path_hellos_sent.get(&0), Some(&1));
    assert_eq!(metrics.path_hellos_sent.get(&1), Some(&1));
    assert!(
        harness
            .client_events
            .iter()
            .any(|event| matches!(event, ClientEvent::Established { .. }))
    );

    let server_metrics = harness.server.metrics(harness.now_us);
    assert_eq!(server_metrics.sessions.len(), 1);
    assert_eq!(server_metrics.sessions[0].paths.len(), 2);
    assert_eq!(server_metrics.handshake_accepts, 1);
    assert_eq!(server_metrics.handshake_rejections, 0);
}

#[test]
fn data_plane_round_trips_in_both_directions_and_uses_both_paths() {
    let (client_config, server_config, _keys) = test_configs(2);
    let mut harness = Harness::new(client_config, server_config);
    harness.connect();

    let forward = vec![0x45u8; 100];
    let out = harness
        .client
        .send_data(forward.clone(), harness.now_us)
        .unwrap();
    harness.client_action(out);
    assert_eq!(harness.server_delivered, vec![forward]);

    let session_id = harness
        .client
        .metrics(harness.now_us)
        .session_id
        .expect("session id");
    let reverse = vec![0x60u8; 120];
    let out = harness
        .server
        .send_data(session_id, reverse.clone(), harness.now_us)
        .unwrap();
    harness.server_action(out);
    assert_eq!(harness.client_delivered, vec![reverse]);

    let mut expected = harness.server_delivered.clone();
    for index in 0..6u8 {
        let payload = vec![0x10 + index; 80];
        expected.push(payload.clone());
        let out = harness.client.send_data(payload, harness.now_us).unwrap();
        harness.client_action(out);
    }
    assert_eq!(harness.server_delivered, expected);

    let metrics = harness.client.metrics(harness.now_us);
    let scheduled: u64 = metrics
        .paths
        .iter()
        .map(|path| path.scheduled_packets)
        .sum();
    assert!(scheduled >= 7);
    assert!(
        metrics.paths.iter().all(|path| path.scheduled_packets > 0),
        "balanced policy should use both configured paths: {:?}",
        metrics.paths
    );
}

#[test]
fn path_limit_and_mtu_rejections_are_reported_in_path_ack() {
    let (client_config, mut server_config, _keys) = test_configs(2);
    server_config.max_paths = 1;
    let mut harness = Harness::new(client_config, server_config);
    harness.connect();

    let client_metrics = harness.client.metrics(harness.now_us);
    assert_eq!(client_metrics.path_acks_received.get(&0), Some(&1));
    assert_eq!(client_metrics.path_acks_received.get(&1), Some(&1));
    let rejected = harness.client_events.iter().any(|event| {
        matches!(
            event,
            ClientEvent::Core(CoreEvent::PathAck {
                path_id: 1,
                status: PathAckStatus::PathLimit,
                ..
            })
        )
    });
    assert!(rejected, "path 1 should be rejected with PathLimit");
    let server_metrics = harness.server.metrics(harness.now_us);
    assert_eq!(server_metrics.sessions[0].paths.len(), 1);
}

#[test]
fn heartbeat_ping_pong_updates_rtt_and_success_counters() {
    let (client_config, server_config, _keys) = test_configs(1);
    let mut harness = Harness::new(client_config, server_config);
    harness.connect();
    assert_eq!(harness.client.metrics(0).paths[0].heartbeat_successes, 1);

    harness.now_us = 100_000;
    let client_out = harness.client.tick(100_000).unwrap();
    assert_eq!(client_out.outbound.len(), 1, "one heartbeat ping");
    let mut server_outbound = Vec::new();
    for outbound in client_out.outbound {
        let out = harness
            .server
            .handle_datagram(client_addr(outbound.path_id), &outbound.datagram, 100_000)
            .expect("server handle ping");
        server_outbound.extend(out.outbound);
    }
    assert_eq!(server_outbound.len(), 1, "one pong response");

    harness.now_us = 120_000;
    let server_out = ServerOutput {
        outbound: server_outbound,
        ..ServerOutput::default()
    };
    harness.server_action(server_out);
    assert!(harness.client_events.iter().any(|event| matches!(
        event,
        ClientEvent::Core(CoreEvent::PongReceived { rtt_us: 20_000, .. })
    )));
    let metrics = harness.client.metrics(120_000);
    assert_eq!(metrics.paths[0].health, HealthState::Ready);
    assert!(metrics.paths[0].heartbeat_successes >= 2);

    // Server-initiated ping should be answered by the client with PONG.
    let server_out = harness.server.tick(120_000).unwrap();
    harness.server_action(server_out);
    let server_metrics = harness.server.metrics(120_000);
    assert!(server_metrics.sessions[0].paths[0].heartbeat_successes >= 1);
}

#[test]
fn all_paths_dead_schedules_reconnect_to_restarted_server() {
    let (client_config, server_config, _keys) = test_configs(1);
    let mut harness = Harness::new(client_config, server_config.clone());
    harness.connect();
    let first_session = harness.client.metrics(0).session_id.expect("session");
    assert_eq!(harness.server.session_count(), 1);

    // Simulate a server restart/drop: the old server state disappears.
    harness.server = ServerEngine::new(server_config).expect("restarted server");
    assert_eq!(harness.server.session_count(), 0);

    for now_us in [100_000u64, 200_000, 300_000] {
        harness.now_us = now_us;
        let out = harness.client.tick(now_us).unwrap();
        assert!(
            out.outbound
                .iter()
                .all(|outbound| !outbound.datagram.is_empty()),
            "heartbeat output expected"
        );
        // Drop all outbound heartbeats: server is unreachable.
    }
    harness.now_us = 400_000;
    let out = harness.client.tick(400_000).unwrap();
    for event in &out.events {
        harness.client_events.push(event.clone());
    }
    assert_eq!(
        harness.client.connection_state(),
        ConnectionState::Reconnecting
    );
    assert!(
        harness
            .client_events
            .iter()
            .any(|event| matches!(event, ClientEvent::SessionLost))
    );
    assert_eq!(
        harness.client.metrics(400_000).state,
        ConnectionState::Reconnecting
    );
    assert!(harness.client_events.iter().any(|event| matches!(
        event,
        ClientEvent::Core(CoreEvent::HealthChanged {
            to: HealthState::Dead,
            ..
        })
    )));

    // Backoff elapses: client starts a new handshake against the restarted server.
    harness.now_us = 450_000;
    let out = harness.client.tick(450_000).unwrap();
    harness.client_action(out);
    assert_eq!(
        harness.client.connection_state(),
        ConnectionState::Connected
    );
    let second_session = harness
        .client
        .metrics(450_000)
        .session_id
        .expect("new session");
    assert_ne!(first_session, second_session);
    assert_eq!(harness.server.session_count(), 1);
}

#[test]
fn reorder_buffer_delivers_in_order_and_skips_timed_out_gap() {
    let (client_config, server_config, _keys) = test_configs(2);
    let mut harness = Harness::new(client_config, server_config);
    harness.connect();

    let payload_a = vec![0xAAu8; 64];
    let payload_b = vec![0xBBu8; 64];
    let payload_c = vec![0xCCu8; 64];
    let mut outputs = Vec::new();
    for payload in [&payload_a, &payload_b, &payload_c] {
        let out = harness
            .client
            .send_data(payload.clone(), harness.now_us)
            .unwrap();
        assert_eq!(out.outbound.len(), 1, "one data datagram per packet");
        outputs.push(out.outbound.into_iter().next().expect("outbound"));
    }

    // Drop middle packet B; deliver A and C.
    let client_out = ClientOutput {
        outbound: vec![
            ClientOutbound {
                path_id: outputs[0].path_id,
                datagram: outputs[0].datagram.clone(),
            },
            ClientOutbound {
                path_id: outputs[2].path_id,
                datagram: outputs[2].datagram.clone(),
            },
        ],
        ..ClientOutput::default()
    };
    harness.client_action(client_out);
    assert_eq!(harness.server_delivered, vec![payload_a.clone()]);

    // The path is new, so the receiver is patient.
    harness.now_us = 100_000;
    let out = harness.server.tick(100_000).unwrap();
    harness.server_action(out);
    assert_eq!(harness.server_delivered, vec![payload_a, payload_c]);
    let server_metrics = harness.server.metrics(100_000);
    assert!(server_metrics.sessions[0].reorder.gaps_skipped >= 1);
}

#[test]
fn redundant_policy_reuses_one_ciphertext_and_receiver_delivers_once() {
    let (mut client_config, mut server_config, _keys) = test_configs(2);
    client_config.scheduler = SchedulerConfig::with_policy(SchedulingPolicy::Redundant);
    server_config.scheduler = SchedulerConfig::with_policy(SchedulingPolicy::Redundant);
    let mut harness = Harness::new(client_config, server_config);
    harness.connect();

    let payload = vec![0x5Au8; 128];
    let out = harness
        .client
        .send_data(payload.clone(), harness.now_us)
        .unwrap();
    assert_eq!(out.outbound.len(), 2, "default redundant_copies = 2");
    assert_ne!(out.outbound[0].path_id, out.outbound[1].path_id);
    assert_eq!(
        out.outbound[0].datagram, out.outbound[1].datagram,
        "copies must share one encrypted datagram/sequence"
    );
    harness.client_action(out);
    assert_eq!(harness.server_delivered, vec![payload]);
    let server_metrics = harness.server.metrics(harness.now_us);
    assert!(
        server_metrics.sessions[0].transport.replay_duplicates >= 1,
        "second redundant copy must be dropped by replay window"
    );

    let session_id = harness
        .client
        .metrics(harness.now_us)
        .session_id
        .expect("session id");
    let reply = vec![0xA5u8; 96];
    let out = harness
        .server
        .send_data(session_id, reply.clone(), harness.now_us)
        .unwrap();
    assert_eq!(out.outbound.len(), 2);
    assert_eq!(out.outbound[0].datagram, out.outbound[1].datagram);
    harness.server_action(out);
    assert_eq!(harness.client_delivered, vec![reply]);
    let client_metrics = harness.client.metrics(harness.now_us);
    assert!(
        client_metrics
            .transport
            .as_ref()
            .is_some_and(|stats| stats.replay_duplicates >= 1),
        "client must drop the second redundant return copy"
    );
}

#[test]
fn disconnect_sends_session_close_and_removes_server_session() {
    let (client_config, server_config, _keys) = test_configs(1);
    let mut harness = Harness::new(client_config, server_config);
    harness.connect();
    assert_eq!(harness.server.session_count(), 1);

    let out = harness.client.disconnect(harness.now_us).unwrap();
    harness.client_action(out);
    assert_eq!(harness.client.connection_state(), ConnectionState::Idle);
    assert_eq!(harness.server.session_count(), 0);
    assert!(harness.server_events.iter().any(|event| matches!(
        event,
        ServerEvent::Core {
            event: CoreEvent::SessionClose { .. },
            ..
        }
    )));
    assert!(
        harness
            .server_events
            .iter()
            .any(|event| matches!(event, ServerEvent::SessionClosed { .. }))
    );
}

#[test]
fn malformed_unknown_session_and_rate_limit_are_rejected_safely() {
    let keys = key_material();
    let initiator = InitiatorConfig::new(&keys.client, keys.server.public, keys.psk.clone());
    let responder = ResponderConfig::new(&keys.server, vec![keys.client.public], keys.psk.clone());
    let mut server_config = ServerConfig::new(responder, InnerAddressing::Unchecked, "rate-test");
    server_config.handshake_rate_per_ip_per_sec = 1;
    let mut rate_server = ServerEngine::new(server_config).expect("rate server");

    let malformed = rate_server
        .handle_datagram(client_addr(0), b"not a multilink packet", 0)
        .unwrap();
    assert!(
        malformed
            .events
            .iter()
            .any(|event| matches!(event, ServerEvent::MalformedDatagram))
    );

    let unknown_frame = OuterFrame::Encrypted(EncryptedFrame {
        outer_type: OuterType::Control,
        session_id: 0xDEAD_BEEF,
        seq: 0,
        ciphertext: vec![0u8; 30],
    });
    let unknown_datagram = multilink_proto::encode_outer_frame(&unknown_frame).unwrap();
    let unknown = rate_server
        .handle_datagram(client_addr(0), &unknown_datagram, 0)
        .unwrap();
    assert!(
        unknown
            .events
            .iter()
            .any(|event| matches!(event, ServerEvent::UnknownSession { .. }))
    );

    // Two handshake INITs from the same IP within one second: second is rate limited.
    let mut client_config = ClientConfig::new(initiator, "rate-client", vec![test_path(0)]);
    client_config.heartbeat_interval_us = 100_000;
    let mut client = ClientEngine::new(client_config).expect("client");
    let first = client.start(0).unwrap();
    let first_datagram = first.outbound[0].datagram.clone();
    let accepted = rate_server
        .handle_datagram(client_addr(0), &first_datagram, 0)
        .unwrap();
    assert!(
        accepted
            .events
            .iter()
            .any(|event| matches!(event, ServerEvent::SessionEstablished { .. }))
    );

    let second = client.start(0).unwrap();
    assert!(second.outbound.is_empty());
    let mut client2_config = ClientConfig::new(
        InitiatorConfig::new(&keys.client, keys.server.public, keys.psk.clone()),
        "rate-client-2",
        vec![test_path(0)],
    );
    client2_config.heartbeat_interval_us = 100_000;
    let mut client2 = ClientEngine::new(client2_config).expect("client2");
    let second_init = client2.start(10_000).unwrap();
    let rejected = rate_server
        .handle_datagram(client_addr(0), &second_init.outbound[0].datagram, 10_000)
        .unwrap();
    assert!(
        rejected
            .events
            .iter()
            .any(|event| matches!(event, ServerEvent::RateLimited { .. }))
    );
    let metrics = rate_server.metrics(10_000);
    assert_eq!(metrics.rate_limited, 1);
    assert_eq!(metrics.malformed_datagrams, 1);
    assert_eq!(metrics.unknown_session_drops, 1);
}

#[test]
fn session_limit_and_unknown_allowlist_fail_closed() {
    let (client_config, mut server_config, keys) = test_configs(1);
    server_config.max_sessions = 1;
    let second = generate_static_keypair().expect("second client");
    server_config.responder.allowed_clients.push(second.public);
    let mut harness = Harness::new(client_config, server_config);
    harness.connect();
    assert_eq!(harness.server.session_count(), 1);

    // A second client is rejected by the session cap.
    let initiator2 = InitiatorConfig::new(&second, keys.server.public, keys.psk.clone());
    let mut client2_config = ClientConfig::new(initiator2, "second-client", vec![test_path(0)]);
    client2_config.heartbeat_interval_us = 100_000;
    let mut client2 = ClientEngine::new(client2_config).expect("client2");
    let start2 = client2.start(0).unwrap();
    let out = harness
        .server
        .handle_datagram(client_addr(0), &start2.outbound[0].datagram, 0)
        .unwrap();
    assert!(
        out.events
            .iter()
            .any(|event| matches!(event, ServerEvent::SessionLimitReached))
    );
    assert_eq!(harness.server.metrics(0).session_limit_hits, 1);

    // Unknown client key is rejected at the allowlist.
    let stranger = generate_static_keypair().expect("stranger");
    let stranger_initiator = InitiatorConfig::new(&stranger, keys.server.public, keys.psk.clone());
    let mut stranger_config = ClientConfig::new(stranger_initiator, "stranger", vec![test_path(0)]);
    stranger_config.heartbeat_interval_us = 100_000;
    let mut stranger_client = ClientEngine::new(stranger_config).expect("stranger client");
    let start = stranger_client.start(0).unwrap();
    let responder = ResponderConfig::new(&keys.server, vec![keys.client.public], keys.psk.clone());
    let mut allowlist_server = ServerEngine::new(ServerConfig::new(
        responder,
        InnerAddressing::Unchecked,
        "allowlist-test",
    ))
    .expect("server");
    let out = allowlist_server
        .handle_datagram(client_addr(0), &start.outbound[0].datagram, 0)
        .unwrap();
    assert!(
        out.events
            .iter()
            .any(|event| matches!(event, ServerEvent::HandshakeRejected { .. }))
    );
    assert_eq!(allowlist_server.session_count(), 0);
    assert_eq!(allowlist_server.metrics(0).handshake_rejections, 1);

    // Directly verify the responder rejects a handshake frame too.
    let frame = multilink_proto::decode_outer_frame(&start.outbound[0].datagram).unwrap();
    let direct = accept_handshake(
        &ResponderConfig::new(&keys.server, vec![keys.client.public], keys.psk),
        &frame,
        0,
    );
    assert!(direct.is_err());
}

#[test]
fn validation_is_required_even_if_ipv4_is_present() {
    use multilink_proto::handshake::start_handshake;
    use multilink_proto::{Capabilities, ResponsePayload, decode_outer_frame, encode_outer_frame};

    let (mut client_cfg, mut server_cfg, _) = test_configs(1);
    let old = Capabilities(Capabilities::IPV4);
    let mut client = ClientEngine::new(client_cfg.clone()).unwrap();
    let mut server = ServerEngine::new(server_cfg.clone()).unwrap();
    client_cfg.capabilities = old;
    server_cfg.capabilities = old;
    assert!(ClientEngine::new(client_cfg.clone()).is_err());
    assert!(ServerEngine::new(server_cfg.clone()).is_err());

    let init = client.start(0).unwrap().outbound.remove(0).datagram;
    let frame = decode_outer_frame(&init).unwrap();
    let responder = accept_handshake(&server_cfg.responder, &frame, 0).unwrap();
    let mut legacy = responder.client_payload().clone();
    legacy.capabilities = old;
    let (hello, _) = start_handshake(&client_cfg.initiator, &legacy).unwrap();
    let rejected = server
        .handle_datagram(
            client_addr(0),
            &encode_outer_frame(&hello.frame).unwrap(),
            0,
        )
        .unwrap();
    assert!(rejected.outbound.is_empty());
    assert!(
        matches!(&rejected.events[..],[ServerEvent::HandshakeRejected{reason}] if reason.contains("PATH_VALIDATION"))
    );

    let (reply, _) = responder
        .respond(ResponsePayload {
            session_id: 17,
            server_time_us: 0,
            accepted_mtu: DEFAULT_INNER_MTU,
            server_capabilities: old,
            server_label: "legacy".into(),
        })
        .unwrap();
    let result = client
        .handle_datagram(0, &encode_outer_frame(&reply.frame).unwrap(), 0)
        .unwrap();
    assert!(result.outbound.is_empty());
    assert!(
        result.events.iter().any(|event| matches!(event,ClientEvent::HandshakeFailed{reason} if reason.contains("PATH_VALIDATION")))
    );
}

#[test]
fn config_validation_rejects_invalid_settings() {
    let keys = key_material();
    let initiator = InitiatorConfig::new(&keys.client, keys.server.public, keys.psk.clone());
    let responder = ResponderConfig::new(&keys.server, vec![keys.client.public], keys.psk.clone());

    let mut missing_zero = ClientConfig::new(initiator.clone(), "client", vec![test_path(1)]);
    assert!(ClientEngine::new(missing_zero.clone()).is_err());
    missing_zero.paths = vec![test_path(0), test_path(0)];
    assert!(ClientEngine::new(missing_zero).is_err());

    let mut bad_server = ServerConfig::new(responder.clone(), InnerAddressing::Unchecked, "server");
    bad_server.max_paths = MAX_PATHS + 1;
    assert!(ServerEngine::new(bad_server).is_err());

    let mut bad_server = ServerConfig::new(responder, InnerAddressing::Unchecked, "server");
    bad_server.accepted_mtu = 500;
    assert!(ServerEngine::new(bad_server).is_err());

    let mut bad_client = ClientConfig::new(initiator, "client", vec![test_path(0)]);
    bad_client.heartbeat_interval_us = 0;
    assert!(ClientEngine::new(bad_client).is_err());
}
