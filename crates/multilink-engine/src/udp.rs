//! Real UDP transport wrappers around the portable client/server engines.
//!
//! These wrappers use `std::net::UdpSocket` (works on Windows and Linux) and
//! perform real UDP datagram I/O. Platform-specific socket options (for example
//! Windows `IP_UNICAST_IF` / Linux `SO_BINDTODEVICE`) are intentionally not
//! applied here; callers can provide pre-bound sockets via `from_sockets` /
//! `from_socket` once platform code creates them. Loopback integration tests
//! use `bind_loopback`.

use std::collections::BTreeMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};

use crate::client::{ClientEngine, ClientEvent, ClientMetrics, ClientOutput, ConnectionState};
use crate::error::EngineError;
use crate::server::{ServerEngine, ServerEvent, ServerMetrics, ServerOutput};

const MAX_DATAGRAMS_PER_POLL: usize = 1024;
const RECV_BUF_LEN: usize = 65_536;

/// Output collected from one UDP client operation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientUdpPoll {
    pub delivered: Vec<Vec<u8>>,
    pub events: Vec<ClientEvent>,
}

/// Output collected from one UDP server operation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerUdpPoll {
    pub delivered: Vec<crate::server::ServerDelivery>,
    pub events: Vec<ServerEvent>,
}

fn engine_io(error: EngineError) -> io::Error {
    io::Error::other(error)
}

/// Client engine plus one non-blocking UDP socket per local path.
pub struct UdpClient {
    engine: ClientEngine,
    server_addr: SocketAddr,
    sockets: BTreeMap<u8, UdpSocket>,
}

impl UdpClient {
    /// Build a UDP client from caller-provided sockets, one per configured path.
    pub fn from_sockets(
        engine: ClientEngine,
        server_addr: SocketAddr,
        sockets: Vec<(u8, UdpSocket)>,
    ) -> io::Result<Self> {
        let expected_paths = engine.configured_path_ids();
        let mut socket_map = BTreeMap::new();
        for (path_id, socket) in sockets {
            if socket_map.insert(path_id, socket).is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("duplicate UDP socket for path {path_id}"),
                ));
            }
        }
        for path_id in &expected_paths {
            if !socket_map.contains_key(path_id) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("missing UDP socket for configured path {path_id}"),
                ));
            }
        }
        for socket in socket_map.values() {
            socket.set_nonblocking(true)?;
        }
        Ok(Self {
            engine,
            server_addr,
            sockets: socket_map,
        })
    }

    /// Bind one ephemeral loopback UDP socket per configured path.
    pub fn bind_loopback(engine: ClientEngine, server_addr: SocketAddr) -> io::Result<Self> {
        let bind_ip: IpAddr = if server_addr.is_ipv4() {
            Ipv4Addr::LOCALHOST.into()
        } else {
            Ipv6Addr::LOCALHOST.into()
        };
        let mut sockets = Vec::new();
        for path_id in engine.configured_path_ids() {
            let socket = UdpSocket::bind(SocketAddr::new(bind_ip, 0))?;
            sockets.push((path_id, socket));
        }
        Self::from_sockets(engine, server_addr, sockets)
    }

    /// Local bound address per path.
    pub fn local_addrs(&self) -> BTreeMap<u8, SocketAddr> {
        self.sockets
            .iter()
            .filter_map(|(&path_id, socket)| socket.local_addr().ok().map(|addr| (path_id, addr)))
            .collect()
    }

    fn send_output(&mut self, out: ClientOutput, poll: &mut ClientUdpPoll) -> io::Result<()> {
        poll.delivered.extend(out.delivered);
        poll.events.extend(out.events);
        for outbound in out.outbound {
            let Some(socket) = self.sockets.get(&outbound.path_id) else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("no UDP socket for ready path {}", outbound.path_id),
                ));
            };
            socket.send_to(&outbound.datagram, self.server_addr)?;
        }
        Ok(())
    }

    /// Start the handshake and send HANDSHAKE_INIT from path 0.
    pub fn start(&mut self, now_us: u64) -> io::Result<ClientUdpPoll> {
        let mut poll = ClientUdpPoll::default();
        let out = self.engine.start(now_us).map_err(engine_io)?;
        self.send_output(out, &mut poll)?;
        Ok(poll)
    }

    /// Advance timers, send queued/control output, and drain incoming UDP datagrams.
    pub fn poll(&mut self, now_us: u64) -> io::Result<ClientUdpPoll> {
        let mut poll = ClientUdpPoll::default();
        let out = self.engine.tick(now_us).map_err(engine_io)?;
        self.send_output(out, &mut poll)?;
        self.drain_incoming(now_us, &mut poll)?;
        Ok(poll)
    }

    /// Submit inner IP data and flush any immediately scheduled datagrams.
    pub fn send_data(&mut self, payload: Vec<u8>, now_us: u64) -> io::Result<ClientUdpPoll> {
        let mut poll = ClientUdpPoll::default();
        let out = self.engine.send_data(payload, now_us).map_err(engine_io)?;
        self.send_output(out, &mut poll)?;
        Ok(poll)
    }

    /// Stop using a path and tell the server.
    pub fn close_path(&mut self, path_id: u8, now_us: u64) -> io::Result<ClientUdpPoll> {
        let mut poll = ClientUdpPoll::default();
        let out = self.engine.close_path(path_id, now_us).map_err(engine_io)?;
        self.send_output(out, &mut poll)?;
        Ok(poll)
    }

    /// Use a closed path again from the next `poll`.
    pub fn open_path(&mut self, path_id: u8, now_us: u64) -> io::Result<()> {
        self.engine.open_path(path_id, now_us).map_err(engine_io)
    }

    /// Send SESSION_CLOSE if connected and stop the engine.
    pub fn disconnect(&mut self, now_us: u64) -> io::Result<ClientUdpPoll> {
        let mut poll = ClientUdpPoll::default();
        let out = self.engine.disconnect(now_us).map_err(engine_io)?;
        self.send_output(out, &mut poll)?;
        Ok(poll)
    }

    fn drain_incoming(&mut self, now_us: u64, poll: &mut ClientUdpPoll) -> io::Result<()> {
        let mut buffer = vec![0u8; RECV_BUF_LEN];
        let path_ids: Vec<u8> = self.sockets.keys().copied().collect();
        let mut processed = 0usize;
        'outer: loop {
            let mut any = false;
            for path_id in &path_ids {
                let received = {
                    let socket = self.sockets.get(path_id).expect("path id from map keys");
                    let mut datagrams = Vec::new();
                    loop {
                        match socket.recv_from(&mut buffer) {
                            Ok((len, source)) => {
                                any = true;
                                if source == self.server_addr {
                                    datagrams.push(buffer[..len].to_vec());
                                }
                            }
                            Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                            Err(error) => return Err(error),
                        }
                    }
                    datagrams
                };
                for datagram in received {
                    if processed >= MAX_DATAGRAMS_PER_POLL {
                        break 'outer;
                    }
                    processed += 1;
                    let out = self
                        .engine
                        .handle_datagram(*path_id, &datagram, now_us)
                        .map_err(engine_io)?;
                    self.send_output(out, poll)?;
                }
            }
            if !any {
                break;
            }
        }
        Ok(())
    }

    /// Current connection state.
    pub fn connection_state(&self) -> ConnectionState {
        self.engine.connection_state()
    }

    /// Next client timer deadline in microseconds, if any.
    pub fn next_timer_us(&self) -> Option<u64> {
        self.engine.next_timer_us()
    }

    /// Snapshot client state and metrics.
    pub fn metrics(&mut self, now_us: u64) -> ClientMetrics {
        self.engine.metrics(now_us)
    }
}

/// Server engine plus one non-blocking UDP socket.
pub struct UdpServer {
    engine: ServerEngine,
    socket: UdpSocket,
}

impl UdpServer {
    /// Build a UDP server from a caller-provided socket (for example an
    /// interface-bound or port-51820 socket created by platform code).
    pub fn from_socket(engine: ServerEngine, socket: UdpSocket) -> io::Result<Self> {
        socket.set_nonblocking(true)?;
        Ok(Self { engine, socket })
    }

    /// Bind an ephemeral IPv4 loopback UDP socket.
    pub fn bind_loopback(engine: ServerEngine) -> io::Result<Self> {
        let socket = UdpSocket::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))?;
        Self::from_socket(engine, socket)
    }

    /// Local bound address.
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    fn send_output(&mut self, out: ServerOutput, poll: &mut ServerUdpPoll) -> io::Result<()> {
        poll.delivered.extend(out.delivered);
        poll.events.extend(out.events);
        for outbound in out.outbound {
            self.socket
                .send_to(&outbound.datagram, outbound.destination)?;
        }
        Ok(())
    }

    /// Advance server timers, send queued/control output, and drain incoming UDP datagrams.
    pub fn poll(&mut self, now_us: u64) -> io::Result<ServerUdpPoll> {
        let mut poll = ServerUdpPoll::default();
        let out = self.engine.tick(now_us).map_err(engine_io)?;
        self.send_output(out, &mut poll)?;
        self.drain_incoming(now_us, &mut poll)?;
        Ok(poll)
    }

    /// Submit return-path inner IP data for a session and flush scheduled datagrams.
    pub fn send_data(
        &mut self,
        session_id: u64,
        payload: Vec<u8>,
        now_us: u64,
    ) -> io::Result<ServerUdpPoll> {
        let mut poll = ServerUdpPoll::default();
        let out = self
            .engine
            .send_data(session_id, payload, now_us)
            .map_err(engine_io)?;
        self.send_output(out, &mut poll)?;
        Ok(poll)
    }

    /// Send an inner IPv4 packet to the client that owns its destination.
    pub fn route_packet(&mut self, packet: Vec<u8>, now_us: u64) -> io::Result<ServerUdpPoll> {
        let mut poll = ServerUdpPoll::default();
        let out = self
            .engine
            .route_packet(packet, now_us)
            .map_err(engine_io)?;
        self.send_output(out, &mut poll)?;
        Ok(poll)
    }

    fn drain_incoming(&mut self, now_us: u64, poll: &mut ServerUdpPoll) -> io::Result<()> {
        let mut buffer = vec![0u8; RECV_BUF_LEN];
        for _ in 0..MAX_DATAGRAMS_PER_POLL {
            match self.socket.recv_from(&mut buffer) {
                Ok((len, source)) => {
                    let datagram = buffer[..len].to_vec();
                    let out = self
                        .engine
                        .handle_datagram(source, &datagram, now_us)
                        .map_err(engine_io)?;
                    self.send_output(out, poll)?;
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// Number of active sessions.
    pub fn session_count(&self) -> usize {
        self.engine.session_count()
    }

    /// Active session IDs in ascending order.
    pub fn session_ids(&self) -> Vec<u64> {
        self.engine.session_ids()
    }

    /// Snapshot server state and metrics.
    pub fn metrics(&mut self, now_us: u64) -> ServerMetrics {
        self.engine.metrics(now_us)
    }
}
