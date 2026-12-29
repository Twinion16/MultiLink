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

#[test]
fn new_login_replaces_the_old_session_after_its_first_packet() {
    let (client, server) = configs(vec![path(0, 10, 20)]);
    let mut server = ServerEngine::new(server).unwrap();
    let mut old = Peer::log_in(&client, 1, &mut server, T0);
    old.talk(&mut server, T0 + SECOND);
    let old_id = old.session(T0);

    let mut new = Peer::log_in(&client, 2, &mut server, T0 + 2 * SECOND);
    let new_id = new.session(T0);
    assert!(server.session_ids().contains(&old_id), "not confirmed yet");
    new.talk(&mut server, T0 + 3 * SECOND);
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
