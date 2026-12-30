//! The client with a fake tunnel device and real UDP over loopback. The time
//! is simulated, so that timeouts take less time than in reality.

use std::collections::BTreeMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use multilink_client::config::{Config, Settings};
use multilink_client::device::TunnelDevice;
use multilink_client::networks::{Link, Networks};
use multilink_client::status::{State, Status};
use multilink_client::{Client, run};
use multilink_engine::{
    CoreEvent, InnerAddressing, PacketDevice, ServerConfig, ServerEngine, ServerEvent,
    ShutdownHandle, UdpServer, WaitableDevice, WakeReason,
};
use multilink_proto::handshake::StaticKeypair;
use multilink_proto::key_text::encode_key;
use multilink_proto::{Psk, ResponderConfig, generate_static_keypair};
use multilink_windows::{FakeDevice, FakePeer};
use serde_json::Value;

const SERVER: Ipv4Addr = Ipv4Addr::new(10, 77, 0, 1);
const CLIENT: Ipv4Addr = Ipv4Addr::new(10, 77, 0, 2);
const INTERNET: Ipv4Addr = Ipv4Addr::new(203, 0, 113, 9);
const START_US: u64 = 1_700_000_000_000_000;
const STEP_US: u64 = 5_000;

fn packet(source: Ipv4Addr, destination: Ipv4Addr, len: u16) -> Vec<u8> {
    let mut packet = vec![0x5a; usize::from(len)];
    packet[0] = 0x45;
    packet[2..4].copy_from_slice(&len.to_be_bytes());
    packet[12..16].copy_from_slice(&source.octets());
    packet[16..20].copy_from_slice(&destination.octets());
    packet
}

fn link(last: u8) -> Option<Link> {
    Some(Link {
        if_index: 1,
        address: Ipv4Addr::new(127, 0, 0, last),
        mtu: 1_500,
    })
}

#[derive(Clone)]
struct FakeNetworks(Arc<Mutex<Vec<Option<Link>>>>);

impl FakeNetworks {
    fn set(&self, path: usize, link: Option<Link>) {
        self.0.lock().unwrap()[path] = link;
    }
}

impl Networks for FakeNetworks {
    fn links(&mut self) -> io::Result<Vec<Option<Link>>> {
        Ok(self.0.lock().unwrap().clone())
    }
}

/// The fake device, with MTU changes that can fail and stay paused.
struct Device {
    inner: FakeDevice,
    failing_changes: Arc<Mutex<u32>>,
}

impl PacketDevice for Device {
    fn read_packet(&mut self) -> io::Result<Vec<u8>> {
        self.inner.read_packet()
    }
    fn write_packet(&mut self, packet: &[u8]) -> io::Result<()> {
        self.inner.write_packet(packet)
    }
    fn mtu(&self) -> u16 {
        self.inner.mtu()
    }
    fn shutdown(&mut self) -> io::Result<()> {
        self.inner.shutdown()
    }
}

impl WaitableDevice for Device {
    fn wait(&mut self, sockets: &[&UdpSocket], until: Option<Instant>) -> io::Result<WakeReason> {
        self.inner.wait(sockets, until)
    }
    fn shutdown_handle(&self) -> ShutdownHandle {
        self.inner.shutdown_handle()
    }
}

impl TunnelDevice for Device {
    fn set_mtu(&mut self, mtu: u16) -> io::Result<()> {
        let mut failing = self.failing_changes.lock().unwrap();
        let works = *failing == 0;
        *failing = failing.saturating_sub(1);
        self.inner.change_mtu(mtu, works, true)
    }
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Keys {
    client: StaticKeypair,
    server: StaticKeypair,
    psk: Psk,
}

impl Keys {
    fn new() -> Self {
        Self {
            client: generate_static_keypair().unwrap(),
            server: generate_static_keypair().unwrap(),
            psk: Psk::generate().unwrap(),
        }
    }

    fn server_config(&self) -> ServerConfig {
        let responder =
            ResponderConfig::new(&self.server, vec![self.client.public], self.psk.clone());
        let addressing = InnerAddressing::assigned(SERVER, [(self.client.public, CLIENT)]);
        ServerConfig::new(responder, addressing, "server")
    }

    fn engine(&self) -> ServerEngine {
        ServerEngine::new(self.server_config()).unwrap()
    }

    fn settings(&self, server: SocketAddr) -> Settings {
        let text = format!(
            r#"
version = 1
server = "{server}"
server_public_key = "{}"
private_key_file = "client.key"
psk_file = "psk.key"
[tunnel]
address = "{CLIENT}/24"
dns = "{SERVER}"
[[path]]
name = "one"
adapter = "A"
[[path]]
name = "two"
adapter = "B"
"#,
            *encode_key(self.server.public.as_bytes())
        );
        let config = Config::parse(&text).unwrap();
        config
            .with_keys(self.client.private.clone(), self.psk.clone())
            .unwrap()
    }
}

struct Setup {
    keys: Keys,
    client: Client<Device, FakeNetworks, Log>,
    server: UdpServer,
    networks: FakeNetworks,
    peer: FakePeer,
    failing_changes: Arc<Mutex<u32>>,
    log: Log,
    now: u64,
    /// Received by the server and by the applications of the client.
    uploaded: Vec<Vec<u8>>,
    downloaded: Vec<Vec<u8>>,
    server_events: Vec<ServerEvent>,
    /// Whether applications take their packets from the device.
    reading: bool,
}

impl Setup {
    fn new(links: [Option<Link>; 2]) -> Self {
        let keys = Keys::new();
        let server = UdpServer::bind_loopback(keys.engine()).unwrap();
        let settings = keys.settings(server.local_addr().unwrap());
        let networks = FakeNetworks(Arc::new(Mutex::new(links.to_vec())));
        let (inner, peer) = FakeDevice::new(1_400).unwrap();
        let failing_changes = Arc::new(Mutex::new(0));
        let device = Device {
            inner,
            failing_changes: failing_changes.clone(),
        };
        let log = Log::default();
        let client = Client::new(settings, networks.clone(), device, log.clone(), START_US);
        Self {
            keys,
            client,
            server,
            networks,
            peer,
            failing_changes,
            log,
            now: START_US,
            uploaded: Vec::new(),
            downloaded: Vec::new(),
            server_events: Vec::new(),
            reading: true,
        }
    }

    fn connected() -> Self {
        let mut setup = Self::new([link(1), link(2)]);
        setup.run_until("both paths", |setup| setup.ready_paths() == 2);
        setup
    }

    /// Forget all sessions, but keep the address.
    fn restart_server(&mut self) {
        let socket = self.server.socket().try_clone().unwrap();
        self.server = UdpServer::from_socket(self.keys.engine(), socket).unwrap();
    }

    fn step(&mut self) {
        self.now += STEP_US;
        let poll = self.server.poll(self.now).unwrap();
        let packets = poll.delivered.into_iter().map(|delivery| delivery.payload);
        self.uploaded.extend(packets);
        self.server_events.extend(poll.events);
        self.client.turn(self.now).unwrap();
        if self.reading {
            self.downloaded.extend(self.peer.take_written());
        }
        std::thread::sleep(Duration::from_micros(200));
    }

    fn run_until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        for _ in 0..8_000 {
            self.step();
            if done(self) {
                return;
            }
        }
        panic!("{what} not reached: {:?}", self.status());
    }

    /// Simulated time.
    fn run_ms(&mut self, ms: u64) {
        for _ in 0..ms * 1_000 / STEP_US {
            self.step();
        }
    }

    fn status(&mut self) -> Status {
        self.client.status(self.now)
    }

    fn ready_paths(&mut self) -> usize {
        let status = self.status();
        let ready = |path: &&_| {
            matches!(
                path,
                multilink_client::status::PathStatus {
                    health: Some("ready"),
                    ..
                }
            )
        };
        status.paths.iter().filter(ready).count()
    }

    fn upload_works(&mut self) {
        self.uploaded.clear();
        let sent = packet(CLIENT, INTERNET, 500);
        self.peer.enqueue(sent.clone()).unwrap();
        self.run_until("an upload", |setup| !setup.uploaded.is_empty());
        assert_eq!(self.uploaded, [sent]);
    }

    fn send_down(&mut self, len: u16) {
        let sent = packet(INTERNET, CLIENT, len);
        let poll = self.server.route_packet(sent, self.now).unwrap();
        assert!(poll.send_errors.is_empty());
    }

    fn events(&self) -> Vec<String> {
        let log = self.log.0.lock().unwrap().clone();
        String::from_utf8(log)
            .unwrap()
            .lines()
            .map(|line| {
                let line: Value = serde_json::from_str(line).unwrap();
                line["event"].as_str().unwrap().to_owned()
            })
            .collect()
    }
}

#[test]
fn packets_pass_in_both_directions() {
    let mut setup = Setup::connected();
    setup.upload_works();
    setup.send_down(1_400);
    setup.run_until("a download", |setup| !setup.downloaded.is_empty());
    assert_eq!(setup.downloaded, [packet(INTERNET, CLIENT, 1_400)]);

    let status = setup.status();
    assert_eq!(status.state, State::Connected);
    assert_eq!(status.traffic.sent_bytes, 500);
    assert_eq!(status.traffic.received_bytes, 1_400);
    assert_eq!(status.tunnel.dns, SERVER);
    assert_eq!(status.paths[1].name, "two");
}

#[test]
fn every_path_uses_the_socket_of_its_own_network() {
    let setup = Setup::connected();
    let bound: BTreeMap<u8, IpAddr> = setup
        .client
        .local_addresses()
        .into_iter()
        .map(|(path, address)| (path, address.ip()))
        .collect();
    let expected = [(0, "127.0.0.1"), (1, "127.0.0.2")];
    assert_eq!(
        bound,
        expected
            .map(|(path, ip)| (path, ip.parse().unwrap()))
            .into()
    );
}

#[test]
fn a_lost_network_keeps_the_session_and_can_return() {
    let mut setup = Setup::connected();
    let session = setup.status().session;
    setup.networks.set(0, None);
    setup.run_until("the loss", |setup| {
        setup.status().paths[0].interface.is_none()
    });
    assert_eq!(setup.status().session, session);
    setup.upload_works();

    setup.networks.set(0, link(1));
    setup.run_until("the return", |setup| setup.ready_paths() == 2);
    assert_eq!(setup.status().session, session);
}

#[test]
fn a_changed_address_gets_a_new_socket_in_the_same_session() {
    let mut setup = Setup::connected();
    let session = setup.status().session;
    setup.networks.set(1, link(3));
    setup.run_until("the new address", |setup| {
        setup.client.local_addresses()[&1].ip() == IpAddr::from([127, 0, 0, 3])
    });
    setup.networks.set(0, None);
    setup.run_until("only the new address", |setup| {
        setup.client.local_addresses().len() == 1 && setup.ready_paths() == 1
    });
    setup.upload_works();
    assert_eq!(setup.status().session, session);
}

#[test]
fn a_network_that_cannot_be_used_is_only_logged_once() {
    let mut setup = Setup::connected();
    // Nobody has this address, so no socket can be bound to it.
    let foreign = Link {
        address: Ipv4Addr::new(203, 0, 113, 77),
        ..link(1).unwrap()
    };
    setup.networks.set(1, Some(foreign));
    setup.run_ms(10_000);
    setup.upload_works();
    let events = setup.events();
    let failed = events.iter().filter(|e| *e == "path_unusable").count();
    assert_eq!(failed, 1);
}

#[test]
fn without_any_network_the_client_waits_and_comes_back() {
    let mut setup = Setup::new([None, None]);
    setup.run_ms(5_000);
    assert_eq!(setup.status().state, State::WaitingForNetwork);
    setup.networks.set(1, link(2));
    setup.run_until("a connection", |setup| setup.ready_paths() == 1);
    setup.networks.set(1, None);
    setup.run_until("the loss", |setup| {
        setup.status().state == State::WaitingForNetwork
    });
    setup.networks.set(0, link(1));
    setup.run_until("a second connection", |setup| setup.ready_paths() == 1);
    setup.upload_works();
}

#[test]
fn the_client_returns_after_a_server_restart_without_a_goodbye() {
    let mut setup = Setup::connected();
    let old = setup.status().session;
    // The old address stays reserved, but nobody answers there.
    let socket = setup.server.socket().try_clone().unwrap();
    setup.server = UdpServer::bind_loopback(setup.keys.engine()).unwrap();
    setup.run_ms(10_000);
    assert_ne!(setup.status().state, State::Connected);

    // Packets of this time are lost, not kept for later.
    setup.peer.enqueue(packet(CLIENT, INTERNET, 60)).unwrap();
    setup.run_ms(100);
    assert_eq!(setup.status().traffic.dropped_offline, 1);

    // The same socket: a new server on the old address.
    setup.server = UdpServer::from_socket(setup.keys.engine(), socket).unwrap();
    setup.run_until("a new session", |setup| setup.ready_paths() == 2);
    assert_ne!(setup.status().session, old);
    setup.upload_works();
}

#[test]
fn a_full_device_queue_delays_packets_but_loses_none() {
    let mut setup = Setup::connected();
    setup.reading = false;
    let sizes: Vec<u16> = (100..150).collect();
    for &len in &sizes {
        setup.send_down(len);
    }
    setup.run_ms(300);
    setup.reading = true;
    setup.run_until("all packets", |setup| setup.downloaded.len() == sizes.len());
    let received: Vec<_> = setup.downloaded.iter().map(|p| p.len() as u16).collect();
    assert_eq!(received, sizes, "in order");
    assert_eq!(setup.status().traffic.device_queue_drops, 0);
}

#[test]
fn a_blocked_device_cannot_use_up_the_memory() {
    let mut setup = Setup::connected();
    setup.reading = false;
    for _ in 0..30 {
        for _ in 0..50 {
            setup.send_down(100);
        }
        setup.run_ms(50);
    }
    let traffic = setup.status().traffic;
    assert!(traffic.device_queue_drops > 0);
    assert_eq!(setup.status().state, State::Connected);
}

#[test]
fn the_device_follows_a_smaller_mtu_and_back() {
    let mut setup = Setup::connected();
    // 1,200 bytes on the link leave 1,122 for a packet of the tunnel.
    let small = Link {
        mtu: 1_200,
        ..link(2).unwrap()
    };
    setup.networks.set(1, Some(small));
    setup.run_until("the smaller MTU", |setup| {
        setup.status().tunnel.mtu == 1_122
    });
    // The system sent this one before it knew.
    setup.peer.enqueue(packet(CLIENT, INTERNET, 1_400)).unwrap();
    setup.upload_works();
    assert_eq!(setup.status().traffic.device_read_errors, 1);

    setup.networks.set(1, None);
    setup.run_until("the old MTU", |setup| setup.status().tunnel.mtu == 1_400);
}

#[test]
fn packets_wait_while_an_mtu_change_fails() {
    let mut setup = Setup::connected();
    *setup.failing_changes.lock().unwrap() = 2;
    let small = Link {
        mtu: 1_300,
        ..link(2).unwrap()
    };
    setup.networks.set(1, Some(small));
    setup.run_until("a failed change", |setup| {
        setup.events().contains(&"device_mtu_failed".to_owned())
    });
    setup.peer.enqueue(packet(CLIENT, INTERNET, 60)).unwrap();
    setup.send_down(70);
    setup.run_ms(300);
    assert!(setup.uploaded.is_empty() && setup.downloaded.is_empty());

    setup.run_until("the retry", |setup| {
        setup.uploaded.len() == 1 && setup.downloaded.len() == 1
    });
    assert_eq!(setup.status().tunnel.mtu, 1_222);
}

#[test]
fn a_network_with_a_tiny_mtu_is_not_used() {
    let mut setup = Setup::connected();
    let tiny = Link {
        mtu: 600,
        ..link(2).unwrap()
    };
    setup.networks.set(1, Some(tiny));
    setup.run_until("the loss", |setup| {
        setup.status().paths[1].interface.is_none()
    });
    setup.upload_works();
    assert_eq!(setup.status().tunnel.mtu, 1_400);
}

#[test]
fn stopping_says_goodbye_and_closes_the_device() {
    let mut setup = Setup::connected();
    setup.client.stop("test", setup.now).unwrap();
    assert_eq!(setup.status().state, State::Stopped);
    for _ in 0..20 {
        let poll = setup.server.poll(setup.now).unwrap();
        setup.server_events.extend(poll.events);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(setup.server_events.iter().any(|event| matches!(
        event,
        ServerEvent::Core {
            event: CoreEvent::SessionClose { .. },
            ..
        }
    )));
    assert_eq!(setup.server.session_count(), 0);
    // A client that has stopped does not log in again.
    let error = setup.client.turn(setup.now + 60_000_000).unwrap_err();
    assert!(setup.client.local_addresses().is_empty());
    let kind = error.downcast_ref::<io::Error>().unwrap().kind();
    assert_eq!(kind, io::ErrorKind::BrokenPipe);
}

#[test]
fn damaged_packets_are_counted_and_other_device_errors_end_the_tunnel() {
    let mut setup = Setup::connected();
    setup.peer.fail_read(io::ErrorKind::InvalidData).unwrap();
    setup.upload_works();
    assert_eq!(setup.status().traffic.device_read_errors, 1);

    setup.peer.fail_read(io::ErrorKind::Other).unwrap();
    assert!(setup.client.turn(setup.now).is_err());
}

#[test]
fn a_new_clock_starts_a_new_session() {
    let mut setup = Setup::connected();
    // Both computers corrected their time by an hour.
    setup.now -= 3_600_000_000;
    setup.client.start_over(setup.now);
    setup.restart_server();
    setup.run_until("a connection", |setup| setup.ready_paths() == 2);
    setup.upload_works();
}

#[test]
fn the_log_has_no_secrets_and_no_addresses() {
    let mut setup = Setup::connected();
    setup.upload_works();
    setup.client.stop("test", setup.now).unwrap();
    let log = String::from_utf8(setup.log.0.lock().unwrap().clone()).unwrap();
    for secret in [
        encode_key(setup.keys.client.private.as_bytes()),
        encode_key(setup.keys.psk.as_bytes()),
    ] {
        assert!(!log.contains(secret.as_str()));
    }
    assert!(
        !log.contains("127.0.0.") && !log.contains("10.77.0."),
        "{log}"
    );
    for event in ["client_started", "connected", "client_stopped"] {
        assert!(setup.events().contains(&event.to_owned()), "{log}");
    }
}

/// The whole loop in real time, with waiting and a stop from another thread.
#[test]
fn the_loop_runs_until_it_is_asked_to_stop() {
    let keys = Keys::new();
    let mut server = UdpServer::bind_loopback(keys.engine()).unwrap();
    let settings = keys.settings(server.local_addr().unwrap());
    let networks = FakeNetworks(Arc::new(Mutex::new(vec![link(1), link(2)])));
    let (device, peer) = FakeDevice::new(1_400).unwrap();
    let stop = device.shutdown_handle();
    let clock = multilink_engine::clock::Clock::start();
    let client = Client::new(settings, networks, device, Log::default(), clock.now_us());
    let status = client.status_handle();
    let thread = std::thread::spawn(move || run(client));

    let sent = packet(CLIENT, INTERNET, 700);
    let limit = Instant::now() + Duration::from_secs(10);
    let mut uploaded = Vec::new();
    let mut asked = false;
    while Instant::now() < limit && uploaded.is_empty() {
        let poll = server.poll(clock.now_us()).unwrap();
        uploaded.extend(poll.delivered.into_iter().map(|delivery| delivery.payload));
        if !asked && status.latest().state == State::Connected {
            asked = true;
            peer.enqueue(sent.clone()).unwrap();
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(uploaded, [sent]);
    stop.request_shutdown().unwrap();
    thread.join().unwrap().unwrap();
    assert_eq!(status.latest().state, State::Stopped);
}
