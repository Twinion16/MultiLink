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
