//! Path address, statistics and close behaviour.

mod common;

use std::net::SocketAddr;

use common::{Link, Net, SECOND, configs, path};
use multilink_engine::{ClientEngine, ClientOutbound, ServerEngine};
use multilink_proto::{HealthState, SchedulingPolicy};

const T0: u64 = 1_000 * SECOND;

fn addr(port: u16) -> SocketAddr {
    SocketAddr::from(([10, 0, 0, 1], port))
}

/// Connect two engines and return the first hellos, not yet delivered.
fn established(
    client: multilink_engine::ClientConfig,
    server: multilink_engine::ServerConfig,
) -> (ClientEngine, ServerEngine, Vec<ClientOutbound>) {
    let mut client = ClientEngine::new(client).unwrap();
    let mut server = ServerEngine::new(server).unwrap();
    let init = client.start(T0).unwrap().outbound.remove(0).datagram;
    let resp = server.handle_datagram(addr(1), &init, T0).unwrap();
    let hellos = client
        .handle_datagram(0, &resp.outbound[0].datagram, T0)
        .unwrap()
        .outbound;
    (client, server, hellos)
}

/// Deliver a client datagram and its replies.
fn exchange(
    client: &mut ClientEngine,
    server: &mut ServerEngine,
    sent: &ClientOutbound,
    port: u16,
) {
    let mut queue = vec![sent.datagram.clone()];
    while let Some(packet) = queue.pop() {
        let output = server.handle_datagram(addr(port), &packet, T0).unwrap();
        for reply in output.outbound {
            let client_output = client
                .handle_datagram(sent.path_id, &reply.datagram, T0)
                .unwrap();
            queue.extend(client_output.outbound.into_iter().map(|d| d.datagram));
        }
    }
}

#[test]
fn late_hello_does_not_move_a_path_back() {
    let (client, server) = configs(vec![path(0, 10, 20)]);
    let (mut client, mut server, old) = established(client, server);
    let new = client.tick(T0 + SECOND / 2).unwrap().outbound;
    assert_eq!((old.len(), new.len()), (1, 1));

    let ack = server
        .handle_datagram(addr(45_000), &new[0].datagram, T0)
        .unwrap();
    assert_eq!(ack.outbound.len(), 1);
    let proof = client
        .handle_datagram(0, &ack.outbound[0].datagram, T0)
        .unwrap()
        .outbound
        .remove(0);
    exchange(&mut client, &mut server, &proof, 45_000);
    let ignored = server
        .handle_datagram(addr(40_000), &old[0].datagram, T0)
        .unwrap();
    assert!(ignored.outbound.is_empty());

    let session = server.session_ids()[0];
    let data = server.send_data(session, vec![1; 100], T0).unwrap();
    assert_eq!(data.outbound[0].destination, addr(45_000));
}

#[test]
fn path_limit_counts_paths_instead_of_checking_the_id() {
    let paths = vec![path(0, 10, 20), path(5, 10, 20), path(6, 10, 20)];
    let (client, mut server) = configs(paths);
    server.max_paths = 2;
    let (mut client, mut server, hellos) = established(client, server);
    for hello in &hellos {
        exchange(
            &mut client,
            &mut server,
            hello,
            40_000 + u16::from(hello.path_id),
        );
    }
    let ids = |paths: Vec<multilink_proto::PathSnapshot>| {
        paths.iter().map(|path| path.path_id).collect::<Vec<_>>()
    };
    assert_eq!(ids(server.metrics(T0).sessions.remove(0).paths), [0, 5]);
    assert_eq!(ids(client.metrics(T0).paths), [0, 5]);
}

#[test]
fn copy_from_an_unknown_address_does_not_block_the_genuine_packet() {
    let (client, server) = configs(vec![path(0, 10, 20)]);
    let (mut client, mut server, hellos) = established(client, server);
    exchange(&mut client, &mut server, &hellos[0], 40_000);
    let data = client
        .send_data(vec![7; 100], T0)
        .unwrap()
        .outbound
        .remove(0);
    let copy = server.handle_datagram(addr(9), &data.datagram, T0).unwrap();
    assert!(copy.delivered.is_empty());
    let genuine = server
        .handle_datagram(addr(40_000), &data.datagram, T0)
        .unwrap();
    assert_eq!(genuine.delivered.len(), 1);
}

#[test]
fn ping_from_another_paths_address_is_not_answered() {
    let (client, server) = configs(vec![path(0, 10, 20), path(1, 10, 20)]);
    let (mut client, mut server, hellos) = established(client, server);
    for hello in &hellos {
        exchange(
            &mut client,
            &mut server,
            hello,
            40_000 + u16::from(hello.path_id),
        );
    }
    let pings = client.tick(T0 + SECOND).unwrap().outbound;
    let ping = pings.iter().find(|sent| sent.path_id == 0).unwrap();
    let output = server
        .handle_datagram(addr(40_001), &ping.datagram, T0)
        .unwrap();
    assert!(output.outbound.is_empty());
}

fn redundant_net(links: Vec<Link>) -> Net {
    let (mut client, mut server) = configs(vec![path(0, 10, 20), path(1, 10, 20)]);
    client.scheduler.policy = SchedulingPolicy::Redundant;
    server.scheduler.policy = SchedulingPolicy::Redundant;
    let mut net = Net::new(client, server, links);
    net.connect();
    net
}

#[test]
fn redundant_copies_count_for_the_path_they_used() {
    let mut net = redundant_net(vec![Link::new(10, 10), Link::new(10, 10)]);
    net.upload(6 * SECOND, 4_000, 1_200);
    net.download(6 * SECOND, 4_000, 1_200);
    let server = net.server.metrics(net.now).sessions.remove(0).paths;
    for path in net.client.metrics(net.now).paths.iter().chain(&server) {
        assert!(
            path.loss_ppm < 10_000,
            "path {} loss {}",
            path.path_id,
            path.loss_ppm
        );
        assert_eq!(path.health, HealthState::Ready);
    }
    let [up, down] = [0, 1]
        .map(|direction| net.links[0].offered[direction].abs_diff(net.links[1].offered[direction]));
    assert!(
        up < 100 && down < 100,
        "copies differ by {up} up, {down} down"
    );
}

#[test]
fn redundant_mode_hides_the_loss_of_one_link() {
    let mut net = redundant_net(vec![Link::new(0, 10).loss_ppm(300_000), Link::new(0, 10)]);
    let delivered = net.upload(5 * SECOND, 2_000, 1_200);
    assert!(delivered >= 1.98, "delivered {delivered:.3} of 2 Mbps");
    assert!(net.client.metrics(net.now).paths[1].loss_ppm < 10_000);
}

#[test]
fn closed_path_stops_at_once_and_is_released_after_the_grace_period() {
    let (client, server) = configs(vec![path(0, 10, 20), path(1, 10, 20)]);
    let mut net = Net::new(client, server, vec![Link::new(0, 10), Link::new(0, 10)]);
    net.connect();
    net.upload(2 * SECOND, 4_000, 1_200);
    net.server_rx.clear();
    let output = net.client.close_path(1, net.now).unwrap();
    net.client_output(output);
    let closed = net.links[1].offered;
    let delivered = net.upload(SECOND, 4_000, 1_200);
    assert!(delivered >= 3.9, "delivered {delivered:.2} of 4 Mbps");
    net.download(4 * SECOND, 4_000, 1_200);
    assert_eq!(net.links[1].offered, closed, "closed path is silent");
    assert_eq!(net.server.metrics(net.now).sessions[0].paths.len(), 1);

    net.client.open_path(1, net.now).unwrap();
    net.run(SECOND);
    let delivered = net.upload(3 * SECOND, 16_000, 1_400);
    assert!(delivered >= 15.0, "delivered {delivered:.1} of 16 Mbps");
}

#[test]
fn lost_close_is_repeated_when_the_server_pings() {
    let (client, server) = configs(vec![path(0, 10, 20), path(1, 10, 20)]);
    let mut net = Net::new(client, server, vec![Link::new(0, 10), Link::new(0, 10)]);
    net.connect();
    net.client.close_path(1, net.now).unwrap();
    net.run(2 * SECOND);
    assert_eq!(net.server.metrics(net.now).sessions[0].paths.len(), 1);
}

#[test]
fn hello_older_than_the_close_does_not_reopen_the_path() {
    let (client, server) = configs(vec![path(0, 10, 20), path(1, 10, 20)]);
    let (mut client, mut server, hellos) = established(client, server);
    exchange(&mut client, &mut server, &hellos[0], 40_000);
    let retry = client.tick(T0 + SECOND / 2).unwrap().outbound;
    let late = retry.iter().find(|sent| sent.path_id == 1).unwrap();
    exchange(&mut client, &mut server, &hellos[1], 40_001);
    let close = client.close_path(1, T0).unwrap().outbound.remove(0);
    exchange(&mut client, &mut server, &close, 40_001);
    exchange(&mut client, &mut server, late, 40_001);
    assert_eq!(server.metrics(T0).sessions[0].paths.len(), 1);

    client.open_path(1, T0 + SECOND).unwrap();
    let sent = client.tick(T0 + SECOND).unwrap().outbound;
    let newer = sent.iter().find(|sent| sent.path_id == 1).unwrap();
    exchange(&mut client, &mut server, newer, 40_001);
    assert_eq!(server.metrics(T0).sessions[0].paths.len(), 2);
}

#[test]
fn data_sent_before_the_close_is_accepted_after_it() {
    let (client, server) = configs(vec![path(0, 10, 20), path(1, 10, 20)]);
    let (mut client, mut server, hellos) = established(client, server);
    for hello in &hellos {
        exchange(
            &mut client,
            &mut server,
            hello,
            40_000 + u16::from(hello.path_id),
        );
    }
    let sent: Vec<_> = (0..2)
        .flat_map(|byte| client.send_data(vec![byte; 1_000], T0).unwrap().outbound)
        .collect();
    let close = client.close_path(1, T0).unwrap().outbound.remove(0);
    server
        .handle_datagram(addr(40_001), &close.datagram, T0)
        .unwrap();
    let mut delivered = 0;
    for late in &sent {
        let from = addr(40_000 + u16::from(late.path_id));
        let output = server.handle_datagram(from, &late.datagram, T0).unwrap();
        delivered += output.delivered.len();
    }
    assert!(sent.iter().any(|sent| sent.path_id == 1));
    delivered += server.tick(T0 + SECOND).unwrap().delivered.len();
    assert_eq!(delivered, 2);
}

#[test]
fn last_open_path_cannot_be_closed() {
    let (client, server) = configs(vec![path(0, 10, 20), path(1, 10, 20)]);
    let (mut client, _, _) = established(client, server);
    client.close_path(0, T0).unwrap();
    assert!(client.close_path(1, T0).is_err());
    assert!(client.close_path(4, T0).is_err());
}
