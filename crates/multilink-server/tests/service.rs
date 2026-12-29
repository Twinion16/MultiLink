//! The service with a fake tunnel device and real UDP over loopback.

#[path = "../../multilink-engine/tests/common/device_rules.rs"]
mod device_rules;

use std::collections::VecDeque;
use std::fs;
use std::io;
use std::net::{Ipv4Addr, UdpSocket};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use multilink_engine::{
    ClientConfig, ClientEngine, ClientPathConfig, ConnectionState, PacketDevice, UdpClient,
};
use multilink_proto::handshake::StaticKeypair;
use multilink_proto::{InitiatorConfig, Psk, generate_static_keypair};
use multilink_server::clock::Clock;
use multilink_server::config::Settings;
use multilink_server::keys::{encode_key, write_secret};
use multilink_server::service::Service;
use serde_json::Value;

const SERVER: Ipv4Addr = Ipv4Addr::new(10, 77, 0, 1);
const CLIENT: Ipv4Addr = Ipv4Addr::new(10, 77, 0, 2);
const INTERNET: Ipv4Addr = Ipv4Addr::new(203, 0, 113, 9);

#[derive(Default)]
struct FakeDevice {
    waiting: VecDeque<io::Result<Vec<u8>>>,
    written: Vec<Vec<u8>>,
    read_error: Option<io::ErrorKind>,
    write_error: Option<io::ErrorKind>,
    shutdowns: u32,
}

#[derive(Clone, Default)]
struct Device(Arc<Mutex<FakeDevice>>);

impl PacketDevice for Device {
    fn read_packet(&mut self) -> io::Result<Vec<u8>> {
        let mut device = self.0.lock().unwrap();
        if device.shutdowns > 0 {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        if let Some(kind) = device.read_error {
            return Err(kind.into());
        }
        let packet = device.waiting.pop_front();
        packet.unwrap_or_else(|| Err(io::ErrorKind::WouldBlock.into()))
    }

    fn write_packet(&mut self, packet: &[u8]) -> io::Result<()> {
        let mut device = self.0.lock().unwrap();
        if let Some(kind) = device.write_error {
            return Err(kind.into());
        }
        if device.shutdowns > 0 {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        if packet.first().is_none_or(|first| first >> 4 != 4) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        device.written.push(packet.to_vec());
        Ok(())
    }

    fn mtu(&self) -> u16 {
        1_400
    }

    fn shutdown(&mut self) -> io::Result<()> {
        self.0.lock().unwrap().shutdowns += 1;
        Ok(())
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

fn packet(source: Ipv4Addr, destination: Ipv4Addr, len: u16) -> Vec<u8> {
    let mut packet = vec![0x5a; usize::from(len)];
    packet[0] = 0x45;
    packet[2..4].copy_from_slice(&len.to_be_bytes());
    packet[12..16].copy_from_slice(&source.octets());
    packet[16..20].copy_from_slice(&destination.octets());
    packet
}

struct Setup {
    folder: PathBuf,
    clock: Clock,
    service: Service<Device, Log>,
    client: UdpClient,
    device: Device,
    log: Log,
}

impl Setup {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("multilink-service-{}-{name}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let server_key = generate_static_keypair().unwrap();
        let client_key = generate_static_keypair().unwrap();
        let psk = Psk::generate().unwrap();
        write_secret(&folder.join("server.key"), server_key.private.as_bytes()).unwrap();
        write_secret(&folder.join("psk.key"), psk.as_bytes()).unwrap();
        let config = include_str!("../server.example.toml")
            .replace("0.0.0.0:51820", "127.0.0.1:0")
            .replace(
                "REPLACE_WITH_CLIENT_PUBLIC_KEY",
                &encode_key(client_key.public.as_bytes()),
            );
        fs::write(folder.join("server.toml"), config).unwrap();
        let settings = Settings::load(&folder.join("server.toml")).unwrap();

        let (device, log) = (Device::default(), Log::default());
        let clock = Clock::start();
        let socket = UdpSocket::bind(settings.listen).unwrap();
        let service = Service::new(
            settings,
            socket,
            device.clone(),
            log.clone(),
            clock.now_us(),
        )
        .unwrap();
        let client = Self::client(&client_key, &server_key, psk, &service);
        Self {
            folder,
            clock,
            service,
            client,
            device,
            log,
        }
    }

    fn client(
        key: &StaticKeypair,
        server: &StaticKeypair,
        psk: Psk,
        service: &Service<Device, Log>,
    ) -> UdpClient {
        let identity = InitiatorConfig::new(key, server.public, psk);
        let paths = (0..2)
            .map(|path_id| ClientPathConfig::new(path_id, 50_000_000, 5_000))
            .collect();
        let engine = ClientEngine::new(ClientConfig::new(identity, "test", paths)).unwrap();
        UdpClient::bind_loopback(engine, service.socket().local_addr().unwrap()).unwrap()
    }

    /// Run both sides until the condition holds. Returns packets for the client.
    fn run_until(&mut self, mut done: impl FnMut(&mut Self, &[Vec<u8>]) -> bool) -> Vec<Vec<u8>> {
        let limit = Instant::now() + Duration::from_secs(5);
        let mut delivered = Vec::new();
        while Instant::now() < limit {
            self.service.turn(self.clock.now_us()).unwrap();
            delivered.extend(self.client.poll(self.clock.now_us()).unwrap().delivered);
            if done(self, &delivered) {
                return delivered;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("the condition was not reached in time");
    }

    fn connect(&mut self) {
        self.client.start(self.clock.now_us()).unwrap();
        self.run_until(|setup, _| {
            let now = setup.clock.now_us();
            let status = setup.service.status(now).unwrap();
            setup.client.connection_state() == ConnectionState::Connected
                && status.sessions.iter().any(|s| s.paths.len() == 2)
        });
    }

    fn log_lines(&self) -> Vec<Value> {
        String::from_utf8(self.log.0.lock().unwrap().clone())
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn packets_pass_in_both_directions() {
    let mut setup = Setup::new("both");
    setup.connect();
    let question = packet(CLIENT, INTERNET, 400);
    let now = setup.clock.now_us();
    setup.client.send_data(question.clone(), now).unwrap();
    setup.run_until(|setup, _| !setup.device.0.lock().unwrap().written.is_empty());
    assert_eq!(setup.device.0.lock().unwrap().written, [question]);

    let answer = packet(INTERNET, CLIENT, 1_400);
    let mut device = setup.device.0.lock().unwrap();
    device.waiting.push_back(Ok(answer.clone()));
    device.waiting.push_back(Ok(packet(INTERNET, SERVER, 100)));
    drop(device);
    let delivered = setup.run_until(|_, delivered| !delivered.is_empty());
    assert_eq!(delivered, [answer]);

    let status = setup.service.status(setup.clock.now_us()).unwrap();
    assert_eq!(status.traffic.from_clients_bytes, 400);
    assert_eq!(status.traffic.to_clients_packets, 2);
    assert_eq!(status.totals.no_route_drops, 1);
    assert_eq!(status.sessions[0].client.as_deref(), Some("laptop"));
    assert_eq!(status.sessions[0].address, Some(CLIENT));
}

#[test]
fn a_write_error_loses_one_packet_and_nothing_else() {
    let mut setup = Setup::new("write");
    setup.connect();
    let kinds = [
        io::ErrorKind::WouldBlock,
        io::ErrorKind::InvalidInput,
        io::ErrorKind::Other,
    ];
    for (lost, kind) in (1..).zip(kinds) {
        setup.device.0.lock().unwrap().write_error = Some(kind);
        let now = setup.clock.now_us();
        let packet = packet(CLIENT, INTERNET, 100);
        setup.client.send_data(packet, now).unwrap();
        setup.run_until(|setup, _| {
            let status = setup.service.status(setup.clock.now_us()).unwrap();
            status.traffic.device_write_errors == lost
        });
    }
    setup.device.0.lock().unwrap().write_error = None;
    let now = setup.clock.now_us();
    let next = packet(CLIENT, INTERNET, 200);
    setup.client.send_data(next.clone(), now).unwrap();
    setup.run_until(|setup, _| !setup.device.0.lock().unwrap().written.is_empty());
    assert_eq!(setup.device.0.lock().unwrap().written, [next], "no retry");
}

#[test]
fn writing_to_a_device_that_is_gone_stops_the_service_cleanly() {
    let mut setup = Setup::new("gone");
    setup.connect();
    setup.device.0.lock().unwrap().write_error = Some(io::ErrorKind::BrokenPipe);
    let now = setup.clock.now_us();
    let packet = packet(CLIENT, INTERNET, 100);
    setup.client.send_data(packet, now).unwrap();
    let limit = Instant::now() + Duration::from_secs(5);
    let error = loop {
        assert!(Instant::now() < limit, "the service did not stop");
        if let Err(error) = setup.service.turn(setup.clock.now_us()) {
            break error;
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    assert!(error.to_string().contains("tunnel device"), "{error}");
    let status = setup.service.status(setup.clock.now_us()).unwrap();
    assert_eq!(status.traffic.device_write_errors, 0, "not a lost packet");

    // The device still fails while the service says goodbye.
    let now = setup.clock.now_us();
    setup.service.shutdown("error", now).unwrap();
    assert_eq!(setup.device.0.lock().unwrap().shutdowns, 1);
    while setup.client.connection_state() == ConnectionState::Connected {
        assert!(Instant::now() < limit, "the client did not notice");
        setup.client.poll(setup.clock.now_us()).unwrap();
    }
    let lines = setup.log_lines();
    assert!(lines.iter().any(|line| line["event"] == "server_stopped"));
}

#[test]
fn the_fake_device_follows_the_shared_rules() {
    device_rules::check(&mut Device::default());
}

#[test]
fn a_damaged_packet_from_the_device_is_counted_and_skipped() {
    let mut setup = Setup::new("damaged");
    setup.connect();
    let answer = packet(INTERNET, CLIENT, 300);
    let mut device = setup.device.0.lock().unwrap();
    for _ in 0..2 {
        let damaged = Err(io::ErrorKind::InvalidData.into());
        device.waiting.push_back(damaged);
    }
    device.waiting.push_back(Ok(answer.clone()));
    drop(device);
    let delivered = setup.run_until(|_, delivered| !delivered.is_empty());
    assert_eq!(delivered, [answer]);
    let status = setup.service.status(setup.clock.now_us()).unwrap();
    assert_eq!(status.traffic.device_read_errors, 2);
    assert_eq!(status.traffic.to_clients_packets, 1);
}

#[test]
fn a_read_error_ends_the_service() {
    let mut setup = Setup::new("read");
    setup.connect();
    setup.device.0.lock().unwrap().read_error = Some(io::ErrorKind::BrokenPipe);
    let error = setup.service.turn(setup.clock.now_us()).unwrap_err();
    assert!(error.to_string().contains("tunnel device"), "{error}");
}

#[test]
fn the_status_file_is_complete_json() {
    let mut setup = Setup::new("status");
    setup.connect();
    let file = setup.folder.join("status.json");
    setup.run_until(|_, _| {
        let status: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        status["sessions"][0]["paths"][1]["health"] == "ready"
    });
}

#[test]
fn a_service_with_work_to_do_wakes_up_in_time() {
    let mut setup = Setup::new("wake");
    setup.connect();
    // More than the paths can carry at once: the rest waits for the pacing.
    let reply = packet(INTERNET, CLIENT, 1_400);
    setup.device.0.lock().unwrap().waiting = (0..256).map(|_| Ok(reply.clone())).collect();
    let now = setup.clock.now_us();
    setup.service.turn(now).unwrap();
    let wait = setup.service.next_turn_us() - now;
    assert!(wait <= 50_000, "{wait} us");
}

#[test]
fn stopping_tells_the_client_and_the_log_has_no_secrets() {
    let mut setup = Setup::new("stop");
    setup.connect();
    let secret_payload = packet(CLIENT, INTERNET, 100);
    let now = setup.clock.now_us();
    setup.client.send_data(secret_payload, now).unwrap();
    setup.run_until(|setup, _| !setup.device.0.lock().unwrap().written.is_empty());
    let now = setup.clock.now_us();
    setup.service.shutdown("signal", now).unwrap();
    assert_eq!(setup.device.0.lock().unwrap().shutdowns, 1);
    let limit = Instant::now() + Duration::from_secs(1);
    while setup.client.connection_state() == ConnectionState::Connected {
        assert!(Instant::now() < limit, "the client did not notice");
        setup.client.poll(setup.clock.now_us()).unwrap();
    }

    let events: Vec<_> = setup
        .log_lines()
        .iter()
        .map(|line| line["event"].as_str().unwrap().to_owned())
        .collect();
    for expected in [
        "server_started",
        "session_opened",
        "path_registered",
        "session_closed",
        "server_stopped",
    ] {
        assert!(events.iter().any(|event| event == expected), "{expected}");
    }
    let log = String::from_utf8(setup.log.0.lock().unwrap().clone()).unwrap();
    for file in ["server.key", "psk.key"] {
        let secret = fs::read_to_string(setup.folder.join(file)).unwrap();
        assert!(!log.contains(secret.trim()));
    }
    assert!(!log.contains("5a5a5a") && !log.contains("90, 90"));
}
