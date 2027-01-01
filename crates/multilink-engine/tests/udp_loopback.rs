//! Real UDP loopback integration tests (non-privileged, loopback only).
//!
//! These tests use real `std::net::UdpSocket` sockets and the real engine over
//! kernel loopback. They are labeled local loopback tests; WSL2/independent
//! path behavior is not implied.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use multilink_engine::{
    ClientConfig, ClientEngine, ClientEvent, ClientPathConfig, ClientUdpPoll, ConnectionState,
    CoreEvent, InnerAddressing, ServerConfig, ServerEngine, ServerEvent, ServerUdpPoll, UdpClient,
    UdpServer,
};
use multilink_proto::{
    DEFAULT_INNER_MTU, InitiatorConfig, PathAckStatus, Psk, ResponderConfig,
    generate_static_keypair,
};

fn mapped_ipv4(octets: [u8; 4]) -> [u8; 16] {
    let mut out = [0u8; 16];
    out[10] = 0xff;
    out[11] = 0xff;
    out[12..].copy_from_slice(&octets);
    out
}

fn test_path(path_id: u8) -> ClientPathConfig {
    ClientPathConfig::new(path_id, 100_000_000, 10_000).with_link(
        u32::from(path_id) + 1,
        mapped_ipv4([10, 77, 0, 2]),
        DEFAULT_INNER_MTU,
        format!("udp-path-{path_id}"),
    )
}

fn test_configs(path_count: u8) -> (ClientConfig, ServerConfig) {
    let client = generate_static_keypair().expect("client key");
    let server = generate_static_keypair().expect("server key");
    let psk = Psk::from_bytes([0x6Bu8; 32]);
    let initiator = InitiatorConfig::new(&client, server.public, psk.clone());
    let responder = ResponderConfig::new(&server, vec![client.public], psk);
    let paths = (0..path_count).map(test_path).collect();
    let mut client_config = ClientConfig::new(initiator, "udp-client", paths);
    client_config.heartbeat_interval_us = 100_000;
    client_config.dead_probe_interval_us = 200_000;
    let mut server_config = ServerConfig::new(responder, InnerAddressing::Unchecked, "udp-server");
    server_config.heartbeat_interval_us = 100_000;
    server_config.dead_probe_interval_us = 200_000;
    (client_config, server_config)
}

fn merge_client(poll: ClientUdpPoll, delivered: &mut Vec<Vec<u8>>, events: &mut Vec<ClientEvent>) {
    delivered.extend(poll.delivered);
    events.extend(poll.events);
}

fn merge_server(poll: ServerUdpPoll, delivered: &mut Vec<Vec<u8>>, events: &mut Vec<ServerEvent>) {
    delivered.extend(poll.delivered.into_iter().map(|item| item.payload));
    events.extend(poll.events);
}

#[test]
fn real_udp_loopback_handshake_multi_path_data_heartbeat_and_disconnect() {
    let (client_config, server_config) = test_configs(2);
    let server_engine = ServerEngine::new(server_config).expect("server engine");
    let mut server = UdpServer::bind_loopback(server_engine).expect("bind server");
    let server_addr = server.local_addr().expect("server local addr");
    assert!(server_addr.ip().is_loopback());

    let client_engine = ClientEngine::new(client_config).expect("client engine");
    let mut client = UdpClient::bind_loopback(client_engine, server_addr).expect("bind client");
    let local_addrs = client.local_addrs();
    assert_eq!(local_addrs.len(), 2);
    assert_ne!(local_addrs[&0], local_addrs[&1]);
    assert!(
        local_addrs
            .values()
            .all(|addr| addr.ip() == IpAddr::V4(Ipv4Addr::LOCALHOST))
    );

    let mut client_events = Vec::new();
    let mut server_events = Vec::new();
    let mut client_delivered = Vec::new();
    let mut server_delivered = Vec::new();

    let now_us = 0u64;
    let poll = client.start(now_us).expect("client start");
    merge_client(poll, &mut client_delivered, &mut client_events);

    let mut connected = false;
    for _ in 0..16 {
        let server_poll = server.poll(now_us).expect("server poll");
        merge_server(server_poll, &mut server_delivered, &mut server_events);
        let client_poll = client.poll(now_us).expect("client poll");
        merge_client(client_poll, &mut client_delivered, &mut client_events);
        if client.connection_state() == ConnectionState::Connected {
            let metrics = client.metrics(now_us);
            if metrics.path_acks_received.values().all(|count| *count >= 1)
                && server.session_count() == 1
            {
                connected = true;
                break;
            }
        }
    }
    assert!(connected, "real UDP handshake did not complete");
    assert!(client_delivered.is_empty());
    assert!(server_delivered.is_empty());

    let client_metrics = client.metrics(now_us);
    assert_eq!(client_metrics.state, ConnectionState::Connected);
    assert_eq!(client_metrics.paths.len(), 2);
    for path_id in [0u8, 1] {
        let expected_port = local_addrs[&path_id].port();
        let observed = client_events.iter().any(|event| {
            matches!(
                event,
                ClientEvent::Core(CoreEvent::PathAck {
                    path_id: ack_path,
                    status: PathAckStatus::Accepted,
                    observed_port,
                    ..
                }) if *ack_path == path_id && *observed_port == expected_port
            )
        });
        assert!(
            observed,
            "server should observe path {path_id} local port {expected_port}"
        );
    }
    let server_metrics = server.metrics(now_us);
    assert_eq!(server_metrics.sessions.len(), 1);
    assert_eq!(server_metrics.sessions[0].paths.len(), 2);
    assert_eq!(server_metrics.handshake_accepts, 1);

    // Client -> server encrypted data over real UDP, across both paths.
    let mut expected_forward = Vec::new();
    for index in 0..4u8 {
        let payload = vec![0x40 + index; 160];
        expected_forward.push(payload.clone());
        let poll = client.send_data(payload, now_us).expect("send data");
        merge_client(poll, &mut client_delivered, &mut client_events);
        let server_poll = server.poll(now_us).expect("server poll data");
        merge_server(server_poll, &mut server_delivered, &mut server_events);
    }
    assert_eq!(server_delivered, expected_forward);
    let client_metrics = client.metrics(now_us);
    assert!(
        client_metrics
            .paths
            .iter()
            .all(|path| path.scheduled_packets > 0)
    );

    // Server -> client encrypted return data over real UDP.
    let session_id = client_metrics.session_id.expect("session id");
    let reply = vec![0x7Au8; 200];
    let poll = server
        .send_data(session_id, reply.clone(), now_us)
        .expect("server data");
    merge_server(poll, &mut server_delivered, &mut server_events);
    let client_poll = client.poll(now_us).expect("client poll data");
    merge_client(client_poll, &mut client_delivered, &mut client_events);
    assert_eq!(client_delivered, vec![reply]);

    // Real UDP heartbeat exchange at the next heartbeat interval.
    let heartbeat_now = 100_000u64;
    for _ in 0..3 {
        let server_poll = server.poll(heartbeat_now).expect("server heartbeat");
        merge_server(server_poll, &mut server_delivered, &mut server_events);
        let client_poll = client.poll(heartbeat_now).expect("client heartbeat");
        merge_client(client_poll, &mut client_delivered, &mut client_events);
    }
    let client_metrics = client.metrics(heartbeat_now);
    assert_eq!(client_metrics.state, ConnectionState::Connected);
    assert!(
        client_metrics
            .paths
            .iter()
            .all(|path| path.heartbeat_successes >= 1),
        "client paths should have heartbeat successes: {:?}",
        client_metrics.paths
    );
    let server_metrics = server.metrics(heartbeat_now);
    assert!(
        server_metrics.sessions[0]
            .paths
            .iter()
            .all(|path| path.heartbeat_successes >= 1),
        "server paths should have heartbeat successes: {:?}",
        server_metrics.sessions[0].paths
    );
    assert!(
        client_metrics
            .transport
            .as_ref()
            .is_some_and(|t| t.sent > 0)
    );
    assert!(server_metrics.sessions[0].transport.received > 0);

    // Graceful disconnect over real UDP removes server session state.
    let poll = client.disconnect(heartbeat_now).expect("disconnect");
    merge_client(poll, &mut client_delivered, &mut client_events);
    let server_poll = server.poll(heartbeat_now).expect("server close");
    merge_server(server_poll, &mut server_delivered, &mut server_events);
    let client_poll = client.poll(heartbeat_now).expect("client final poll");
    merge_client(client_poll, &mut client_delivered, &mut client_events);
    assert_eq!(client.connection_state(), ConnectionState::Idle);
    assert_eq!(server.session_count(), 0);
    assert!(server_events.iter().any(|event| matches!(
        event,
        ServerEvent::Core {
            event: CoreEvent::SessionClose { .. },
            ..
        }
    )));
    assert!(
        server_events
            .iter()
            .any(|event| matches!(event, ServerEvent::SessionClosed { .. }))
    );
}

#[test]
fn udp_client_rejects_missing_or_duplicate_path_sockets() {
    let (client_config, server_config) = test_configs(2);
    let client_engine = ClientEngine::new(client_config.clone()).expect("client engine");
    let server_addr = SocketAddr::from((Ipv4Addr::LOCALHOST, 51_820));
    let socket = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("socket");
    // Missing path 1.
    assert!(UdpClient::from_sockets(client_engine, server_addr, vec![(0, socket)]).is_err());

    let client_engine = ClientEngine::new(client_config).expect("client engine");
    let socket0 = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("socket0");
    let socket0_dup = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("socket0 dup");
    assert!(
        UdpClient::from_sockets(
            client_engine,
            server_addr,
            vec![(0, socket0), (0, socket0_dup)]
        )
        .is_err()
    );

    // A server can be constructed from a caller-provided socket.
    let server_engine = ServerEngine::new(server_config).expect("server engine");
    let server_socket = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("server sock");
    let server = UdpServer::from_socket(server_engine, server_socket).expect("udp server");
    assert!(server.local_addr().expect("addr").ip().is_loopback());
}

#[test]
fn udp_client_poll_reads_buffered_pong_before_evaluating_heartbeat_deadline() {
    let (client_config, server_config) = test_configs(1);
    let mut server =
        UdpServer::bind_loopback(ServerEngine::new(server_config).expect("server")).expect("bind");
    let server_addr = server.local_addr().expect("server addr");
    let mut client = UdpClient::bind_loopback(
        ClientEngine::new(client_config).expect("client"),
        server_addr,
    )
    .expect("bind client");

    let mut now = 0u64;
    client.start(now).expect("start");
    for _ in 0..16 {
        server.poll(now).expect("server poll");
        client.poll(now).expect("client poll");
        if client.connection_state() == ConnectionState::Connected
            && client
                .metrics(now)
                .path_acks_received
                .get(&0)
                .copied()
                .unwrap_or(0)
                >= 1
            && client
                .metrics(now)
                .paths
                .first()
                .is_some_and(|p| p.heartbeat_successes >= 1)
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(client.connection_state(), ConnectionState::Connected);
    let successes_before = client.metrics(now).paths[0].heartbeat_successes;
    assert!(successes_before >= 1);

    // At 100ms heartbeat: client sends PING, server sends PONG back into client's UDP socket.
    now = 100_000;
    client.poll(now).expect("client sends ping");
    for _ in 0..8 {
        server.poll(now).expect("server answers pong");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let (_, sock) = client.sockets().next().expect("client path socket");
    let mut peek_buf = [0u8; 2048];
    for _ in 0..20 {
        if sock.peek(&mut peek_buf).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(
        sock.peek(&mut peek_buf).is_ok(),
        "PONG should be waiting in client UDP socket buffer"
    );

    // Next heartbeat deadline fires while PONG is already waiting in the OS UDP receive buffer.
    // A false heartbeat miss before drain_incoming would wipe heartbeat_successes to 0 before
    // incrementing it back to 1 instead of advancing to successes_before + 1.
    now = 200_000;
    client.poll(now).expect("client poll at deadline");
    let path = &client.metrics(now).paths[0];
    assert_eq!(path.heartbeat_misses, 0);
    assert!(
        path.heartbeat_successes > successes_before,
        "buffered PONG must advance heartbeat_successes ({successes_before} -> {}) instead of resetting via spurious miss",
        path.heartbeat_successes
    );
}

#[test]
fn udp_server_poll_reads_buffered_gap_packet_before_expiring_reorder_timer() {
    let (client_config, server_config) = test_configs(1);
    let mut server =
        UdpServer::bind_loopback(ServerEngine::new(server_config).expect("server")).expect("bind");
    let server_addr = server.local_addr().expect("server addr");

    let relay = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind relay");
    relay.set_nonblocking(true).expect("relay nonblocking");
    let relay_addr = relay.local_addr().expect("relay addr");
    let relay_upstream =
        std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind upstream");
    relay_upstream
        .set_nonblocking(true)
        .expect("upstream nonblocking");

    let mut client = UdpClient::bind_loopback(
        ClientEngine::new(client_config).expect("client"),
        relay_addr,
    )
    .expect("bind client");
    let client_addr = client.local_addrs()[&0];

    let pump_relay = |hold_data: bool, held: &mut Vec<Vec<u8>>| {
        let mut buf = [0u8; 65_536];
        while let Ok((len, _)) = relay.recv_from(&mut buf) {
            let pkt = buf[..len].to_vec();
            let is_data = pkt.len() >= 4 && pkt[0] == b'M' && pkt[1] == b'L' && pkt[3] == 4;
            if hold_data && is_data {
                held.push(pkt);
            } else {
                relay_upstream.send_to(&pkt, server_addr).unwrap();
            }
        }
        while let Ok((len, _)) = relay_upstream.recv_from(&mut buf) {
            relay.send_to(&buf[..len], client_addr).unwrap();
        }
    };

    let mut now = 0u64;
    let mut held = Vec::new();
    client.start(now).expect("start");
    for _ in 0..24 {
        pump_relay(false, &mut held);
        server.poll(now).unwrap();
        pump_relay(false, &mut held);
        client.poll(now).unwrap();
        if client.connection_state() == ConnectionState::Connected
            && client
                .metrics(now)
                .path_acks_received
                .get(&0)
                .copied()
                .unwrap_or(0)
                >= 1
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(client.connection_state(), ConnectionState::Connected);

    // Deliver warmup packet 0 so server ReorderBuffer initializes.
    now = 10_000;
    client.send_data(vec![0xAA; 64], now).unwrap();
    pump_relay(false, &mut held);
    assert_eq!(server.poll(now).unwrap().delivered.len(), 1);

    // Hold packets 1 and 2, then forward packet 2 first to open gap 1 at now = 10_000.
    client.send_data(vec![0xBB; 64], now).unwrap();
    client.send_data(vec![0xCC; 64], now).unwrap();
    pump_relay(true, &mut held);
    assert_eq!(held.len(), 2);
    let pkt1 = held.remove(0);
    let pkt2 = held.remove(0);

    relay_upstream.send_to(&pkt2, server_addr).unwrap();
    assert!(server.poll(now).unwrap().delivered.is_empty());

    // Now send gap-filling pkt1 into server's UDP socket BEFORE advancing past the 5ms timeout.
    relay_upstream.send_to(&pkt1, server_addr).unwrap();
    let mut peek_buf = [0u8; 2048];
    for _ in 0..20 {
        if server.socket().peek(&mut peek_buf).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(
        server.socket().peek(&mut peek_buf).is_ok(),
        "gap-filling packet should wait in server UDP socket buffer"
    );

    // Poll well past the NEW_PATH_WAIT_US (100ms) reorder timeout; buffered pkt1 must be
    // drained before expiring the gap.
    now = 125_000;
    let poll = server.poll(now).unwrap();
    let payloads: Vec<Vec<u8>> = poll.delivered.into_iter().map(|d| d.payload).collect();
    assert_eq!(payloads, vec![vec![0xBB; 64], vec![0xCC; 64]]);
    let reorder = &server.metrics(now).sessions[0].reorder;
    assert_eq!(reorder.gaps_skipped, 0);
    assert_eq!(reorder.late_packets, 0);
}
