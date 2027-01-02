//! The loop that moves packets between the device and the networks.

use std::collections::{BTreeMap, VecDeque};
use std::io::{self, ErrorKind, Write};
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use multilink_engine::clock::Clock;
use multilink_engine::{
    ClientEvent, ClientUdpPoll, ConnectionState, CoreEvent, EngineError, UdpClient, WakeReason,
};
use multilink_proto::PathAckStatus;
use serde_json::json;

use crate::config::Settings;
use crate::device::TunnelDevice;
use crate::journal::{Journal, Level};
use crate::networks::{Link, Networks};
use crate::sockets;
use crate::status::{
    PathStatus, STATUS_VERSION, State, Status, StatusHandle, Traffic, TunnelStatus, health_name,
};

const STATUS_INTERVAL_US: u64 = 1_000_000;
/// How often to look for lost, new and changed networks.
const NETWORK_INTERVAL_US: u64 = 2_000_000;
/// The same after a socket error, which often comes from such a change.
const NETWORK_RECHECK_US: u64 = 200_000;
/// How long to wait after an error of the engine itself.
const SESSION_RETRY_US: u64 = 1_000_000;
const MTU_RETRY_US: u64 = 1_000_000;
/// Nothing signals room in the send queue of the device.
const DEVICE_RETRY_US: u64 = 1_000;
/// Device packets per turn, so that neither direction can starve the other.
const MAX_PACKETS_PER_TURN: usize = 256;
/// Packets that wait for the device, about 100 ms at 100 Mbps.
const MAX_WAITING_PACKETS: usize = 1_024;
const DEVICE_FAILED: &str = "the tunnel device failed";

/// What is known about one configured path.
#[derive(Default)]
struct PathState {
    /// The network that the current socket uses.
    link: Option<Link>,
    /// The network that could not be used, to log it only once.
    unusable: Option<Link>,
    /// The socket has to be replaced, although the network looks the same.
    socket_failed: bool,
    /// The last socket error, to log a lasting one only once.
    socket_error: Option<ErrorKind>,
    /// The server has answered since the socket was opened.
    answered: bool,
}

/// A new socket and what it is bound to.
struct Opened {
    socket: UdpSocket,
    link: Link,
    mtu: u16,
}

pub struct Client<D, N, W> {
    settings: Settings,
    networks: N,
    device: D,
    journal: Journal<W>,
    status: StatusHandle,
    /// `None` while no network is connected.
    udp: Option<UdpClient>,
    paths: Vec<PathState>,
    /// Packets for the device, in order.
    waiting: VecDeque<Vec<u8>>,
    traffic: Traffic,
    last_problem: Option<String>,
    state: State,
    networks_failed: bool,
    /// When to try a failed MTU change again. The device is paused until then.
    mtu_retry_us: Option<u64>,
    next_networks_us: u64,
    next_status_us: u64,
}

impl<D: TunnelDevice, N: Networks, W: Write> Client<D, N, W> {
    /// `device` must be configured and ready. The client logs in as soon as
    /// one of the networks is there.
    pub fn new(settings: Settings, networks: N, device: D, log: W, now_us: u64) -> Self {
        let mut journal = Journal(log);
        let details = json!({ "paths": settings.paths.len() });
        journal.write(now_us, Level::Info, "client_started", details);
        let paths: Vec<PathState> = settings
            .paths
            .iter()
            .map(|_| PathState::default())
            .collect();
        let state = State::WaitingForNetwork;
        let status = StatusHandle::new(Status {
            version: STATUS_VERSION,
            unix_ms: now_us / 1_000,
            state,
            server: settings.server,
            session: None,
            tunnel: tunnel_status(&settings, &device),
            traffic: Traffic::default(),
            paths: Vec::new(),
            last_problem: None,
        });
        Self {
            settings,
            networks,
            device,
            journal,
            status,
            udp: None,
            paths,
            waiting: VecDeque::new(),
            traffic: Traffic::default(),
            last_problem: None,
            state,
            networks_failed: false,
            mtu_retry_us: None,
            next_networks_us: now_us,
            next_status_us: now_us,
        }
    }

    /// The latest status, for other threads.
    pub fn status_handle(&self) -> StatusHandle {
        self.status.clone()
    }

    /// Local address of the socket of every connected path.
    pub fn local_addresses(&self) -> BTreeMap<u8, SocketAddr> {
        self.udp
            .as_ref()
            .map(UdpClient::local_addrs)
            .unwrap_or_default()
    }

    /// Move everything that is waiting. An error means that the device is
    /// unusable; the caller then has to call [`Self::stop`].
    pub fn turn(&mut self, now_us: u64) -> Result<()> {
        if now_us >= self.next_networks_us {
            self.next_networks_us = now_us.saturating_add(NETWORK_INTERVAL_US);
            self.follow_networks(now_us);
        }
        if let Some(udp) = &mut self.udp {
            let result = udp.poll(now_us);
            self.handle(result, now_us);
        }
        self.follow_mtu(now_us).context(DEVICE_FAILED)?;
        self.deliver().context(DEVICE_FAILED)?;
        self.read_device(now_us).context(DEVICE_FAILED)?;
        // Sending can also bring packets for the device.
        self.deliver().context(DEVICE_FAILED)?;
        let changed = self.update_state();
        if changed || now_us >= self.next_status_us {
            self.next_status_us = now_us.saturating_add(STATUS_INTERVAL_US);
            let status = self.status(now_us);
            self.status.publish(status);
        }
        Ok(())
    }

    /// When the next turn is due, even if nothing arrives.
    pub fn next_turn_us(&self, now_us: u64) -> u64 {
        let retry = match self.mtu_retry_us {
            Some(retry) => Some(retry),
            None if self.waiting.is_empty() => None,
            None => Some(now_us.saturating_add(DEVICE_RETRY_US)),
        };
        let engine = self.udp.as_ref().and_then(UdpClient::next_timer_us);
        [Some(self.next_networks_us), retry, engine]
            .into_iter()
            .flatten()
            .fold(self.next_status_us, u64::min)
    }

    /// Wait for a packet, a datagram, the deadline or a stop request.
    pub fn wait(&mut self, deadline: Instant) -> io::Result<WakeReason> {
        let sockets: Vec<&UdpSocket> = self
            .udp
            .iter()
            .flat_map(|udp| udp.sockets().map(|(_, socket)| socket))
            .collect();
        self.device.wait(&sockets, Some(deadline))
    }

    /// Begin again after the system time has jumped, because logins compare
    /// the time and all timers would be wrong.
    pub fn start_over(&mut self, now_us: u64) {
        self.journal
            .write(now_us, Level::Warning, "system_time_changed", json!({}));
        self.close_session(now_us);
        self.mtu_retry_us = self.mtu_retry_us.map(|_| now_us);
        self.next_networks_us = now_us;
        self.next_status_us = now_us;
    }

    /// Say goodbye to the server and release the device.
    pub fn stop(&mut self, reason: &str, now_us: u64) -> io::Result<()> {
        self.close_session(now_us);
        self.waiting.clear();
        self.next_networks_us = u64::MAX;
        self.state = State::Stopped;
        let details = json!({ "reason": reason });
        self.journal
            .write(now_us, Level::Info, "client_stopped", details);
        let released = self.device.shutdown();
        let status = self.status(now_us);
        self.status.publish(status);
        released
    }

    /// End the session, if there is one, and close all sockets.
    fn close_session(&mut self, now_us: u64) {
        if let Some(mut udp) = self.udp.take() {
            // The session ends in any case, so a failure changes nothing.
            let _ = udp.disconnect(now_us);
        }
        for path in &mut self.paths {
            *path = PathState {
                unusable: path.unusable,
                ..PathState::default()
            };
        }
    }

    /// Compare the networks with the sockets and replace what has changed.
    fn follow_networks(&mut self, now_us: u64) {
        let found = match self.networks.links() {
            Ok(found) => found,
            Err(error) => {
                if !self.networks_failed {
                    self.networks_failed = true;
                    let details = json!({ "reason": error.to_string() });
                    self.journal
                        .write(now_us, Level::Warning, "networks_unknown", details);
                }
                return;
            }
        };
        self.networks_failed = false;

        // First the new sockets: the last open path cannot be removed.
        let mut sockets = Vec::new();
        let mut lost = Vec::new();
        for index in 0..self.paths.len() {
            let link = found.get(index).copied().flatten();
            let path = &self.paths[index];
            // An earlier selector may now resolve to this previously unique link.
            let shared = link.is_some_and(|link| {
                let mut others = found[..index].iter().flatten();
                others.any(|other| (other.if_index, other.address) == (link.if_index, link.address))
            });
            if !shared && link.is_some() && link == path.link && !path.socket_failed {
                // An error that returns before this check is the same one.
                if path.answered {
                    self.paths[index].socket_error = None;
                }
                continue;
            }
            match link.and_then(|link| self.open(index, link, shared, now_us)) {
                Some(opened) => sockets.push((index, opened)),
                None if self.paths[index].link.is_some() => lost.push(index),
                None => {}
            }
        }
        if self.udp.is_none() {
            if !sockets.is_empty()
                && let Err(error) = self.log_in(sockets, now_us)
            {
                self.give_up_session(&format!("{error:#}"), now_us);
            }
            return;
        }
        for (index, opened) in sockets {
            self.use_socket(index, opened, now_us);
        }
        for index in lost {
            self.lose_path(index, now_us);
        }
    }

    /// Open a socket on a network that can carry the tunnel.
    fn open(&mut self, index: usize, link: Link, shared: bool, now_us: u64) -> Option<Opened> {
        let opened = match link.inner_mtu(self.settings.tunnel.mtu) {
            _ if shared => Err("another path uses the same adapter".to_owned()),
            None => Err(format!("an MTU of {} is too small", link.mtu)),
            Some(mtu) => sockets::bind(&link)
                .map(|socket| Opened { socket, link, mtu })
                .map_err(|error| error.to_string()),
        };
        match opened {
            Ok(opened) => {
                self.paths[index].unusable = None;
                Some(opened)
            }
            Err(reason) => {
                if self.paths[index].unusable.replace(link) != Some(link) {
                    let details = json!({ "path": index, "reason": reason });
                    self.journal
                        .write(now_us, Level::Warning, "path_unusable", details);
                }
                None
            }
        }
    }

    /// Begin a session on the networks that are there.
    fn log_in(&mut self, opened: Vec<(usize, Opened)>, now_us: u64) -> Result<()> {
        let mut engine = self.settings.engine()?;
        let mut sockets = Vec::new();
        for (index, Opened { socket, link, mtu }) in opened {
            let local_ip = link.address.to_ipv6_mapped().octets();
            engine.move_path(index as u8, link.if_index, local_ip, mtu, now_us)?;
            self.paths[index].link = Some(link);
            sockets.push((index as u8, socket));
        }
        let server = self.settings.server.into();
        let mut udp = UdpClient::from_open_paths(engine, server, sockets)?;
        let started = udp.start(now_us);
        self.udp = Some(udp);
        self.handle(started, now_us);
        Ok(())
    }

    /// Move a path to a new socket. The session continues.
    fn use_socket(&mut self, index: usize, opened: Opened, now_us: u64) {
        let Some(udp) = &mut self.udp else {
            return;
        };
        let Opened { socket, link, mtu } = opened;
        match udp.replace_socket(index as u8, socket, link.if_index, mtu, now_us) {
            Ok(()) => {
                let path = &mut self.paths[index];
                path.socket_failed = false;
                path.answered = false;
                if path.link.replace(link) != Some(link) {
                    let details = json!({ "path": index, "interface": link.if_index });
                    self.journal
                        .write(now_us, Level::Info, "path_connected", details);
                }
            }
            Err(error) => self.give_up_session(&error.to_string(), now_us),
        }
    }

    /// The network of a path is gone.
    fn lose_path(&mut self, index: usize, now_us: u64) {
        let details = json!({ "path": index });
        self.journal
            .write(now_us, Level::Warning, "path_disconnected", details);
        self.paths[index].link = None;
        if self.paths.iter().all(|path| path.link.is_none()) {
            self.close_session(now_us);
        } else if let Some(udp) = &mut self.udp {
            let result = udp.remove_path(index as u8, now_us);
            self.handle(result, now_us);
        }
    }

    /// An error of our own ended the session. Begin again a little later.
    fn give_up_session(&mut self, reason: &str, now_us: u64) {
        let details = json!({ "reason": reason });
        self.journal
            .write(now_us, Level::Error, "session_failed", details);
        self.last_problem = Some(reason.to_owned());
        self.close_session(now_us);
        self.next_networks_us = now_us.saturating_add(SESSION_RETRY_US);
    }

    /// Take over what the engine returned.
    fn handle(&mut self, result: io::Result<ClientUdpPoll>, now_us: u64) {
        let poll = match result {
            Ok(poll) => poll,
            Err(error) => return self.give_up_session(&error.to_string(), now_us),
        };
        for event in &poll.events {
            self.journal.client_event(now_us, event);
            match event {
                ClientEvent::HandshakeFailed { reason } | ClientEvent::SessionFailed { reason } => {
                    self.last_problem = Some(reason.clone());
                }
                ClientEvent::SessionLost => {
                    self.last_problem = Some("the connection to the server was lost".to_owned());
                }
                ClientEvent::Core(CoreEvent::PathAck {
                    path_id,
                    status: PathAckStatus::Accepted,
                    ..
                }) => {
                    if let Some(path) = self.paths.get_mut(usize::from(*path_id)) {
                        path.answered = true;
                    }
                }
                _ => {}
            }
        }
        for (path_id, kind) in poll.path_errors {
            let path = &mut self.paths[usize::from(path_id)];
            path.socket_failed = true;
            if path.socket_error.replace(kind) != Some(kind) {
                let details = json!({ "path": path_id, "reason": kind.to_string() });
                self.journal
                    .write(now_us, Level::Warning, "path_socket_error", details);
                let recheck = now_us.saturating_add(NETWORK_RECHECK_US);
                self.next_networks_us = self.next_networks_us.min(recheck);
            }
        }
        for packet in poll.delivered {
            if self.waiting.len() < MAX_WAITING_PACKETS {
                self.waiting.push_back(packet);
            } else {
                self.traffic.device_queue_drops += 1;
            }
        }
    }

    /// Give the device the largest packet size that fits every path in use.
    fn follow_mtu(&mut self, now_us: u64) -> io::Result<()> {
        let current = self.device.mtu();
        let connected = self.udp.as_ref().and_then(UdpClient::mtu);
        let wanted = connected.unwrap_or(current).min(self.settings.tunnel.mtu);
        let due = match self.mtu_retry_us {
            Some(retry_us) => now_us >= retry_us,
            None => wanted != current,
        };
        if !due {
            return Ok(());
        }
        match self.device.set_mtu(wanted) {
            Ok(()) => self.mtu_retry_us = None,
            Err(error) if error.kind() == ErrorKind::BrokenPipe => return Err(error),
            Err(error) => {
                if self.mtu_retry_us.is_none() {
                    let details = json!({ "mtu": wanted, "reason": error.to_string() });
                    self.journal
                        .write(now_us, Level::Warning, "device_mtu_failed", details);
                }
                self.mtu_retry_us = Some(now_us.saturating_add(MTU_RETRY_US));
            }
        }
        Ok(())
    }

    /// Hand waiting packets to the device, in order.
    fn deliver(&mut self) -> io::Result<()> {
        while let Some(packet) = self.waiting.front() {
            match self.device.write_packet(packet) {
                Ok(()) => {
                    self.traffic.received_packets += 1;
                    self.traffic.received_bytes += packet.len() as u64;
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == ErrorKind::InvalidInput => {
                    self.traffic.device_write_errors += 1;
                }
                Err(error) => return Err(error),
            }
            self.waiting.pop_front();
        }
        Ok(())
    }

    /// Send the packets of the applications through the tunnel.
    fn read_device(&mut self, now_us: u64) -> io::Result<()> {
        for _ in 0..MAX_PACKETS_PER_TURN {
            let packet = match self.device.read_packet() {
                Ok(packet) => packet,
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == ErrorKind::InvalidData => {
                    self.traffic.device_read_errors += 1;
                    continue;
                }
                Err(error) => return Err(error),
            };
            let connected =
                |udp: &&mut UdpClient| udp.connection_state() == ConnectionState::Connected;
            let Some(udp) = self.udp.as_mut().filter(connected) else {
                // Old packets would only disturb a later connection.
                self.traffic.dropped_offline += 1;
                continue;
            };
            let bytes = packet.len() as u64;
            match udp.send_data(packet, now_us) {
                Err(error) if is_unsendable(&error) => self.traffic.dropped_unsendable += 1,
                result => {
                    if result.is_ok() {
                        self.traffic.sent_packets += 1;
                        self.traffic.sent_bytes += bytes;
                    }
                    self.handle(result, now_us);
                }
            }
        }
        Ok(())
    }

    /// Returns whether the state has changed.
    fn update_state(&mut self) -> bool {
        let state = match self.udp.as_ref().map(UdpClient::connection_state) {
            None => State::WaitingForNetwork,
            Some(ConnectionState::Connected) => State::Connected,
            Some(ConnectionState::Reconnecting) => State::Reconnecting,
            Some(ConnectionState::Idle | ConnectionState::Handshaking) => State::Connecting,
        };
        std::mem::replace(&mut self.state, state) != state
    }

    /// Current state and counters.
    pub fn status(&mut self, now_us: u64) -> Status {
        let metrics = self.udp.as_mut().map(|udp| udp.metrics(now_us));
        let session = metrics.as_ref().and_then(|metrics| metrics.session_id);
        let measured = metrics.map(|metrics| metrics.paths).unwrap_or_default();
        let paths = self.settings.paths.iter().zip(&self.paths).enumerate();
        let paths = paths.map(|(index, (settings, path))| {
            let id = index as u8;
            let active = measured.iter().find(|snapshot| snapshot.path_id == id);
            PathStatus {
                id,
                name: settings.name.clone(),
                backup: settings.backup,
                interface: path.link.map(|link| link.if_index),
                health: active.map(|path| health_name(path.health)),
                rtt_us: active.map_or(0, |path| path.srtt_us),
                loss_ppm: active.map_or(0, |path| path.loss_ppm),
                queue_delay_us: active.map_or(0, |path| path.queue_delay_us),
                estimated_bps: active.map_or(0, |path| path.effective_rate_bps),
                sent_packets: active.map_or(0, |path| path.scheduled_packets),
                sent_bytes: active.map_or(0, |path| path.scheduled_bytes),
            }
        });
        Status {
            version: STATUS_VERSION,
            unix_ms: now_us / 1_000,
            state: self.state,
            server: self.settings.server,
            session: session.map(|id| format!("{id:016x}")),
            tunnel: tunnel_status(&self.settings, &self.device),
            traffic: self.traffic,
            paths: paths.collect(),
            last_problem: self.last_problem.clone(),
        }
    }
}

/// A packet that does not fit. The MTU of the device follows a moment later.
fn is_unsendable(error: &io::Error) -> bool {
    let error = error.get_ref().and_then(|error| error.downcast_ref());
    matches!(error, Some(EngineError::PayloadTooLarge { .. }))
}

fn tunnel_status(settings: &Settings, device: &impl TunnelDevice) -> TunnelStatus {
    TunnelStatus {
        address: settings.tunnel.address,
        mtu: device.mtu(),
        dns: settings.tunnel.dns,
    }
}

/// Run until the shutdown handle of the device is used. Always says goodbye
/// and releases the device, also after an error.
pub fn run<D: TunnelDevice, N: Networks, W: Write>(mut client: Client<D, N, W>) -> Result<()> {
    let mut clock = Clock::start();
    let failed = loop {
        if clock.is_wrong() {
            clock = Clock::start();
            client.start_over(clock.now_us());
        }
        let now_us = clock.now_us();
        if let Err(error) = client.turn(now_us) {
            break Some(error);
        }
        let pause_us = client.next_turn_us(now_us).saturating_sub(clock.now_us());
        match client.wait(Instant::now() + Duration::from_micros(pause_us)) {
            Ok(WakeReason::Shutdown) => break None,
            Ok(WakeReason::Activity | WakeReason::Deadline) => {}
            Err(error) => break Some(error.into()),
        }
    };
    let reason = match &failed {
        Some(error) => format!("{error:#}"),
        None => "requested".to_owned(),
    };
    let released = client.stop(&reason, clock.now_us());
    match failed {
        Some(error) => Err(error),
        None => Ok(released?),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use multilink_engine::{InnerAddressing, ServerConfig, ServerEngine, UdpServer};
    use multilink_proto::handshake::StaticKeypair;
    use multilink_proto::{PrivateKey, Psk, ResponderConfig, key_text::encode_key};
    use multilink_windows::FakeDevice;
    use std::net::Ipv4Addr;

    struct Fixed(Vec<Option<Link>>);

    impl Networks for Fixed {
        fn links(&mut self) -> io::Result<Vec<Option<Link>>> {
            Ok(self.0.clone())
        }
    }

    fn client(links: [u8; 2]) -> Client<FakeDevice, Fixed, Vec<u8>> {
        // The discard port: nothing answers, which these tests don't need.
        client_of("127.0.0.1:9", &"11".repeat(32), links)
    }

    fn client_of(
        server: &str,
        public_key: &str,
        links: [u8; 2],
    ) -> Client<FakeDevice, Fixed, Vec<u8>> {
        let text = include_str!("../client.example.toml")
            .replace("REPLACE_WITH_SERVER_PUBLIC_KEY", public_key)
            .replace("203.0.113.10:51820", server);
        let config = Config::parse(&text).unwrap();
        let settings = config
            .with_keys(PrivateKey::from_bytes([3; 32]), Psk::from_bytes([4; 32]))
            .unwrap();
        let link = |last| Link {
            if_index: 1,
            address: Ipv4Addr::new(127, 0, 0, last),
            mtu: 1_500,
        };
        let networks = Fixed(links.map(|last| Some(link(last))).into());
        let device = FakeDevice::new(1_400).unwrap().0;
        Client::new(settings, networks, device, Vec::new(), 0)
    }

    fn logged(client: &Client<FakeDevice, Fixed, Vec<u8>>, event: &str) -> usize {
        let log = std::str::from_utf8(&client.journal.0).unwrap();
        log.matches(&format!("\"{event}\"")).count()
    }

    #[test]
    fn rediscovery_keeps_only_the_first_path_when_two_links_converge() {
        let mut client = client([1, 2]);
        client.turn(0).unwrap();
        assert_eq!(client.local_addresses().len(), 2);
        let first = client.networks.0[0];
        client.networks.0[0] = client.networks.0[1];
        client.turn(NETWORK_INTERVAL_US).unwrap();
        assert_eq!(client.local_addresses().len(), 1);
        assert!(client.local_addresses().contains_key(&0));
        client.networks.0[0] = first;
        client.turn(2 * NETWORK_INTERVAL_US).unwrap();
        assert_eq!(client.local_addresses().len(), 2);
    }

    #[test]
    fn a_failed_socket_is_replaced_even_if_the_address_is_the_same() {
        let mut client = client([1, 2]);
        client.turn(0).unwrap();
        let mut now = 0;
        for _ in 0..3 {
            let before = client.local_addresses();
            let poll = ClientUdpPoll {
                path_errors: vec![(1, ErrorKind::NetworkDown)],
                ..ClientUdpPoll::default()
            };
            client.handle(Ok(poll), now);
            now = client.next_networks_us;
            client.turn(now).unwrap();
            let after = client.local_addresses();
            assert_eq!(before[&0], after[&0]);
            assert_ne!(before[&1], after[&1]);
        }
        // The first error shortens the wait, a lasting one does not.
        assert_eq!(now, NETWORK_RECHECK_US + 2 * NETWORK_INTERVAL_US);
        assert_eq!(logged(&client, "path_socket_error"), 1);
    }

    /// A client and a real server over loopback, with simulated time.
    struct Connected {
        client: Client<FakeDevice, Fixed, Vec<u8>>,
        server: UdpServer,
        now: u64,
    }

    impl Connected {
        fn new() -> Self {
            let pair = |byte| StaticKeypair::from_private(PrivateKey::from_bytes([byte; 32]));
            let (own, server) = (pair(3).unwrap(), pair(5).unwrap());
            let responder =
                ResponderConfig::new(&server, vec![own.public], Psk::from_bytes([4; 32]));
            let address = Ipv4Addr::new(10, 77, 0, 2);
            let addressing =
                InnerAddressing::assigned(Ipv4Addr::new(10, 77, 0, 1), [(own.public, address)]);
            let engine = ServerEngine::new(ServerConfig::new(responder, addressing, "server"));
            let key = encode_key(server.public.as_bytes());
            let server = UdpServer::bind_loopback(engine.unwrap()).unwrap();
            let address = server.local_addr().unwrap().to_string();
            let mut connected = Self {
                client: client_of(&address, &key, [1, 2]),
                server,
                now: 0,
            };
            connected.run_until_ready();
            connected
        }

        fn run_until(&mut self, end: u64) {
            while self.now < end {
                self.now += 5_000;
                self.server.poll(self.now).unwrap();
                self.client.turn(self.now).unwrap();
                std::thread::sleep(Duration::from_micros(200));
            }
        }

        /// Until the server has answered on both paths.
        fn run_until_ready(&mut self) {
            for _ in 0..2_000 {
                self.run_until(self.now + 5_000);
                let status = self.client.status(self.now);
                if status.paths.iter().all(|path| path.health == Some("ready")) {
                    return;
                }
            }
            panic!("not ready: {:?}", self.client.status(self.now));
        }

        /// Path 1 reports an error. Returns whether it was logged, which has
        /// to be the same as whether the networks are checked soon.
        fn fail(&mut self) -> bool {
            let before = logged(&self.client, "path_socket_error");
            let next = self.now + NETWORK_INTERVAL_US;
            self.client.next_networks_us = next;
            let poll = ClientUdpPoll {
                path_errors: vec![(1, ErrorKind::NetworkDown)],
                ..ClientUdpPoll::default()
            };
            self.client.handle(Ok(poll), self.now);
            let is_logged = logged(&self.client, "path_socket_error") > before;
            let soon = self.client.next_networks_us == self.now + NETWORK_RECHECK_US;
            assert!(soon == is_logged && (soon || self.client.next_networks_us == next));
            is_logged
        }
    }

    #[test]
    fn the_same_error_after_a_recovery_is_a_new_one() {
        let mut connected = Connected::new();
        for _ in 0..2 {
            assert!(connected.fail());
            connected.run_until(connected.now + NETWORK_RECHECK_US);
            connected.run_until_ready();
            connected.run_until(connected.now + 2 * NETWORK_INTERVAL_US);
        }
    }

    #[test]
    fn an_error_that_returns_at_once_is_still_the_same() {
        let mut connected = Connected::new();
        assert!(connected.fail());
        for _ in 0..3 {
            // The new socket works for a moment, until the next check.
            connected.run_until(connected.client.next_networks_us);
            connected.run_until_ready();
            assert!(!connected.fail());
        }
        // Without an answer of the server, the path does not work either.
        connected.run_until(connected.client.next_networks_us);
        let end = connected.now + 2 * NETWORK_INTERVAL_US;
        while connected.now < end {
            connected.now += 5_000;
            connected.client.turn(connected.now).unwrap();
        }
        assert!(!connected.fail());
    }

    #[test]
    fn waiting_packets_do_not_wake_a_paused_device() {
        let mut client = client([1, 2]);
        client.next_networks_us = u64::MAX;
        client.next_status_us = u64::MAX;
        client.waiting.push_back(vec![0; 20]);
        assert_eq!(client.next_turn_us(5), 5 + DEVICE_RETRY_US);
        client.mtu_retry_us = Some(MTU_RETRY_US);
        assert_eq!(client.next_turn_us(5), MTU_RETRY_US);
    }

    #[test]
    fn two_paths_cannot_share_one_adapter() {
        let mut client = client([1, 1]);
        client.turn(0).unwrap();
        client.turn(NETWORK_INTERVAL_US).unwrap();
        assert_eq!(client.local_addresses().len(), 1);
        assert_eq!(logged(&client, "path_unusable"), 1);
    }

    #[test]
    fn an_error_inside_the_engine_starts_a_new_session_later() {
        let mut client = client([1, 2]);
        client.turn(0).unwrap();
        client.handle(Err(io::Error::other("broken")), 0);
        assert!(client.local_addresses().is_empty());
        client.turn(SESSION_RETRY_US - 1).unwrap();
        assert!(client.local_addresses().is_empty());
        client.turn(SESSION_RETRY_US).unwrap();
        assert_eq!(client.local_addresses().len(), 2);
        assert_eq!(client.status(0).last_problem.unwrap(), "broken");
    }
}
