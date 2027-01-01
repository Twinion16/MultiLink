//! Real UDP socket integration and acceptance checks for `multilink-server`.
//!
//! Exercises `multilink-server` CLI key generation, `Settings::load`,
//! `multilink_server::service::Service`, `UdpServer`, and `UdpClient` over real
//! loopback `std::net::UdpSocket` sockets with an in-memory `PacketDevice` on
//! platforms without `/dev/net/tun`. All results are labeled **local**.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io::{self, ErrorKind};
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use multilink_engine::{
    ClientConfig, ClientEngine, ClientPathConfig, ConnectionState, InnerAddressing, PacketDevice,
    ServerConfig, ServerEngine, UdpClient, UdpServer,
};
use multilink_proto::handshake::StaticKeypair;
use multilink_proto::{
    DEFAULT_INNER_MTU, HealthState, InitiatorConfig, PrivateKey, Psk, ResponderConfig,
    generate_static_keypair,
};
use multilink_server::config::Settings;
use multilink_server::keys::encode_key;
use multilink_server::service::Service;

const CLIENT_INNER: Ipv4Addr = Ipv4Addr::new(10, 77, 0, 2);
const REMOTE_PEER: Ipv4Addr = Ipv4Addr::new(198, 51, 100, 1);
const LOCALHOST: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 0);

struct TempFolder(PathBuf);

impl TempFolder {
    fn new(name: &str) -> Self {
        let unique = format!(
            "ml-server-udp-{name}-{}-{:?}",
            std::process::id(),
            thread::current().id()
        );
        let path = std::env::temp_dir().join(unique);
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp test folder");
        Self(path)
    }

    fn path(&self, child: &str) -> PathBuf {
        self.0.join(child)
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct TunState {
    outbound_from_os: VecDeque<Vec<u8>>,
    inbound_to_os: Vec<Vec<u8>>,
    mtu: u16,
    closed: bool,
}

#[derive(Clone)]
struct SharedFakeTun(Arc<Mutex<TunState>>);

impl SharedFakeTun {
    fn new(mtu: u16) -> Self {
        Self(Arc::new(Mutex::new(TunState {
            mtu,
            ..TunState::default()
        })))
    }

    fn push_return_packet(&self, packet: Vec<u8>) {
        self.0.lock().unwrap().outbound_from_os.push_back(packet);
    }

    fn delivered_packets(&self) -> Vec<Vec<u8>> {
        self.0.lock().unwrap().inbound_to_os.clone()
    }
}

impl PacketDevice for SharedFakeTun {
    fn read_packet(&mut self) -> io::Result<Vec<u8>> {
        let mut state = self.0.lock().unwrap();
        if state.closed {
            return Err(io::Error::from(ErrorKind::BrokenPipe));
        }
        state
            .outbound_from_os
            .pop_front()
            .ok_or_else(|| io::Error::from(ErrorKind::WouldBlock))
    }

    fn write_packet(&mut self, packet: &[u8]) -> io::Result<()> {
        let mut state = self.0.lock().unwrap();
        if state.closed {
            return Err(io::Error::from(ErrorKind::BrokenPipe));
        }
        state.inbound_to_os.push(packet.to_vec());
        Ok(())
    }

    fn mtu(&self) -> u16 {
        self.0.lock().unwrap().mtu
    }

    fn shutdown(&mut self) -> io::Result<()> {
        self.0.lock().unwrap().closed = true;
        Ok(())
    }
}

/// Real OS UDP loopback relay sitting between `UdpClient` path sockets and `Service`/`UdpServer`.
/// Each distinct client source socket gets its own real forwarding `UdpSocket` to the server.
#[derive(Default)]
struct RelayRules {
    blocked_client_ports: BTreeMap<u16, bool>,
    hold_data_from_port: BTreeMap<u16, bool>,
    held_datagrams: Vec<(u16, Vec<u8>)>,
    tamper_next_data_from_port: BTreeMap<u16, bool>,
    replay_next_data_from_port: BTreeMap<u16, bool>,
}

struct UdpRelay {
    front_addr: SocketAddr,
    rules: Arc<Mutex<RelayRules>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl UdpRelay {
    fn start(server_addr: SocketAddr) -> Self {
        let front = UdpSocket::bind(LOCALHOST).expect("bind relay front socket");
        front
            .set_nonblocking(true)
            .expect("relay front nonblocking");
        let front_addr = front.local_addr().expect("relay front addr");
        let rules = Arc::new(Mutex::new(RelayRules::default()));
        let rules_bg = Arc::clone(&rules);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            let mut client_to_upstream: BTreeMap<SocketAddr, UdpSocket> = BTreeMap::new();
            let mut buf = [0u8; 65_536];
            while !stop_bg.load(Ordering::Relaxed) {
                let mut did_work = false;

                // Release any previously held datagrams whose hold flag was cleared.
                let to_release = {
                    let mut guard = rules_bg.lock().unwrap();
                    let mut release = Vec::new();
                    let mut keep = Vec::new();
                    for (port, pkt) in std::mem::take(&mut guard.held_datagrams) {
                        if guard
                            .hold_data_from_port
                            .get(&port)
                            .copied()
                            .unwrap_or(false)
                        {
                            keep.push((port, pkt));
                        } else {
                            release.push((port, pkt));
                        }
                    }
                    guard.held_datagrams = keep;
                    release
                };
                for (port, pkt) in to_release {
                    if let Some((_, sock)) = client_to_upstream
                        .iter()
                        .find(|(addr, _)| addr.port() == port)
                    {
                        let _ = sock.send_to(&pkt, server_addr);
                        did_work = true;
                    }
                }

                while let Ok((len, client_addr)) = front.recv_from(&mut buf) {
                    did_work = true;
                    let pkt = buf[..len].to_vec();
                    let port = client_addr.port();
                    let upstream = client_to_upstream.entry(client_addr).or_insert_with(|| {
                        let sock = UdpSocket::bind(LOCALHOST).expect("bind relay upstream");
                        sock.set_nonblocking(true)
                            .expect("relay upstream nonblocking");
                        sock
                    });

                    let is_data = pkt.len() >= 4 && pkt[0] == b'M' && pkt[1] == b'L' && pkt[3] == 4;
                    let mut send_copies: Vec<Vec<u8>> = Vec::new();
                    {
                        let mut guard = rules_bg.lock().unwrap();
                        if guard
                            .blocked_client_ports
                            .get(&port)
                            .copied()
                            .unwrap_or(false)
                        {
                            continue;
                        }
                        if is_data
                            && guard
                                .tamper_next_data_from_port
                                .remove(&port)
                                .unwrap_or(false)
                        {
                            let mut corrupted = pkt.clone();
                            if let Some(last) = corrupted.last_mut() {
                                *last ^= 0x01;
                            }
                            let _ = upstream.send_to(&corrupted, server_addr);
                            // Also keep the genuine datagram unless caller expects it dropped; here
                            // tamper before sending genuine so replay/validity continues cleanly.
                        }
                        if is_data
                            && guard
                                .hold_data_from_port
                                .get(&port)
                                .copied()
                                .unwrap_or(false)
                        {
                            guard.held_datagrams.push((port, pkt));
                            continue;
                        }
                        send_copies.push(pkt.clone());
                        if is_data
                            && guard
                                .replay_next_data_from_port
                                .remove(&port)
                                .unwrap_or(false)
                        {
                            send_copies.push(pkt);
                        }
                    }
                    for copy in send_copies {
                        let _ = upstream.send_to(&copy, server_addr);
                    }
                }

                for (&client_addr, upstream) in &client_to_upstream {
                    while let Ok((len, _)) = upstream.recv_from(&mut buf) {
                        did_work = true;
                        let blocked = {
                            let guard = rules_bg.lock().unwrap();
                            guard
                                .blocked_client_ports
                                .get(&client_addr.port())
                                .copied()
                                .unwrap_or(false)
                        };
                        if !blocked {
                            let _ = front.send_to(&buf[..len], client_addr);
                        }
                    }
                }

                if !did_work {
                    thread::sleep(Duration::from_millis(1));
                }
            }
        });

        Self {
            front_addr,
            rules,
            stop,
            handle: Some(handle),
        }
    }

    fn set_blocked(&self, client_port: u16, blocked: bool) {
        self.rules
            .lock()
            .unwrap()
            .blocked_client_ports
            .insert(client_port, blocked);
    }

    fn set_hold_data(&self, client_port: u16, hold: bool) {
        self.rules
            .lock()
            .unwrap()
            .hold_data_from_port
            .insert(client_port, hold);
    }

    fn tamper_next_data(&self, client_port: u16) {
        self.rules
            .lock()
            .unwrap()
            .tamper_next_data_from_port
            .insert(client_port, true);
    }

    fn replay_next_data(&self, client_port: u16) {
        self.rules
            .lock()
            .unwrap()
            .replay_next_data_from_port
            .insert(client_port, true);
    }
}

impl Drop for UdpRelay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn ipv4_packet(src: Ipv4Addr, dst: Ipv4Addr, seq_tag: u32, payload_len: usize) -> Vec<u8> {
    let total_len = 20 + 4 + payload_len;
    let mut pkt = vec![0u8; total_len];
    pkt[0] = 0x45;
    pkt[2..4].copy_from_slice(&(total_len as u16).to_be_bytes());
    pkt[8] = 64;
    pkt[9] = 17;
    pkt[12..16].copy_from_slice(&src.octets());
    pkt[16..20].copy_from_slice(&dst.octets());
    pkt[20..24].copy_from_slice(&seq_tag.to_be_bytes());
    for (idx, b) in pkt[24..].iter_mut().enumerate() {
        *b = (seq_tag.wrapping_add(idx as u32) & 0xFF) as u8;
    }
    pkt
}

fn decode_tag(pkt: &[u8]) -> u32 {
    u32::from_be_bytes(pkt[20..24].try_into().expect("4-byte seq tag"))
}

fn mapped_ipv4(addr: Ipv4Addr) -> [u8; 16] {
    let mut out = [0u8; 16];
    out[10] = 0xff;
    out[11] = 0xff;
    out[12..].copy_from_slice(&addr.octets());
    out
}

fn decode_hex_32(text: &str) -> [u8; 32] {
    let trimmed = text.trim();
    assert_eq!(trimmed.len(), 64, "expected 64-char hex key");
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&trimmed[2 * i..2 * i + 2], 16).expect("hex byte");
    }
    out
}

fn read_secret_32(path: &Path) -> [u8; 32] {
    decode_hex_32(&fs::read_to_string(path).expect("read secret file"))
}

fn write_secret_32(path: &Path, bytes: &[u8; 32]) {
    use std::io::Write;
    let encoded = encode_key(bytes);
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(path).expect("open secret file");
    writeln!(file, "{}", *encoded).expect("write secret file");
}

fn run_cli_new_key(path: &Path) -> String {
    let exe = env!("CARGO_BIN_EXE_multilink-server");
    let out = Command::new(exe)
        .arg("new-key")
        .arg(path)
        .output()
        .expect("run multilink-server new-key");
    assert!(out.status.success(), "new-key failed: {:?}", out);
    String::from_utf8(out.stdout)
        .expect("utf8")
        .trim()
        .to_owned()
}

fn run_cli_new_psk(path: &Path) {
    let exe = env!("CARGO_BIN_EXE_multilink-server");
    let out = Command::new(exe)
        .arg("new-psk")
        .arg(path)
        .output()
        .expect("run multilink-server new-psk");
    assert!(out.status.success(), "new-psk failed: {:?}", out);
    assert!(out.stdout.is_empty(), "new-psk must not print secret");
}

fn run_cli_check(config_path: &Path) {
    let exe = env!("CARGO_BIN_EXE_multilink-server");
    let out = Command::new(exe)
        .arg("check")
        .arg(config_path)
        .output()
        .expect("run multilink-server check");
    assert!(out.status.success(), "check failed: {:?}", out);
}

fn make_client_config(
    server_pub_hex: &str,
    client_priv: &[u8; 32],
    psk_bytes: &[u8; 32],
    path_count: u8,
) -> ClientConfig {
    let client_keypair =
        StaticKeypair::from_private(PrivateKey::from_bytes(*client_priv)).expect("client keypair");
    let server_pub = multilink_proto::PublicKey::from_bytes(decode_hex_32(server_pub_hex));
    let initiator = InitiatorConfig::new(&client_keypair, server_pub, Psk::from_bytes(*psk_bytes));
    let paths = (0..path_count)
        .map(|id| {
            ClientPathConfig::new(id, 50_000_000, 10_000).with_link(
                u32::from(id) + 1,
                mapped_ipv4(CLIENT_INNER),
                DEFAULT_INNER_MTU,
                format!("local-path-{id}"),
            )
        })
        .collect();
    let mut cfg = ClientConfig::new(initiator, "acceptance-client", paths);
    cfg.heartbeat_interval_us = 100_000;
    cfg.dead_probe_interval_us = 200_000;
    cfg
}

fn write_server_config_for(
    folder: &TempFolder,
    listen: SocketAddr,
    client_pub_hex: &str,
    server_key_path: &Path,
    psk_path: &Path,
    status_path: &Path,
) -> PathBuf {
    let example = include_str!("../server.example.toml");
    let cfg = example
        .replace("0.0.0.0:51820", &listen.to_string())
        .replace(
            "/etc/multilink/server.key",
            &server_key_path.to_string_lossy().replace('\\', "/"),
        )
        .replace(
            "/etc/multilink/psk.key",
            &psk_path.to_string_lossy().replace('\\', "/"),
        )
        .replace(
            "/run/multilink/status.json",
            &status_path.to_string_lossy().replace('\\', "/"),
        )
        .replace("REPLACE_WITH_CLIENT_PUBLIC_KEY", client_pub_hex);
    let cfg_path = folder.path("server.toml");
    fs::write(&cfg_path, cfg).expect("write server.toml");
    cfg_path
}

fn connect_client_and_service(
    service: &mut Service<SharedFakeTun, &mut Vec<u8>>,
    client: &mut UdpClient,
    now_us: &mut u64,
) {
    client.start(*now_us).expect("client start");
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        *now_us += 10_000;
        service.turn(*now_us).expect("service turn");
        client.poll(*now_us).expect("client poll");
        if client.connection_state() == ConnectionState::Connected {
            let m = client.metrics(*now_us);
            if m.paths.len() == 2
                && m.path_acks_received.len() == 2
                && m.paths.iter().all(|p| p.heartbeat_successes >= 1)
            {
                return;
            }
        }
        thread::sleep(Duration::from_millis(2));
    }
    panic!("client and service did not connect two ready paths in time");
}

#[test]
fn real_udp_cli_keys_settings_service_multipath_forwarding_and_return_traffic() {
    let folder = TempFolder::new("forwarding");
    let srv_key_path = folder.path("server.key");
    let cli_key_path = folder.path("client.key");
    let psk_path = folder.path("psk.key");
    let status_path = folder.path("status.json");

    let srv_pub_hex = run_cli_new_key(&srv_key_path);
    let cli_pub_hex = run_cli_new_key(&cli_key_path);
    run_cli_new_psk(&psk_path);

    let srv_sock = UdpSocket::bind(LOCALHOST).expect("bind server socket");
    srv_sock.set_nonblocking(true).expect("server nonblocking");
    let srv_addr = srv_sock.local_addr().expect("server addr");

    let cfg_path = write_server_config_for(
        &folder,
        srv_addr,
        &cli_pub_hex,
        &srv_key_path,
        &psk_path,
        &status_path,
    );
    run_cli_check(&cfg_path);

    let settings = Settings::load(&cfg_path).expect("load generated server config");

    let tun = SharedFakeTun::new(DEFAULT_INNER_MTU);
    let mut log_bytes = Vec::new();
    let mut now_us = 1_000_000_000u64;
    let mut service =
        Service::new(settings, srv_sock, tun.clone(), &mut log_bytes, now_us).expect("service");

    let relay = UdpRelay::start(srv_addr);
    let client_cfg = make_client_config(
        &srv_pub_hex,
        &read_secret_32(&cli_key_path),
        &read_secret_32(&psk_path),
        2,
    );
    let mut client = UdpClient::bind_loopback(
        ClientEngine::new(client_cfg).expect("engine"),
        relay.front_addr,
    )
    .expect("client bind");

    connect_client_and_service(&mut service, &mut client, &mut now_us);

    // Trigger status.json refresh after 1 second.
    now_us += 1_100_000;
    service.turn(now_us).expect("status refresh");
    client.poll(now_us).expect("client heartbeat poll");

    let status_text = fs::read_to_string(&status_path).expect("read status.json");
    let status: serde_json::Value = serde_json::from_str(&status_text).expect("parse status json");
    assert_eq!(status["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(status["sessions"][0]["client"], "laptop");
    assert_eq!(status["sessions"][0]["paths"].as_array().unwrap().len(), 2);

    // Spoofed inner source IP must be dropped by InnerAddressing::Assigned before writing to TUN.
    let spoofed = ipv4_packet(Ipv4Addr::new(10, 77, 0, 99), REMOTE_PEER, 999, 64);
    client.send_data(spoofed, now_us).expect("send spoofed");
    for _ in 0..8 {
        now_us += 5_000;
        service.turn(now_us).expect("turn");
        client.poll(now_us).expect("poll");
        thread::sleep(Duration::from_millis(1));
    }
    assert!(
        tun.delivered_packets().is_empty(),
        "spoofed packet leaked to TUN"
    );

    // Send genuine client->server IPv4 packets across both paths.
    for tag in 0..12u32 {
        let pkt = ipv4_packet(CLIENT_INNER, REMOTE_PEER, tag, 128);
        client.send_data(pkt, now_us).expect("send forward packet");
        now_us += 2_000;
        service.turn(now_us).expect("service forward turn");
        client.poll(now_us).expect("client poll");
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while tun.delivered_packets().len() < 12 && Instant::now() < deadline {
        now_us += 5_000;
        service.turn(now_us).expect("drain forward");
        client.poll(now_us).expect("drain client");
        thread::sleep(Duration::from_millis(1));
    }
    let forward_tags: Vec<u32> = tun
        .delivered_packets()
        .iter()
        .map(|p| decode_tag(p))
        .collect();
    assert_eq!(forward_tags, (0..12).collect::<Vec<_>>());
    let path_counts: Vec<u64> = client
        .metrics(now_us)
        .paths
        .iter()
        .map(|p| p.scheduled_packets)
        .collect();
    assert!(
        path_counts.iter().all(|&c| c > 0),
        "expected both paths used: {path_counts:?}"
    );

    // Enqueue return traffic in TUN -> Service routes to session -> UdpClient receives decrypted packets.
    for tag in 100..108u32 {
        tun.push_return_packet(ipv4_packet(REMOTE_PEER, CLIENT_INNER, tag, 160));
    }
    let mut returned = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(2);
    while returned.len() < 8 && Instant::now() < deadline {
        now_us += 5_000;
        service.turn(now_us).expect("service return turn");
        let poll = client.poll(now_us).expect("client return poll");
        returned.extend(poll.delivered.into_iter().map(|p| decode_tag(&p)));
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(returned, (100..108).collect::<Vec<_>>());

    // Graceful client disconnect removes session cleanly.
    client.disconnect(now_us).expect("disconnect");
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        now_us += 250_000;
        service.turn(now_us).expect("turn after disconnect");
        let status_after: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&status_path).unwrap()).unwrap();
        if status_after["sessions"].as_array().unwrap().is_empty() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "session remained in status.json after disconnect: {status_after}"
        );
        thread::sleep(Duration::from_millis(2));
    }

    service
        .shutdown("server shutdown", now_us)
        .expect("shutdown");

    // Verify private secrets do not appear anywhere in the JSON journal log.
    let log_str = String::from_utf8(log_bytes).expect("log utf8");
    let srv_priv_hex = encode_key(&read_secret_32(&srv_key_path));
    let cli_priv_hex = encode_key(&read_secret_32(&cli_key_path));
    let psk_hex = encode_key(&read_secret_32(&psk_path));
    assert!(!log_str.contains(&*srv_priv_hex));
    assert!(!log_str.contains(&*cli_priv_hex));
    assert!(!log_str.contains(&*psk_hex));
    assert!(log_str.contains("server_started"));
}

#[test]
fn real_udp_aead_tamper_replay_and_unauthorized_client_are_rejected() {
    let server_key = generate_static_keypair().expect("server key");
    let client_key = generate_static_keypair().expect("client key");
    let rogue_key = generate_static_keypair().expect("rogue key");
    let psk = Psk::from_bytes([0x5A; 32]);
    let wrong_psk = Psk::from_bytes([0xA5; 32]);

    let responder = ResponderConfig::new(&server_key, vec![client_key.public], psk.clone());
    let mut server_cfg = ServerConfig::new(responder, InnerAddressing::Unchecked, "udp-sec-srv");
    server_cfg.heartbeat_interval_us = 100_000;
    let mut server = UdpServer::bind_loopback(ServerEngine::new(server_cfg).unwrap()).unwrap();
    let server_addr = server.local_addr().unwrap();

    // 1. Rogue client public key is rejected immediately; an allowlisted client key with
    //    the wrong PSK fails Noise IKpsk2 at HANDSHAKE_RESP (PSK mixes in message 2) and its
    //    unconfirmed session expires after UNCONFIRMED_TIMEOUT_US (10s) without routing traffic.
    let mut cfg_rogue = ClientConfig::new(
        InitiatorConfig::new(&rogue_key, server_key.public, psk.clone()),
        "rogue",
        vec![ClientPathConfig::new(0, 10_000_000, 10_000)],
    );
    cfg_rogue.heartbeat_interval_us = 100_000;
    let mut rogue_client =
        UdpClient::bind_loopback(ClientEngine::new(cfg_rogue).unwrap(), server_addr)
            .expect("bind rogue client");
    rogue_client.start(10_000).unwrap();
    for step in 0..8 {
        let now = 10_000 + step * 5_000;
        server.poll(now).unwrap();
        rogue_client.poll(now).unwrap();
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(server.session_count(), 0);
    assert!(server.metrics(50_000).handshake_rejections >= 1);

    let mut cfg_wrong_psk = ClientConfig::new(
        InitiatorConfig::new(&client_key, server_key.public, wrong_psk),
        "wrong-psk",
        vec![ClientPathConfig::new(0, 10_000_000, 10_000)],
    );
    cfg_wrong_psk.heartbeat_interval_us = 100_000;
    let mut bad_psk_client =
        UdpClient::bind_loopback(ClientEngine::new(cfg_wrong_psk).unwrap(), server_addr)
            .expect("bind bad psk client");
    bad_psk_client.start(55_000).unwrap();
    for step in 0..8 {
        let now = 55_000 + step * 5_000;
        server.poll(now).unwrap();
        bad_psk_client.poll(now).unwrap();
        thread::sleep(Duration::from_millis(1));
    }
    assert_ne!(
        bad_psk_client.connection_state(),
        ConnectionState::Connected
    );
    // Once UNCONFIRMED_TIMEOUT_US (10s) elapses without authenticated traffic, the server
    // evicts the unconfirmed session.
    server.poll(10_100_000).unwrap();
    assert_eq!(server.session_count(), 0);

    // Malformed UDP datagram to the real server socket is counted and ignored safely.
    let probe_sock = UdpSocket::bind(LOCALHOST).unwrap();
    probe_sock
        .send_to(b"not-a-multilink-packet", server_addr)
        .unwrap();
    thread::sleep(Duration::from_millis(5));
    server.poll(10_105_000).unwrap();
    assert!(server.metrics(10_105_000).malformed_datagrams >= 1);

    // 2. Authorized client via relay: test AEAD bit-flip tamper + replay protection over real UDP.
    let relay = UdpRelay::start(server_addr);
    let mut ok_cfg = ClientConfig::new(
        InitiatorConfig::new(&client_key, server_key.public, psk),
        "auth-client",
        vec![ClientPathConfig::new(0, 50_000_000, 10_000)],
    );
    ok_cfg.heartbeat_interval_us = 100_000;
    let mut client = UdpClient::bind_loopback(ClientEngine::new(ok_cfg).unwrap(), relay.front_addr)
        .expect("bind ok client");
    let client_port = client.local_addrs()[&0].port();

    let mut now = 10_200_000u64;
    client.start(now).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        now += 5_000;
        server.poll(now).unwrap();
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
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(client.connection_state(), ConnectionState::Connected);
    assert_eq!(client.metrics(now).paths[0].health, HealthState::Ready);

    // Next DATA datagram is tampered once AND replayed once by the real UDP relay.
    relay.tamper_next_data(client_port);
    relay.replay_next_data(client_port);

    let first_payload = vec![0x11; 96];
    let second_payload = vec![0x22; 96];
    client.send_data(first_payload.clone(), now).unwrap();
    let mut delivered = Vec::new();
    for _ in 0..16 {
        now += 2_000;
        delivered.extend(
            server
                .poll(now)
                .unwrap()
                .delivered
                .into_iter()
                .map(|d| d.payload),
        );
        client.poll(now).unwrap();
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(
        delivered,
        vec![first_payload],
        "tampered copy must fail AEAD and replayed copy must deliver at most once"
    );
    let m = server.metrics(now);
    assert!(m.sessions[0].transport.aead_failures >= 1);
    assert!(m.sessions[0].transport.replay_duplicates >= 1);

    // Stream remains usable after both attacks.
    client.send_data(second_payload.clone(), now).unwrap();
    delivered.clear();
    for _ in 0..16 {
        now += 2_000;
        delivered.extend(
            server
                .poll(now)
                .unwrap()
                .delivered
                .into_iter()
                .map(|d| d.payload),
        );
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(delivered, vec![second_payload]);
}

#[test]
fn real_udp_multipath_out_of_order_loss_timeout_and_path_recovery() {
    let folder = TempFolder::new("multipath-recovery");
    let srv_key_path = folder.path("server.key");
    let cli_key_path = folder.path("client.key");
    let psk_path = folder.path("psk.key");
    let status_path = folder.path("status.json");

    let srv_key = generate_static_keypair().expect("server key");
    let cli_key = generate_static_keypair().expect("client key");
    let psk_bytes = [0x3Cu8; 32];
    write_secret_32(&srv_key_path, srv_key.private.as_bytes());
    write_secret_32(&cli_key_path, cli_key.private.as_bytes());
    write_secret_32(&psk_path, &psk_bytes);
    let srv_pub_hex = encode_key(srv_key.public.as_bytes());
    let cli_pub_hex = encode_key(cli_key.public.as_bytes());

    let srv_sock = UdpSocket::bind(LOCALHOST).unwrap();
    srv_sock.set_nonblocking(true).unwrap();
    let srv_addr = srv_sock.local_addr().unwrap();
    let cfg_path = write_server_config_for(
        &folder,
        srv_addr,
        &cli_pub_hex,
        &srv_key_path,
        &psk_path,
        &status_path,
    );
    let settings = Settings::load(&cfg_path).unwrap();

    let tun = SharedFakeTun::new(DEFAULT_INNER_MTU);
    let mut log_bytes = Vec::new();
    let mut now_us = 5_000_000_000u64;
    let mut service =
        Service::new(settings, srv_sock, tun.clone(), &mut log_bytes, now_us).unwrap();

    let relay = UdpRelay::start(srv_addr);
    let client_cfg = make_client_config(&srv_pub_hex, cli_key.private.as_bytes(), &psk_bytes, 2);
    let mut client =
        UdpClient::bind_loopback(ClientEngine::new(client_cfg).unwrap(), relay.front_addr).unwrap();
    connect_client_and_service(&mut service, &mut client, &mut now_us);

    let initial_session = client.metrics(now_us).session_id.expect("session id");
    let addrs = client.local_addrs();
    let port0 = addrs[&0];
    let port1 = addrs[&1];

    // 1. Out-of-order multipath delivery across two real UDP paths.
    // First packet initializes the stream's ReorderBuffer starting sequence before path 0 is held.
    client
        .send_data(ipv4_packet(CLIENT_INNER, REMOTE_PEER, 0, 100), now_us)
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while tun.delivered_packets().is_empty() && Instant::now() < deadline {
        now_us += 1_000;
        service.turn(now_us).unwrap();
        client.poll(now_us).unwrap();
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(tun.delivered_packets().len(), 1);

    relay.set_hold_data(port0.port(), true);
    for tag in 1..21u32 {
        let pkt = ipv4_packet(CLIENT_INNER, REMOTE_PEER, tag, 100);
        client.send_data(pkt, now_us).unwrap();
    }
    // Path 1 packets arrive first while path 0 packets stay buffered in the relay (advance < 5ms hold limit).
    for _ in 0..4 {
        now_us += 500;
        service.turn(now_us).unwrap();
        client.poll(now_us).unwrap();
        thread::sleep(Duration::from_millis(2));
    }
    let buffered_before_release = tun.delivered_packets().len();
    assert!(
        buffered_before_release < 21,
        "held path 0 packets should leave buffered gaps until release"
    );

    relay.set_hold_data(port0.port(), false);
    let deadline = Instant::now() + Duration::from_secs(2);
    while tun.delivered_packets().len() < 21 && Instant::now() < deadline {
        now_us += 2_000;
        service.turn(now_us).unwrap();
        client.poll(now_us).unwrap();
        thread::sleep(Duration::from_millis(1));
    }
    let delivered_tags: Vec<u32> = tun
        .delivered_packets()
        .iter()
        .map(|p| decode_tag(p))
        .collect();
    assert_eq!(
        delivered_tags,
        (0..21).collect::<Vec<_>>(),
        "server ReorderBuffer must reassemble out-of-order real UDP paths in exact order"
    );

    // 2. Packet loss & heartbeat timeout: blackhole path 1 over real UDP until Dead, verify failover.
    relay.set_blocked(port1.port(), true);
    for _ in 0..15 {
        now_us += 60_000;
        service.turn(now_us).unwrap();
        client.poll(now_us).unwrap();
        thread::sleep(Duration::from_millis(2));
    }
    let m_dead = client.metrics(now_us);
    assert_eq!(m_dead.session_id, Some(initial_session), "session survives");
    assert_eq!(m_dead.paths[0].health, HealthState::Ready);
    assert_eq!(
        m_dead.paths[1].health,
        HealthState::Dead,
        "blackholed UDP path 1 should reach Dead"
    );

    // Traffic continues reliably over path 0 while path 1 is Dead.
    for tag in 21..27u32 {
        client
            .send_data(ipv4_packet(CLIENT_INNER, REMOTE_PEER, tag, 100), now_us)
            .unwrap();
        now_us += 2_000;
        service.turn(now_us).unwrap();
        client.poll(now_us).unwrap();
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while tun.delivered_packets().len() < 27 && Instant::now() < deadline {
        now_us += 5_000;
        service.turn(now_us).unwrap();
        client.poll(now_us).unwrap();
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(
        tun.delivered_packets()
            .iter()
            .map(|p| decode_tag(p))
            .collect::<Vec<_>>(),
        (0..27).collect::<Vec<_>>()
    );
    let sent_p1_while_dead = client.metrics(now_us).paths[1].scheduled_packets;

    // 3. Unblock path 1: real UDP PING/PONG probes bring path 1 back to Ready in same session.
    relay.set_blocked(port1.port(), false);
    let mut recovered = false;
    for _ in 0..100 {
        now_us += 10_000;
        service.turn(now_us).unwrap();
        client.poll(now_us).unwrap();
        thread::sleep(Duration::from_millis(2));
        let m = client.metrics(now_us);
        if m.paths[1].health == HealthState::Ready {
            recovered = true;
            assert_eq!(m.session_id, Some(initial_session));
            break;
        }
    }
    assert!(
        recovered,
        "blocked path 1 did not recover to Ready via UDP probes: {:?}",
        client.metrics(now_us).paths
    );

    for tag in 27..37u32 {
        client
            .send_data(ipv4_packet(CLIENT_INNER, REMOTE_PEER, tag, 100), now_us)
            .unwrap();
        now_us += 2_000;
        service.turn(now_us).unwrap();
        client.poll(now_us).unwrap();
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while tun.delivered_packets().len() < 37 && Instant::now() < deadline {
        now_us += 5_000;
        service.turn(now_us).unwrap();
        client.poll(now_us).unwrap();
        thread::sleep(Duration::from_millis(1));
    }
    assert!(
        client.metrics(now_us).paths[1].scheduled_packets > sent_p1_while_dead,
        "recovered path 1 should carry traffic again"
    );

    // 4. Server shutdown notifies client and closes session.
    service
        .shutdown("server shutdown", now_us)
        .expect("shutdown");
    for _ in 0..8 {
        now_us += 2_000;
        client.poll(now_us).unwrap();
        thread::sleep(Duration::from_millis(1));
    }
    assert_ne!(client.connection_state(), ConnectionState::Connected);
}

#[test]
fn real_udp_concurrent_clients_nat_rebind_and_path_close() {
    let folder = TempFolder::new("multi-client");
    let srv_key_path = folder.path("server.key");
    let psk_path = folder.path("psk.key");
    let status_path = folder.path("status.json");

    let srv_key = generate_static_keypair().expect("server key");
    let cli_a = generate_static_keypair().expect("client A key");
    let cli_b = generate_static_keypair().expect("client B key");
    let psk_bytes = [0x91u8; 32];
    write_secret_32(&srv_key_path, srv_key.private.as_bytes());
    write_secret_32(&psk_path, &psk_bytes);
    let srv_pub_hex = encode_key(srv_key.public.as_bytes());

    let srv_sock = UdpSocket::bind(LOCALHOST).unwrap();
    srv_sock.set_nonblocking(true).unwrap();
    let srv_addr = srv_sock.local_addr().unwrap();

    let cfg_text = format!(
        "version = 1\nlisten = \"{srv_addr}\"\nprivate_key_file = \"{}\"\npsk_file = \"{}\"\nstatus_file = \"{}\"\n\n[tunnel]\ninterface = \"multilink0\"\naddress = \"10.77.0.1/24\"\nmtu = 1400\n\n[[client]]\nname = \"client-a\"\npublic_key = \"{}\"\naddress = \"10.77.0.2\"\n\n[[client]]\nname = \"client-b\"\npublic_key = \"{}\"\naddress = \"10.77.0.3\"\n",
        srv_key_path.to_string_lossy().replace('\\', "/"),
        psk_path.to_string_lossy().replace('\\', "/"),
        status_path.to_string_lossy().replace('\\', "/"),
        *encode_key(cli_a.public.as_bytes()),
        *encode_key(cli_b.public.as_bytes()),
    );
    let cfg_path = folder.path("server.toml");
    fs::write(&cfg_path, cfg_text).unwrap();
    run_cli_check(&cfg_path);

    let settings = Settings::load(&cfg_path).unwrap();
    let tun = SharedFakeTun::new(DEFAULT_INNER_MTU);
    let mut log_bytes = Vec::new();
    let mut now_us = 2_000_000_000u64;
    let mut service =
        Service::new(settings, srv_sock, tun.clone(), &mut log_bytes, now_us).unwrap();

    let client_b_inner = Ipv4Addr::new(10, 77, 0, 3);
    let mut client_a = UdpClient::bind_loopback(
        ClientEngine::new(make_client_config(
            &srv_pub_hex,
            cli_a.private.as_bytes(),
            &psk_bytes,
            2,
        ))
        .unwrap(),
        srv_addr,
    )
    .unwrap();
    let mut client_b = UdpClient::bind_loopback(
        ClientEngine::new(make_client_config(
            &srv_pub_hex,
            cli_b.private.as_bytes(),
            &psk_bytes,
            2,
        ))
        .unwrap(),
        srv_addr,
    )
    .unwrap();

    client_a.start(now_us).unwrap();
    client_b.start(now_us).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        now_us += 10_000;
        service.turn(now_us).unwrap();
        client_a.poll(now_us).unwrap();
        client_b.poll(now_us).unwrap();
        let ma = client_a.metrics(now_us);
        let mb = client_b.metrics(now_us);
        let a_ok = client_a.connection_state() == ConnectionState::Connected
            && ma.paths.len() == 2
            && ma.path_acks_received.len() == 2
            && ma.paths.iter().all(|p| p.heartbeat_successes >= 1);
        let b_ok = client_b.connection_state() == ConnectionState::Connected
            && mb.paths.len() == 2
            && mb.path_acks_received.len() == 2
            && mb.paths.iter().all(|p| p.heartbeat_successes >= 1);
        if a_ok && b_ok {
            break;
        }
        assert!(Instant::now() < deadline, "both clients did not connect");
        thread::sleep(Duration::from_millis(2));
    }

    // Cross-client spoofed source is rejected; genuine return routing isolates client_a and client_b.
    client_a
        .send_data(ipv4_packet(client_b_inner, REMOTE_PEER, 999, 64), now_us)
        .unwrap();
    client_a
        .send_data(ipv4_packet(CLIENT_INNER, REMOTE_PEER, 1, 64), now_us)
        .unwrap();
    client_b
        .send_data(ipv4_packet(client_b_inner, REMOTE_PEER, 2, 64), now_us)
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(2);
    while tun.delivered_packets().len() < 2 && Instant::now() < deadline {
        now_us += 5_000;
        service.turn(now_us).unwrap();
        client_a.poll(now_us).unwrap();
        client_b.poll(now_us).unwrap();
        thread::sleep(Duration::from_millis(1));
    }
    let mut got_tags: Vec<u32> = tun
        .delivered_packets()
        .iter()
        .map(|p| decode_tag(p))
        .collect();
    got_tags.sort_unstable();
    assert_eq!(
        got_tags,
        vec![1, 2],
        "spoofed packet from client A must drop"
    );

    // Return packets for A, B, and unowned IP .99.
    tun.push_return_packet(ipv4_packet(REMOTE_PEER, CLIENT_INNER, 10, 64));
    tun.push_return_packet(ipv4_packet(REMOTE_PEER, client_b_inner, 20, 64));
    tun.push_return_packet(ipv4_packet(
        REMOTE_PEER,
        Ipv4Addr::new(10, 77, 0, 99),
        30,
        64,
    ));
    let mut ret_a = Vec::new();
    let mut ret_b = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(2);
    while (ret_a.is_empty() || ret_b.is_empty()) && Instant::now() < deadline {
        now_us += 5_000;
        service.turn(now_us).unwrap();
        ret_a.extend(
            client_a
                .poll(now_us)
                .unwrap()
                .delivered
                .iter()
                .map(|p| decode_tag(p)),
        );
        ret_b.extend(
            client_b
                .poll(now_us)
                .unwrap()
                .delivered
                .iter()
                .map(|p| decode_tag(p)),
        );
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(ret_a, vec![10]);
    assert_eq!(ret_b, vec![20]);

    // NAT rebind on client A path 1 keeps the session and updates server status observed port.
    let session_a = client_a.metrics(now_us).session_id;
    let rebound_sock = UdpSocket::bind(LOCALHOST).unwrap();
    let rebound_port = rebound_sock.local_addr().unwrap().port();
    client_a
        .replace_socket(1, rebound_sock, 9, DEFAULT_INNER_MTU, now_us)
        .unwrap();
    let acks_before = client_a.metrics(now_us).path_acks_received[&1];
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        now_us += 10_000;
        service.turn(now_us).unwrap();
        client_a.poll(now_us).unwrap();
        let m = client_a.metrics(now_us);
        if m.path_acks_received[&1] > acks_before && m.paths[1].health == HealthState::Ready {
            assert_eq!(m.session_id, session_a);
            break;
        }
        assert!(Instant::now() < deadline, "NAT rebind on path 1 failed");
        thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(client_a.local_addrs()[&1].port(), rebound_port);

    // Path close on client B path 1 leaves path 0 and session B working.
    let session_b = client_b.metrics(now_us).session_id;
    client_b.remove_path(1, now_us).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        now_us += 1_100_000;
        service.turn(now_us).unwrap();
        client_a.poll(now_us).unwrap();
        client_b.poll(now_us).unwrap();
        let status_val: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&status_path).unwrap()).unwrap();
        let sessions = status_val["sessions"].as_array().unwrap();
        if let Some(b_entry) = sessions.iter().find(|s| s["client"] == "client-b")
            && b_entry["paths"].as_array().unwrap().len() == 1
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "server status did not reflect path close"
        );
        thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(client_b.metrics(now_us).session_id, session_b);
    assert_eq!(client_b.local_addrs().len(), 1);

    service.shutdown("server shutdown", now_us).unwrap();
    for _ in 0..8 {
        now_us += 2_000;
        client_a.poll(now_us).unwrap();
        client_b.poll(now_us).unwrap();
        thread::sleep(Duration::from_millis(1));
    }
    assert_ne!(client_a.connection_state(), ConnectionState::Connected);
    assert_ne!(client_b.connection_state(), ConnectionState::Connected);
}
