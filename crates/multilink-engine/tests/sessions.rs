//! Session limits, replacement, expiry and handshake paths.

mod common;

use std::net::SocketAddr;

use common::{Link, Net, SECOND, configs, path};
use multilink_engine::{
    ClientConfig, ClientEngine, ClientEvent, ConnectionState, EngineError, ServerEngine,
    ServerEvent,
};
use multilink_proto::{InitiatorConfig, Psk, generate_static_keypair};

const T0: u64 = 1_000 * SECOND;

fn addr(port: u16) -> SocketAddr {
    SocketAddr::from(([10, 0, 0, 1], port))
}

/// One client reached over a lossless link without delay.
struct Peer {
    engine: ClientEngine,
    port: u16,
}

impl Peer {
    /// Log in without sending anything on the new session.
    fn log_in(config: &ClientConfig, port: u16, server: &mut ServerEngine, now: u64) -> Self {
        let mut engine = ClientEngine::new(config.clone()).unwrap();
        let init = engine.start(now).unwrap().outbound.remove(0).datagram;
        for reply in server
            .handle_datagram(addr(port), &init, now)
            .unwrap()
            .outbound
        {
            engine.handle_datagram(0, &reply.datagram, now).unwrap();
        }
        Self { engine, port }
    }

    /// Advance the client and exchange everything it sends.
    fn talk(&mut self, server: &mut ServerEngine, now: u64) {
        let mut pending = self.engine.tick(now).unwrap().outbound;
        while let Some(sent) = pending.pop() {
            let output = server
                .handle_datagram(addr(self.port), &sent.datagram, now)
                .unwrap();
            for reply in output.outbound {
                let output = self
                    .engine
                    .handle_datagram(sent.path_id, &reply.datagram, now)
                    .unwrap();
                pending.extend(output.outbound);
            }
        }
    }

    fn session(&mut self, now: u64) -> u64 {
        self.engine.metrics(now).session_id.unwrap()
    }
}

fn second_client(
    server: &mut multilink_engine::ServerConfig,
    first: &ClientConfig,
) -> ClientConfig {
    let key = generate_static_keypair().unwrap();
    server.responder.allowed_clients.push(key.public);
    let mut config = first.clone();
    config.initiator = InitiatorConfig::new(
        &key,
        first.initiator.remote_public_key,
        Psk::from_bytes([7; 32]),
    );
    config
}

fn hello(peer: &mut Peer, now: u64) -> Vec<u8> {
    peer.engine.tick(now).unwrap().outbound.remove(0).datagram
}

fn answer(peer: &mut Peer, challenge: &[u8], now: u64) -> Vec<u8> {
    let mut result = peer.engine.handle_datagram(0, challenge, now).unwrap();
    assert_eq!(result.outbound.len(), 1);
    let response = result.outbound.remove(0).datagram;
    assert_eq!(response.len(), 58);
    response
}

#[test]
fn validation_requires_the_exact_address_and_does_not_refresh_a_pending_login() {
    let (mut client, config) = configs(vec![path(0, 10, 20)]);
    client.heartbeat_interval_us = 3 * SECOND;
    let mut server = ServerEngine::new(config).unwrap();
    let mut peer = Peer::log_in(&client, 1, &mut server, T0);
    let at = T0 + SECOND;
    let first = hello(&mut peer, at);
    let challenge = server
        .handle_datagram(addr(1), &first, at)
        .unwrap()
        .outbound
        .remove(0);
    assert_eq!(challenge.datagram.len(), 58);
    let response = answer(&mut peer, &challenge.datagram, at);
    assert!(
        server
            .handle_datagram(addr(2), &response, at)
            .unwrap()
            .outbound
            .is_empty()
    );
    assert!(server.metrics(at).sessions[0].paths.is_empty());
    let late = T0 + 6 * SECOND;
    let next = hello(&mut peer, late);
    assert_eq!(
        server
            .handle_datagram(addr(1), &next, late)
            .unwrap()
            .outbound[0]
            .datagram
            .len(),
        58
    );
    server.tick(T0 + 10 * SECOND).unwrap();
    assert_eq!(server.session_count(), 0);
}

#[test]
fn a_lost_setup_message_recovers_on_the_next_hello() {
    for lost in 0..4 {
        let (client, settings) = configs(vec![path(0, 10, 20)]);
        let mut server = ServerEngine::new(settings).unwrap();
        let mut engine = ClientEngine::new(client).unwrap();
        let init = engine.start(T0).unwrap().outbound.remove(0);
        let reply = server
            .handle_datagram(addr(1), &init.datagram, T0)
            .unwrap()
            .outbound
            .remove(0);
        let sent = engine
            .handle_datagram(0, &reply.datagram, T0)
            .unwrap()
            .outbound
            .remove(0);
        // Drop exactly one of HELLO, CHALLENGE, RESPONSE, ACK.
        if lost >= 1 {
            let challenge = server
                .handle_datagram(addr(1), &sent.datagram, T0)
                .unwrap()
                .outbound
                .remove(0);
            if lost >= 2 {
                let reply = engine
                    .handle_datagram(0, &challenge.datagram, T0)
                    .unwrap()
                    .outbound
                    .remove(0);
                if lost == 3 {
                    let ack = server
                        .handle_datagram(addr(1), &reply.datagram, T0)
                        .unwrap();
                    assert_eq!(ack.outbound[0].datagram.len(), 80);
                }
            }
        }
        assert!(engine.metrics(T0).paths.is_empty());
        let mut peer = Peer { engine, port: 1 };
        let now = T0 + 250_000;
        peer.talk(&mut server, now);
        assert_eq!(peer.engine.metrics(now).paths.len(), 1, "lost hop {lost}");
        assert_eq!(server.metrics(now).sessions[0].paths.len(), 1);
        for second in 1..=4 {
            let at = T0 + SECOND * second;
            peer.talk(&mut server, at);
            for probe in server.tick(at).unwrap().outbound {
                let result = peer.engine.handle_datagram(0, &probe.datagram, at).unwrap();
                for sent in result.outbound {
                    server.handle_datagram(addr(1), &sent.datagram, at).unwrap();
                }
            }
            assert_eq!(
                peer.engine.metrics(at).paths[0].loss_ppm,
                0,
                "lost hop {lost}"
            );
            assert_eq!(
                server.metrics(at).sessions[0].paths[0].loss_ppm,
                0,
                "lost hop {lost}"
            );
        }
    }
}

#[test]
fn a_refusal_after_registration_gives_the_remaining_paths_three_heartbeats() {
    use multilink_proto::{
        Body, InnerPacket, PathAck, PathAckStatus, ResponsePayload, TransportSession,
        decode_outer_frame, encode_outer_frame, handshake::accept_handshake,
    };
    for status in [PathAckStatus::Mtu, PathAckStatus::PathLimit] {
        let (config, server) = configs(vec![path(0, 10, 20)]);
        let interval = config.heartbeat_interval_us;
        let mut client = ClientEngine::new(config).unwrap();
        let init = client.start(T0).unwrap().outbound.remove(0);
        let frame = decode_outer_frame(&init.datagram).unwrap();
        let login = accept_handshake(&server.responder, &frame, T0).unwrap();
        let (reply, established) = login
            .respond(ResponsePayload {
                session_id: 1,
                server_time_us: T0,
                accepted_mtu: server.accepted_mtu,
                server_capabilities: server.capabilities,
                server_label: server.server_label,
            })
            .unwrap();
        client
            .handle_datagram(0, &encode_outer_frame(&reply.frame).unwrap(), T0)
            .unwrap();
        let mut transport = TransportSession::from_established(established);
        let mut ack = |client: &mut ClientEngine, status, now| {
            let body = Body::PathAck(PathAck {
                path_id: 0,
                status,
                observed_ip: [0; 16],
                observed_port: 1,
                server_mtu: server.accepted_mtu,
                server_time_us: now,
            });
            let data = transport.send(&InnerPacket::new(0, now, body)).unwrap();
            client.handle_datagram(0, &data, now).unwrap();
        };
        ack(&mut client, PathAckStatus::Accepted, T0);
        assert_eq!(client.metrics(T0).paths.len(), 1);
        let lost = T0 + 5 * interval;
        ack(&mut client, status, lost);
        assert!(client.metrics(lost).paths.is_empty());
        ack(&mut client, status, lost + interval);
        let deadline = lost + 3 * interval;
        assert!(
            client
                .tick(deadline - 1)
                .unwrap()
                .events
                .iter()
                .all(|event| !matches!(event, ClientEvent::SessionLost))
        );
        assert!(
            client
                .tick(deadline)
                .unwrap()
                .events
                .iter()
                .any(|event| matches!(event, ClientEvent::SessionLost))
        );
    }
}

#[test]
fn setup_stops_at_three_heartbeats_even_without_auto_reconnect() {
    let (mut client, settings) = configs(vec![path(0, 10, 20)]);
    client.reconnect_enabled = false;
    let deadline = T0 + 3 * client.heartbeat_interval_us;
    let mut server = ServerEngine::new(settings).unwrap();
    let mut peer = Peer::log_in(&client, 1, &mut server, T0);
    let sent = peer.engine.tick(deadline - 1).unwrap();
    assert!(!sent.outbound.is_empty());
    let expired = peer.engine.tick(deadline).unwrap();
    assert!(expired.outbound.is_empty());
    assert!(
        expired
            .events
            .iter()
            .any(|e| matches!(e, ClientEvent::SessionLost))
    );
    assert!(peer.engine.metrics(deadline).session_id.is_none());
}

#[test]
fn only_a_newer_hello_from_the_same_source_can_retry_and_expiry_requires_fresh_proof() {
    let (mut client, config) = configs(vec![path(0, 10, 20)]);
    client.heartbeat_interval_us = 3 * SECOND;
    let mut server = ServerEngine::new(config).unwrap();
    let mut peer = Peer::log_in(&client, 1, &mut server, T0);
    let path = &client.paths[0];
    let mut retry = |source, elapsed| {
        let now = T0 + elapsed;
        peer.engine
            .move_path(0, path.if_index, path.local_ip, path.mtu, now)
            .unwrap();
        let sent = hello(&mut peer, now);
        let result = server.handle_datagram(addr(source), &sent, now).unwrap();
        assert!(
            result
                .outbound
                .iter()
                .map(|out| out.datagram.len())
                .sum::<usize>()
                <= 3 * sent.len()
        );
        result.outbound
    };
    let first = retry(1, 0).remove(0);
    assert!(retry(1, 249_999).is_empty());
    assert!(retry(2, 250_000).is_empty());
    let again = retry(1, 250_000).remove(0);
    let fresh = retry(1, 5 * SECOND).remove(0);
    let stale = answer(&mut peer, &first.datagram, T0 + 5 * SECOND);
    let duplicate = answer(&mut peer, &again.datagram, T0 + 5 * SECOND);
    let current = answer(&mut peer, &fresh.datagram, T0 + 5 * SECOND);
    for response in [stale, duplicate] {
        assert!(
            server
                .handle_datagram(addr(1), &response, T0 + 5 * SECOND)
                .unwrap()
                .outbound
                .is_empty()
        );
    }
    let ack = server
        .handle_datagram(addr(1), &current, T0 + 5 * SECOND)
        .unwrap();
    assert_eq!(ack.outbound[0].datagram.len(), 80);
}

#[test]
fn a_pending_path_close_invalidates_its_proof() {
    let (client, config) = configs(vec![path(0, 10, 20), path(1, 10, 20)]);
    let mut server = ServerEngine::new(config).unwrap();
    let mut peer = Peer::log_in(&client, 1, &mut server, T0);
    let sent = hello(&mut peer, T0 + SECOND);
    let challenge = server
        .handle_datagram(addr(1), &sent, T0 + SECOND)
        .unwrap()
        .outbound
        .remove(0);
    let reply = answer(&mut peer, &challenge.datagram, T0 + SECOND);
    let close = peer
        .engine
        .close_path(0, T0 + SECOND)
        .unwrap()
        .outbound
        .remove(0);
    server
        .handle_datagram(addr(1), &close.datagram, T0 + SECOND)
        .unwrap();
    assert!(
        server
            .handle_datagram(addr(1), &reply, T0 + SECOND)
            .unwrap()
            .outbound
            .is_empty()
    );
    assert!(server.metrics(T0 + SECOND).sessions[0].paths.is_empty());
}

#[test]
fn copied_hello_cannot_redirect_an_established_path() {
    let (client, config) = configs(vec![path(0, 10, 20)]);
    let mut server = ServerEngine::new(config).unwrap();
    let mut peer = Peer::log_in(&client, 1, &mut server, T0);
    peer.talk(&mut server, T0 + SECOND);
    let now = T0 + 2 * SECOND;
    let path = &client.paths[0];
    peer.engine
        .move_path(0, path.if_index, path.local_ip, path.mtu, now)
        .unwrap();
    let refresh = hello(&mut peer, now);
    let proof = server.handle_datagram(addr(2), &refresh, now).unwrap();
    assert_eq!(proof.outbound[0].datagram.len(), 58);
    assert!(
        server
            .handle_datagram(addr(1), &refresh, now)
            .unwrap()
            .outbound
            .is_empty()
    );
    let id = peer.session(now);
    let sent = server.send_data(id, vec![3; 100], now).unwrap();
    assert_eq!(sent.outbound[0].destination, addr(1));
    let retry = hello(&mut peer, now + 250_000);
    let ack = server
        .handle_datagram(addr(1), &retry, now + 250_000)
        .unwrap();
    assert_eq!(ack.outbound[0].datagram.len(), 80);
}

/// Drive the authenticated controls directly so the test can vary the token,
/// MTU and path ID independently of the normal client's checks.
#[test]
fn refused_controls_fill_sequence_gaps_without_registering_the_sender() {
    use multilink_proto::handshake::start_handshake;
    use multilink_proto::{
        Body, DEFAULT_INNER_MTU, InitPayload, InnerPacket, PROTOCOL_VERSION_U16, PathHello,
        PathResponse, TransportSession, decode_outer_frame, encode_outer_frame,
    };
    let (client, mut settings) = configs(vec![path(0, 10, 20)]);
    settings.max_paths = 1;
    settings.accepted_mtu = DEFAULT_INNER_MTU;
    let mut server = ServerEngine::new(settings).unwrap();
    let init = InitPayload {
        timestamp_us: T0,
        client_nonce: [3; 16],
        proto_version: PROTOCOL_VERSION_U16,
        capabilities: client.capabilities,
        client_label: client.client_label,
    };
    let (login, pending) = start_handshake(&client.initiator, &init).unwrap();
    let reply = server
        .handle_datagram(addr(1), &encode_outer_frame(&login.frame).unwrap(), T0)
        .unwrap()
        .outbound
        .remove(0);
    let session = pending
        .finish(&decode_outer_frame(&reply.datagram).unwrap(), T0)
        .unwrap();
    let mut wire = TransportSession::from_established(session);
    let introduce = |id, mtu| {
        Body::PathHello(PathHello {
            path_id: id,
            if_index: 1,
            local_ip: [0; 16],
            mtu,
            label: String::new(),
        })
    };
    let excessive = wire
        .send(&InnerPacket::new(
            0,
            T0,
            introduce(0, DEFAULT_INNER_MTU + 1),
        ))
        .unwrap();
    let rejected = server.handle_datagram(addr(1), &excessive, T0).unwrap();
    assert_eq!(rejected.outbound.len(), 1);
    assert_eq!(rejected.outbound[0].datagram.len(), 80);
    assert!(server.metrics(T0).sessions[0].paths.is_empty());
    let first = wire
        .send(&InnerPacket::new(0, T0, introduce(0, DEFAULT_INNER_MTU)))
        .unwrap();
    let challenge = server
        .handle_datagram(addr(1), &first, T0)
        .unwrap()
        .outbound
        .remove(0);
    let Body::PathChallenge(proof) = wire.receive(&challenge.datagram).unwrap().packet.body else {
        panic!("proof required")
    };
    let mut wrong = proof.token;
    wrong[0] ^= 1;
    for (path_id, token) in [(0, wrong), (1, proof.token)] {
        let body = Body::PathResponse(PathResponse { token });
        let packet = wire.send(&InnerPacket::new(path_id, T0, body)).unwrap();
        let refused = server.handle_datagram(addr(1), &packet, T0).unwrap();
        assert!(refused.outbound.is_empty() && refused.events.is_empty());
        assert!(server.metrics(T0).sessions[0].paths.is_empty());
    }
    let reply = wire
        .send(&InnerPacket::new(
            0,
            T0,
            Body::PathResponse(PathResponse { token: proof.token }),
        ))
        .unwrap();
    let accepted = server.handle_datagram(addr(1), &reply, T0).unwrap();
    assert_eq!(accepted.outbound[0].datagram.len(), 80);
    for value in [1, 2] {
        let packet = wire
            .send(&InnerPacket::new(0, T0, Body::Data(vec![value; 100])))
            .unwrap();
        let delivered = server.handle_datagram(addr(1), &packet, T0).unwrap();
        assert_eq!(delivered.delivered[0].payload, vec![value; 100]);
        let full = wire
            .send(&InnerPacket::new(1, T0, introduce(1, DEFAULT_INNER_MTU)))
            .unwrap();
        let denied = server.handle_datagram(addr(2), &full, T0).unwrap();
        assert_eq!(denied.outbound.len(), 1);
        assert_eq!(denied.outbound[0].datagram.len(), 80);
        assert_eq!(server.metrics(T0).sessions[0].paths.len(), 1);
    }
}

#[test]
fn new_login_replaces_the_old_session_after_its_first_validated_path() {
    let (client, server) = configs(vec![path(0, 10, 20)]);
    let mut server = ServerEngine::new(server).unwrap();
    let mut old = Peer::log_in(&client, 1, &mut server, T0);
    old.talk(&mut server, T0 + SECOND);
    let old_id = old.session(T0);

    let mut new = Peer::log_in(&client, 2, &mut server, T0 + 2 * SECOND);
    let new_id = new.session(T0);
    assert!(server.session_ids().contains(&old_id), "not confirmed yet");
    let now = T0 + 3 * SECOND;
    let first = hello(&mut new, now);
    let pending = server.handle_datagram(addr(2), &first, now).unwrap();
    assert_eq!(pending.outbound[0].datagram.len(), 58);
    assert!(server.session_ids().contains(&old_id));
    let reply = answer(&mut new, &pending.outbound[0].datagram, now);
    let validated = server.handle_datagram(addr(2), &reply, now).unwrap();
    assert_eq!(validated.outbound[0].datagram.len(), 80);
    assert_eq!(server.session_ids(), [new_id]);
}

#[test]
fn one_client_cannot_use_up_the_session_limit() {
    let (client, mut server) = configs(vec![path(0, 10, 20)]);
    server.max_sessions = 2;
    let other = second_client(&mut server, &client);
    let third = second_client(&mut server, &client);
    let mut server = ServerEngine::new(server).unwrap();
    for login in 1..=16_u16 {
        let now = T0 + u64::from(login) * SECOND;
        Peer::log_in(&client, login, &mut server, now).talk(&mut server, now + SECOND / 2);
    }
    assert_eq!(server.session_count(), 1);
    let now = T0 + 20 * SECOND;
    let mut other = Peer::log_in(&other, 50, &mut server, now);
    assert_eq!(other.engine.connection_state(), ConnectionState::Connected);
    other.talk(&mut server, now + SECOND / 2);
    let third = Peer::log_in(&third, 51, &mut server, now);
    assert_eq!(
        third.engine.connection_state(),
        ConnectionState::Handshaking
    );
}

#[test]
fn repeated_init_gets_the_same_reply_and_an_older_one_none() {
    let (client, server) = configs(vec![path(0, 10, 20)]);
    let mut server = ServerEngine::new(server).unwrap();
    let mut engine = ClientEngine::new(client.clone()).unwrap();
    let init = engine.start(T0).unwrap().outbound.remove(0).datagram;
    let reply = server.handle_datagram(addr(1), &init, T0).unwrap().outbound;
    for second in 1..=100 {
        let now = T0 + second * SECOND;
        let again = server.handle_datagram(addr(2), &init, now).unwrap();
        assert!(
            again
                .outbound
                .iter()
                .all(|out| out.datagram == reply[0].datagram)
        );
        assert!(server.session_count() <= 1);
    }

    let now = T0 + 101 * SECOND;
    let mut newer = Peer::log_in(&client, 3, &mut server, now);
    newer.talk(&mut server, now + SECOND / 2);
    let id = newer.session(now);
    let replayed = server
        .handle_datagram(addr(1), &init, now + SECOND)
        .unwrap();
    assert!(replayed.outbound.is_empty());
    assert_eq!(server.session_ids(), [id]);
}

#[test]
fn junk_and_return_traffic_do_not_keep_a_departed_client() {
    let (client, server) = configs(vec![path(0, 10, 20)]);
    let mut server = ServerEngine::new(server).unwrap();
    let mut peer = Peer::log_in(&client, 1, &mut server, T0 - SECOND);
    peer.talk(&mut server, T0);
    let id = peer.session(T0);
    let mut junk = peer.engine.send_data(vec![1; 100], T0).unwrap().outbound[0]
        .datagram
        .clone();
    *junk.last_mut().unwrap() ^= 1;
    for second in 1..=121 {
        let now = T0 + second * SECOND;
        if second % 60 == 0 {
            server.handle_datagram(addr(1), &junk, now).unwrap();
            let _ = server.send_data(id, vec![1; 100], now);
        }
        server.tick(now).unwrap();
    }
    assert_eq!(server.session_count(), 0);
}

#[test]
fn login_without_any_packet_is_dropped_quickly() {
    let (client, server) = configs(vec![path(0, 10, 20)]);
    let mut server = ServerEngine::new(server).unwrap();
    Peer::log_in(&client, 1, &mut server, T0);
    server.tick(T0 + 11 * SECOND).unwrap();
    assert_eq!(server.session_count(), 0);
}

#[test]
fn client_connects_when_the_first_path_is_down() {
    let (client, server) = configs(vec![path(0, 10, 20), path(1, 10, 20)]);
    let mut net = Net::new(client, server, vec![Link::new(0, 10), Link::new(0, 10)]);
    net.links[0].up = false;
    net.connect();
    let delivered = net.upload(2 * SECOND, 2_000, 1_200);
    assert!(delivered >= 1.95, "delivered {delivered:.2} of 2 Mbps");

    let output = net.client.disconnect(net.now).unwrap();
    net.client_output(output);
    net.run(SECOND / 10);
    assert_eq!(net.server.session_count(), 0, "the close arrived");
}

#[test]
fn slow_link_login_creates_one_session() {
    let (client, server) = configs(vec![path(0, 10, 600), path(1, 10, 600)]);
    let mut net = Net::new(client, server, vec![Link::new(0, 300), Link::new(0, 300)]);
    net.connect();
    net.run(3 * SECOND);
    let established = net
        .server_events
        .iter()
        .filter(|event| matches!(event, ServerEvent::SessionEstablished { .. }))
        .count();
    assert_eq!(established, 1);
    assert_eq!(net.client.metrics(net.now).paths.len(), 2);
}

#[test]
fn oversized_packet_does_not_end_the_session() {
    let (client, server) = configs(vec![path(0, 10, 20)]);
    let mut server = ServerEngine::new(server).unwrap();
    let mut peer = Peer::log_in(&client, 1, &mut server, T0);
    let result = peer.engine.send_data(vec![0; 3_000], T0);
    assert!(matches!(result, Err(EngineError::PayloadTooLarge { .. })));
    assert_eq!(peer.engine.connection_state(), ConnectionState::Connected);
}

#[test]
fn forged_login_reply_does_not_stop_the_login() {
    let (client, server) = configs(vec![path(0, 10, 20)]);
    let mut server = ServerEngine::new(server).unwrap();
    let mut engine = ClientEngine::new(client).unwrap();
    let init = engine.start(T0).unwrap().outbound.remove(0).datagram;
    let reply = server.handle_datagram(addr(1), &init, T0).unwrap().outbound;
    let reply = &reply[0].datagram;
    let mut forged = reply.clone();
    *forged.last_mut().unwrap() ^= 1;

    let output = engine.handle_datagram(0, &forged, T0).unwrap();
    assert!(output.events.is_empty(), "{:?}", output.events);
    engine.handle_datagram(0, reply, T0).unwrap();
    assert_eq!(engine.connection_state(), ConnectionState::Connected);
}

#[test]
fn failed_login_names_the_rejected_reply() {
    let (client, mut server) = configs(vec![path(0, 10, 20)]);
    server.responder.psk = Psk::from_bytes([8; 32]);
    let mut net = Net::new(client, server, vec![Link::new(0, 10)]);
    let output = net.client.start(net.now).unwrap();
    net.client_output(output);
    net.run(10 * SECOND);
    let reason = net.client_events.iter().find_map(|event| match event {
        ClientEvent::HandshakeFailed { reason } => Some(reason.clone()),
        _ => None,
    });
    let reason = reason.expect("the login fails");
    assert!(reason.contains("reply rejected"), "{reason}");
}
