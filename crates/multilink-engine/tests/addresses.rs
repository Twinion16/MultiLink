//! Inner source addresses and return routing.

mod common;

use std::net::{Ipv4Addr, SocketAddr};

use common::{SECOND, configs, path};
use multilink_engine::{ClientConfig, ClientEngine, InnerAddressing, ServerConfig, ServerEngine};
use multilink_proto::{InitiatorConfig, Psk, PublicKey, generate_static_keypair};

const T0: u64 = 1_000 * SECOND;
const SERVER: Ipv4Addr = Ipv4Addr::new(10, 77, 0, 1);
const FIRST: Ipv4Addr = Ipv4Addr::new(10, 77, 0, 2);
const SECOND_CLIENT: Ipv4Addr = Ipv4Addr::new(10, 77, 0, 3);
const INTERNET: Ipv4Addr = Ipv4Addr::new(203, 0, 113, 9);

fn packet(source: Ipv4Addr, destination: Ipv4Addr) -> Vec<u8> {
    let mut packet = vec![0; 60];
    packet[0] = 0x45;
    packet[3] = 60;
    packet[12..16].copy_from_slice(&source.octets());
    packet[16..20].copy_from_slice(&destination.octets());
    packet
}

struct Peer {
    engine: ClientEngine,
    source: SocketAddr,
}

impl Peer {
    fn connect(config: &ClientConfig, port: u16, server: &mut ServerEngine, now: u64) -> Self {
        let mut peer = Self {
            engine: ClientEngine::new(config.clone()).unwrap(),
            source: SocketAddr::from(([10, 0, 0, 1], port)),
        };
        let sent = peer.engine.start(now).unwrap().outbound;
        for datagram in sent {
            peer.exchange(server, datagram.datagram, now);
        }
        peer
    }

    /// Deliver one datagram and everything it causes. Returns inner packets.
    fn exchange(&mut self, server: &mut ServerEngine, datagram: Vec<u8>, now: u64) -> Vec<Vec<u8>> {
        let mut pending = vec![datagram];
        let mut delivered = Vec::new();
        while let Some(datagram) = pending.pop() {
            let output = server.handle_datagram(self.source, &datagram, now).unwrap();
            delivered.extend(output.delivered.into_iter().map(|item| item.payload));
            for reply in output.outbound {
                let output = self
                    .engine
                    .handle_datagram(0, &reply.datagram, now)
                    .unwrap();
                pending.extend(output.outbound.into_iter().map(|sent| sent.datagram));
            }
        }
        delivered
    }

    fn send(&mut self, server: &mut ServerEngine, packet: Vec<u8>) -> Vec<Vec<u8>> {
        let sent = self.engine.send_data(packet, T0).unwrap().outbound;
        let mut delivered = Vec::new();
        for datagram in sent {
            delivered.extend(self.exchange(server, datagram.datagram, T0));
        }
        delivered
    }

    fn session(&mut self) -> u64 {
        self.engine.metrics(T0).session_id.unwrap()
    }
}

fn two_clients() -> (ClientConfig, ClientConfig, ServerConfig) {
    let (first, mut server) = configs(vec![path(0, 10, 20)]);
    let key = generate_static_keypair().unwrap();
    server.responder.allowed_clients.push(key.public);
    let mut second = first.clone();
    second.initiator = InitiatorConfig::new(
        &key,
        first.initiator.remote_public_key,
        Psk::from_bytes([7; 32]),
    );
    let keys = &server.responder.allowed_clients;
    server.addressing =
        InnerAddressing::assigned(SERVER, [(keys[0], FIRST), (keys[1], SECOND_CLIENT)]);
    (first, second, server)
}

#[test]
fn only_packets_from_the_clients_own_address_are_delivered() {
    let (first, second, server) = two_clients();
    let mut server = ServerEngine::new(server).unwrap();
    let mut first = Peer::connect(&first, 1, &mut server, T0);
    let mut second = Peer::connect(&second, 2, &mut server, T0);

    let genuine = packet(FIRST, INTERNET);
    assert_eq!(
        first.send(&mut server, genuine.clone()),
        vec![genuine.clone()]
    );

    let mut truncated = genuine.clone();
    truncated.truncate(30);
    let mut ipv6 = genuine.clone();
    ipv6[0] = 0x65;
    let mut bad_header = genuine.clone();
    bad_header[0] = 0x4f;
    bad_header.truncate(40);
    bad_header[3] = 40;
    let bad = [
        packet(FIRST, INTERNET),
        packet(SERVER, INTERNET),
        packet(INTERNET, SERVER),
        vec![0; 60],
        vec![0x45],
    ];
    for packet in bad {
        assert!(second.send(&mut server, packet).is_empty());
    }
    for packet in [truncated, ipv6, bad_header] {
        assert!(first.send(&mut server, packet).is_empty());
    }
    let (first_id, second_id) = (first.session(), second.session());
    for session in server.metrics(T0).sessions {
        let expected = if session.session_id == first_id { 3 } else { 5 };
        assert_eq!(session.invalid_source_drops, expected);
    }
    assert_ne!(first_id, second_id);
}

#[test]
fn replies_go_to_the_client_that_owns_the_destination() {
    let (first, second, server) = two_clients();
    let mut server = ServerEngine::new(server).unwrap();
    let first = Peer::connect(&first, 1, &mut server, T0);
    let second = Peer::connect(&second, 2, &mut server, T0);
    for (destination, peer) in [(FIRST, &first), (SECOND_CLIENT, &second)] {
        let output = server
            .route_packet(packet(INTERNET, destination), T0)
            .unwrap();
        let sent: Vec<_> = output.outbound.iter().map(|o| o.destination).collect();
        assert_eq!(sent, [peer.source]);
    }
    for dropped in [
        packet(INTERNET, Ipv4Addr::new(10, 77, 0, 9)),
        packet(INTERNET, SERVER),
        vec![0; 60],
        Vec::new(),
    ] {
        assert!(
            server
                .route_packet(dropped, T0)
                .unwrap()
                .outbound
                .is_empty()
        );
    }
    assert_eq!(server.metrics(T0).no_route_drops, 4);
}

#[test]
fn the_route_follows_the_client_and_ends_with_its_session() {
    let (first, _, server) = two_clients();
    let mut server = ServerEngine::new(server).unwrap();
    let reply = || packet(INTERNET, FIRST);
    let old = Peer::connect(&first, 1, &mut server, T0);
    let later = T0 + SECOND;
    let mut new = Peer {
        engine: ClientEngine::new(first).unwrap(),
        source: SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 2)),
    };
    let init = new.engine.start(later).unwrap().outbound.remove(0);
    let response = server
        .handle_datagram(new.source, &init.datagram, later)
        .unwrap()
        .outbound
        .remove(0);
    let hello = new
        .engine
        .handle_datagram(0, &response.datagram, later)
        .unwrap()
        .outbound
        .remove(0);
    let challenge = server
        .handle_datagram(new.source, &hello.datagram, later)
        .unwrap()
        .outbound
        .remove(0);
    let before = server.route_packet(reply(), later).unwrap().outbound;
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].destination, old.source);
    let proof = new
        .engine
        .handle_datagram(0, &challenge.datagram, later)
        .unwrap()
        .outbound
        .remove(0);
    new.exchange(&mut server, proof.datagram, later);
    let sent = server.route_packet(reply(), later).unwrap().outbound;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].destination, new.source);

    for close in new.engine.disconnect(later).unwrap().outbound {
        server
            .handle_datagram(new.source, &close.datagram, later)
            .unwrap();
    }
    assert!(
        server
            .route_packet(reply(), later)
            .unwrap()
            .outbound
            .is_empty()
    );
    assert_eq!(server.metrics(later).no_route_drops, 1);
}

#[test]
fn unusable_address_plans_are_rejected() {
    let (_, _, server) = two_clients();
    let keys = server.responder.allowed_clients.clone();
    let stranger = generate_static_keypair().unwrap().public;
    let rejected = |address: Ipv4Addr, clients: &[(PublicKey, Ipv4Addr)]| {
        let mut config = server.clone();
        config.addressing = InnerAddressing::assigned(address, clients.iter().copied());
        ServerEngine::new(config).is_err()
    };
    let (a, b) = (keys[0], keys[1]);
    assert!(!rejected(SERVER, &[(a, FIRST), (b, SECOND_CLIENT)]));
    assert!(rejected(SERVER, &[(a, FIRST)]), "no address");
    assert!(rejected(SERVER, &[(a, FIRST), (b, FIRST)]), "shared");
    assert!(rejected(SERVER, &[(a, FIRST), (b, SERVER)]), "server's");
    assert!(rejected(
        SERVER,
        &[(a, FIRST), (b, SECOND_CLIENT), (stranger, INTERNET)]
    ));
    for unusable in [
        Ipv4Addr::UNSPECIFIED,
        Ipv4Addr::BROADCAST,
        Ipv4Addr::LOCALHOST,
        Ipv4Addr::new(224, 0, 0, 1),
        Ipv4Addr::new(169, 254, 0, 1),
    ] {
        assert!(rejected(SERVER, &[(a, FIRST), (b, unusable)]));
        assert!(rejected(unusable, &[(a, FIRST), (b, SECOND_CLIENT)]));
    }
}

#[test]
fn a_packet_that_is_too_large_is_dropped_without_an_error() {
    let (first, _, server) = two_clients();
    let mut server = ServerEngine::new(server).unwrap();
    Peer::connect(&first, 1, &mut server, T0);
    let mut large = packet(INTERNET, FIRST);
    large.resize(3_000, 0);
    large[2..4].copy_from_slice(&3_000u16.to_be_bytes());
    let output = server.route_packet(large, T0).unwrap();
    assert!(output.outbound.is_empty());
    assert_eq!(server.session_count(), 1);
    assert_eq!(server.metrics(T0).sessions[0].oversized_drops, 1);
}
