//! Socket errors and bursts over real UDP loopback sockets.

mod common;

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::time::Duration;

use common::{configs, path};
use multilink_engine::{ClientEngine, ConnectionState, ServerEngine, UdpClient, UdpServer};
use multilink_proto::HealthState;

const LOCAL: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 0);

fn wait() {
    std::thread::sleep(Duration::from_millis(1));
}

/// Path 1 has an IPv6 socket, which cannot reach the IPv4 server.
#[test]
fn a_broken_socket_does_not_stop_the_other_path() {
    let (client, server) = configs(vec![path(0, 10, 20), path(1, 10, 20)]);
    let mut server = UdpServer::bind_loopback(ServerEngine::new(server).unwrap()).unwrap();
    let sockets = vec![
        (0, UdpSocket::bind(LOCAL).unwrap()),
        (1, UdpSocket::bind((Ipv6Addr::LOCALHOST, 0)).unwrap()),
    ];
    let engine = ClientEngine::new(client).unwrap();
    let mut client =
        UdpClient::from_sockets(engine, server.local_addr().unwrap(), sockets).unwrap();
    client.start(0).unwrap();
    let mut failed = Vec::new();
    for _ in 0..50 {
        server.poll(0).unwrap();
        failed.extend(client.poll(0).unwrap().path_errors);
        wait();
    }
    assert_eq!(client.connection_state(), ConnectionState::Connected);
    assert!(failed.iter().all(|(path_id, _)| *path_id == 1));
    assert!(!failed.is_empty());

    client.send_data(vec![7; 100], 0).unwrap();
    let mut delivered = Vec::new();
    for _ in 0..50 {
        delivered.extend(server.poll(0).unwrap().delivered);
        wait();
    }
    assert_eq!(delivered.len(), 1);
}

/// Windows reports a closed remote port as an error of the next receive.
#[test]
fn a_client_that_disappears_does_not_stop_the_server() {
    let (client, server) = configs(vec![path(0, 10, 20)]);
    let mut server = UdpServer::bind_loopback(ServerEngine::new(server).unwrap()).unwrap();
    let address = server.local_addr().unwrap();
    let engine = ClientEngine::new(client.clone()).unwrap();
    let mut gone = UdpClient::bind_loopback(engine, address).unwrap();
    gone.start(0).unwrap();
    for _ in 0..20 {
        server.poll(0).unwrap();
        gone.poll(0).unwrap();
        wait();
    }
    assert_eq!(gone.connection_state(), ConnectionState::Connected);
    drop(gone);
    for second in 1..5 {
        server
            .poll(second * 1_000_000)
            .expect("server keeps running");
        wait();
    }

    let engine = ClientEngine::new(client).unwrap();
    let mut client = UdpClient::bind_loopback(engine, address).unwrap();
    client.start(6_000_000).unwrap();
    for _ in 0..20 {
        server.poll(6_000_000).unwrap();
        client.poll(6_000_000).unwrap();
        wait();
    }
    assert_eq!(client.connection_state(), ConnectionState::Connected);
}

#[test]
fn a_client_keeps_trying_while_the_server_is_down() {
    let (client, _) = configs(vec![path(0, 10, 20)]);
    let closed = UdpSocket::bind(LOCAL).unwrap().local_addr().unwrap();
    let engine = ClientEngine::new(client).unwrap();
    let mut client = UdpClient::bind_loopback(engine, closed).unwrap();
    client.start(0).unwrap();
    for step in 1..20 {
        client.poll(step * 250_000).expect("client keeps running");
        wait();
    }
}

/// More datagrams wait than one poll handles. The reply is the last one.
#[test]
#[cfg_attr(
    target_os = "linux",
    ignore = "the default socket buffer holds fewer packets than one poll reads"
)]
fn a_burst_is_read_over_several_polls_without_losing_any() {
    let (client, server) = configs(vec![path(0, 10, 20)]);
    let mut server = ServerEngine::new(server).unwrap();
    let socket = UdpSocket::bind(LOCAL).unwrap();
    let engine = ClientEngine::new(client).unwrap();
    let mut client = UdpClient::bind_loopback(engine, socket.local_addr().unwrap()).unwrap();
    client.start(0).unwrap();
    let mut buffer = [0; 2_000];
    let (len, source) = socket.recv_from(&mut buffer).unwrap();
    let reply = server.handle_datagram(source, &buffer[..len], 0).unwrap();
    for _ in 0..1_500 {
        socket.send_to(&[0], source).unwrap();
    }
    socket.send_to(&reply.outbound[0].datagram, source).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    for _ in 0..3 {
        client.poll(0).unwrap();
    }
    assert_eq!(client.connection_state(), ConnectionState::Connected);
}

#[test]
fn a_failing_path_stops_carrying_data_at_once() {
    let (client, server) = configs(vec![path(0, 10, 20), path(1, 10, 20)]);
    let mut net = common::Net::new(
        client,
        server,
        vec![common::Link::new(0, 10), common::Link::new(0, 10)],
    );
    net.connect();
    net.links[1].up = false;
    net.client.path_failed(1, net.now).unwrap();
    let health = net.client.metrics(net.now).paths[1].health;
    assert_eq!(health, HealthState::Suspect);
    let delivered = net.upload(common::SECOND, 2_000, 1_300);
    assert!(delivered >= 1.95, "delivered {delivered:.2} of 2 Mbps");

    net.links[1].up = true;
    net.run(5 * common::SECOND);
    let health = net.client.metrics(net.now).paths[1].health;
    assert_eq!(health, HealthState::Ready, "recovers by heartbeats");
}

#[test]
fn a_datagram_can_be_noticed_on_the_socket_of_every_path() {
    let (client, _) = configs(vec![path(0, 10, 20), path(1, 10, 20), path(5, 10, 20)]);
    let sender = UdpSocket::bind(LOCAL).unwrap();
    let engine = ClientEngine::new(client).unwrap();
    let client = UdpClient::bind_loopback(engine, sender.local_addr().unwrap()).unwrap();
    let addresses = client.local_addrs();
    assert_eq!(addresses.len(), 3);
    for (target, address) in &addresses {
        sender.send_to(&[1], address).unwrap();
        let limit = std::time::Instant::now() + Duration::from_secs(2);
        let mut buffer = [0; 1];
        while client
            .sockets()
            .find(|(path_id, _)| path_id == target)
            .is_none_or(|(_, socket)| socket.peek(&mut buffer).is_err())
        {
            assert!(std::time::Instant::now() < limit, "path {target}");
            wait();
        }
    }
    let ids: Vec<u8> = client.sockets().map(|(path_id, _)| path_id).collect();
    assert_eq!(ids, [0, 1, 5]);
}
