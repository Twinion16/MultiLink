//! Sockets that come and go while the client keeps its session.

mod common;

use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::time::Duration;

use common::{configs, path};
use multilink_engine::{
    ClientConfig, ClientEngine, ConnectionState, ServerConfig, ServerEngine, UdpClient, UdpServer,
};
use multilink_proto::HealthState;

const LOCAL: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
const STEP_US: u64 = 10_000;

struct Pair {
    client: UdpClient,
    server: UdpServer,
    now: u64,
    delivered: usize,
}

fn socket() -> UdpSocket {
    UdpSocket::bind(LOCAL).unwrap()
}

impl Pair {
    /// Connect with sockets for some of the paths.
    fn connect((client, server): (ClientConfig, ServerConfig), open: &[u8]) -> Self {
        let server = UdpServer::bind_loopback(ServerEngine::new(server).unwrap()).unwrap();
        let engine = ClientEngine::new(client).unwrap();
        let sockets = open.iter().map(|&path_id| (path_id, socket())).collect();
        let client =
            UdpClient::from_open_paths(engine, server.local_addr().unwrap(), sockets).unwrap();
        let mut pair = Self {
            client,
            server,
            now: 1_000_000_000,
            delivered: 0,
        };
        pair.client.start(pair.now).unwrap();
        pair.run(50);
        assert_eq!(pair.client.connection_state(), ConnectionState::Connected);
        pair
    }

    fn run(&mut self, steps: u32) {
        for _ in 0..steps {
            self.now += STEP_US;
            self.delivered += self.server.poll(self.now).unwrap().delivered.len();
            self.client.poll(self.now).unwrap();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn ready(&mut self) -> Vec<u8> {
        let metrics = self.client.metrics(self.now);
        let ready = metrics
            .paths
            .iter()
            .filter(|path| path.health == HealthState::Ready);
        ready.map(|path| path.path_id).collect()
    }
}

#[test]
fn a_replaced_socket_keeps_the_session_and_the_path() {
    let mut pair = Pair::connect(configs(vec![path(0, 10, 20), path(1, 10, 20)]), &[0, 1]);
    let session = pair.client.metrics(pair.now).session_id;
    let new = socket();
    let address = new.local_addr().unwrap();
    pair.client
        .replace_socket(1, new, 7, 1_200, pair.now)
        .unwrap();
    assert_eq!(
        pair.ready(),
        [0],
        "no data before the server knows the address"
    );
    pair.run(50);
    assert_eq!(pair.client.local_addrs()[&1], address);
    assert_eq!(pair.client.metrics(pair.now).session_id, session);
    assert_eq!(pair.ready(), [0, 1]);
    assert_eq!(pair.client.mtu(), Some(1_200), "the new link is smaller");

    // Only the new socket is left to carry the data.
    pair.client.remove_path(0, pair.now).unwrap();
    pair.client.send_data(vec![7; 100], pair.now).unwrap();
    pair.run(20);
    assert_eq!(pair.delivered, 1);
    assert_eq!(pair.client.local_addrs().len(), 1);
}

#[test]
fn a_path_can_get_its_first_socket_later() {
    let paths = || configs(vec![path(0, 10, 20), path(1, 10, 20)]);
    let mut pair = Pair::connect(paths(), &[1]);
    assert_eq!(pair.ready(), [1]);
    pair.client
        .replace_socket(0, socket(), 1, 1_400, pair.now)
        .unwrap();
    pair.run(50);
    assert_eq!(pair.ready(), [0, 1]);

    let address = pair.server.local_addr().unwrap();
    let engine = || ClientEngine::new(paths().0).unwrap();
    assert!(UdpClient::from_open_paths(engine(), address, vec![]).is_err());
    assert!(UdpClient::from_open_paths(engine(), address, vec![(5, socket())]).is_err());
}

#[test]
fn wrong_replacements_change_nothing() {
    let mut pair = Pair::connect(configs(vec![path(0, 10, 20)]), &[0]);
    let before = pair.client.local_addrs();
    for (path_id, mtu) in [(3, 1_400), (0, 100)] {
        let result = pair
            .client
            .replace_socket(path_id, socket(), 1, mtu, pair.now);
        assert!(result.is_err());
    }
    assert!(
        pair.client.remove_path(0, pair.now).is_err(),
        "the last one"
    );
    assert_eq!(pair.client.local_addrs(), before);
    assert_eq!(pair.ready(), [0]);
}

#[test]
fn a_path_can_start_below_its_highest_speed() {
    let slow = path(0, 1_000, 20).starting_at(5_000_000);
    let mut pair = Pair::connect(configs(vec![slow]), &[0]);
    let path = pair.client.metrics(pair.now).paths.remove(0);
    assert_eq!(path.capacity_bps, 1_000_000_000);
    assert!(path.effective_rate_bps <= 5_000_000);
}
