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
use crate::session::ip_to_mapped_bytes;

const MAX_DATAGRAMS_PER_POLL: usize = 1024;
const RECV_BUF_LEN: usize = 65_536;

/// Output collected from one UDP client operation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientUdpPoll {
    pub delivered: Vec<Vec<u8>>,
    pub events: Vec<ClientEvent>,
    /// Socket errors. The other paths keep working.
    pub path_errors: Vec<(u8, io::ErrorKind)>,
}

/// Output collected from one UDP server operation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerUdpPoll {
    pub delivered: Vec<crate::server::ServerDelivery>,
    pub events: Vec<ServerEvent>,
    /// Addresses that a datagram could not be sent to.
    pub send_errors: Vec<(SocketAddr, io::ErrorKind)>,
}

/// Errors that say nothing about the socket: a full send buffer, or the
/// answer of a host where nothing listens. The datagram is simply lost.
fn is_harmless(kind: io::ErrorKind) -> bool {
    matches!(
        kind,
        io::ErrorKind::WouldBlock
            | io::ErrorKind::Interrupted
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionRefused
    )
}

fn engine_io(error: EngineError) -> io::Error {
    io::Error::other(error)
}

/// Client engine plus one non-blocking UDP socket per local path.
pub struct UdpClient {
    engine: ClientEngine,
    server_addr: SocketAddr,
    sockets: BTreeMap<u8, UdpSocket>,
    recv_buf: Vec<u8>,
    poll_paths: Vec<u8>,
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
        let path_cap = socket_map.len();
        Ok(Self {
            engine,
            server_addr,
            sockets: socket_map,
            recv_buf: vec![0u8; RECV_BUF_LEN],
            poll_paths: Vec::with_capacity(path_cap),
        })
    }

    /// Build a UDP client while some networks are missing. A path without a
    /// socket stays closed until [`Self::replace_socket`].
    pub fn from_open_paths(
        mut engine: ClientEngine,
        server_addr: SocketAddr,
        sockets: Vec<(u8, UdpSocket)>,
    ) -> io::Result<Self> {
        let mut map = BTreeMap::new();
        for (path_id, socket) in sockets {
            socket.set_nonblocking(true)?;
            map.insert(path_id, socket);
        }
        let configured = engine.configured_path_ids();
        if let Some(&path_id) = map.keys().find(|path_id| !configured.contains(path_id)) {
            return Err(engine_io(EngineError::UnknownPath(path_id)));
        }
        for path_id in configured {
            if !map.contains_key(&path_id) {
                engine.close_path(path_id, 0).map_err(engine_io)?;
            }
        }
        let path_cap = map.len();
        Ok(Self {
            engine,
            server_addr,
            sockets: map,
            recv_buf: vec![0u8; RECV_BUF_LEN],
            poll_paths: Vec::with_capacity(path_cap),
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

    /// The socket of every path, for waiting until a datagram arrives.
    /// Only `poll` may read from them.
    pub fn sockets(&self) -> impl Iterator<Item = (u8, &UdpSocket)> {
        self.sockets
            .iter()
            .map(|(&path_id, socket)| (path_id, socket))
    }

    /// Local bound address per path.
    pub fn local_addrs(&self) -> BTreeMap<u8, SocketAddr> {
        self.sockets
            .iter()
            .filter_map(|(&path_id, socket)| socket.local_addr().ok().map(|addr| (path_id, addr)))
            .collect()
    }

    fn path_error(
        &mut self,
        path_id: u8,
        kind: io::ErrorKind,
        now_us: u64,
        poll: &mut ClientUdpPoll,
    ) -> io::Result<()> {
        if !is_harmless(kind) {
            self.engine
                .path_failed(path_id, now_us)
                .map_err(engine_io)?;
            poll.path_errors.push((path_id, kind));
        }
        Ok(())
    }

    fn send_output(
        &mut self,
        out: ClientOutput,
        now_us: u64,
        poll: &mut ClientUdpPoll,
    ) -> io::Result<()> {
        poll.delivered.extend(out.delivered);
        poll.events.extend(out.events);
        for outbound in out.outbound {
            let Some(socket) = self.sockets.get(&outbound.path_id) else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("no UDP socket for ready path {}", outbound.path_id),
                ));
            };
            if let Err(error) = socket.send_to(&outbound.datagram, self.server_addr) {
                self.path_error(outbound.path_id, error.kind(), now_us, poll)?;
            }
        }
        Ok(())
    }

    /// Start the handshake and send HANDSHAKE_INIT from path 0.
    pub fn start(&mut self, now_us: u64) -> io::Result<ClientUdpPoll> {
        let mut poll = ClientUdpPoll::default();
        let out = self.engine.start(now_us).map_err(engine_io)?;
        self.send_output(out, now_us, &mut poll)?;
        Ok(poll)
    }

    /// Drain incoming UDP datagrams first, then advance timers and flush queued/control output.
    pub fn poll(&mut self, now_us: u64) -> io::Result<ClientUdpPoll> {
        let mut poll = ClientUdpPoll::default();
        self.drain_incoming(now_us, &mut poll)?;
        let out = self.engine.tick(now_us).map_err(engine_io)?;
        self.send_output(out, now_us, &mut poll)?;
        Ok(poll)
    }

    /// Submit inner IP data and flush any immediately scheduled datagrams.
    pub fn send_data(&mut self, payload: Vec<u8>, now_us: u64) -> io::Result<ClientUdpPoll> {
        let mut poll = ClientUdpPoll::default();
        let out = self.engine.send_data(payload, now_us).map_err(engine_io)?;
        self.send_output(out, now_us, &mut poll)?;
        Ok(poll)
    }

    /// Stop using a path and tell the server.
    pub fn close_path(&mut self, path_id: u8, now_us: u64) -> io::Result<ClientUdpPoll> {
        let mut poll = ClientUdpPoll::default();
        let out = self.engine.close_path(path_id, now_us).map_err(engine_io)?;
        self.send_output(out, now_us, &mut poll)?;
        Ok(poll)
    }

    /// Use a closed path again from the next `poll`.
    pub fn open_path(&mut self, path_id: u8, now_us: u64) -> io::Result<()> {
        self.engine.open_path(path_id, now_us).map_err(engine_io)
    }

    /// Use a new socket for a path, because its network came back or changed
    /// its address. The session continues.
    pub fn replace_socket(
        &mut self,
        path_id: u8,
        socket: UdpSocket,
        if_index: u32,
        mtu: u16,
        now_us: u64,
    ) -> io::Result<()> {
        socket.set_nonblocking(true)?;
        let local_ip = ip_to_mapped_bytes(socket.local_addr()?.ip());
        self.engine
            .move_path(path_id, if_index, local_ip, mtu, now_us)
            .map_err(engine_io)?;
        self.sockets.insert(path_id, socket);
        Ok(())
    }

    /// Close a path whose network is gone, together with its socket. The last
    /// open path cannot be removed.
    pub fn remove_path(&mut self, path_id: u8, now_us: u64) -> io::Result<ClientUdpPoll> {
        let poll = self.close_path(path_id, now_us)?;
        self.sockets.remove(&path_id);
        Ok(poll)
    }

    /// Send SESSION_CLOSE if connected and stop the engine.
    pub fn disconnect(&mut self, now_us: u64) -> io::Result<ClientUdpPoll> {
        let mut poll = ClientUdpPoll::default();
        let out = self.engine.disconnect(now_us).map_err(engine_io)?;
        self.send_output(out, now_us, &mut poll)?;
        Ok(poll)
    }

    /// Read one datagram per path in turn, so that a busy path cannot hold up
    /// the others. What exceeds the limit stays in the socket buffers.
    fn drain_incoming(&mut self, now_us: u64, poll: &mut ClientUdpPoll) -> io::Result<()> {
        let mut buffer = std::mem::take(&mut self.recv_buf);
        if buffer.len() != RECV_BUF_LEN {
            buffer.resize(RECV_BUF_LEN, 0);
        }
        let mut open = std::mem::take(&mut self.poll_paths);
        open.clear();
        open.extend(self.sockets.keys().copied());
        let mut next = Vec::with_capacity(open.len());
        let mut remaining = MAX_DATAGRAMS_PER_POLL;
        let result = (|| {
            while !open.is_empty() {
                next.clear();
                for &path_id in &open {
                    if remaining == 0 {
                        return Ok(());
                    }
                    let Some(socket) = self.sockets.get(&path_id) else {
                        continue;
                    };
                    match socket.recv_from(&mut buffer) {
                        Ok((len, source)) => {
                            if source == self.server_addr {
                                let out = self
                                    .engine
                                    .handle_datagram(path_id, &buffer[..len], now_us)
                                    .map_err(engine_io)?;
                                self.send_output(out, now_us, poll)?;
                            }
                        }
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
                        Err(error) if is_harmless(error.kind()) => {}
                        Err(error) => {
                            self.path_error(path_id, error.kind(), now_us, poll)?;
                            continue;
                        }
                    }
                    remaining -= 1;
                    next.push(path_id);
                }
                std::mem::swap(&mut open, &mut next);
            }
            Ok(())
        })();
        self.recv_buf = buffer;
        self.poll_paths = open;
        result
    }

    /// Current connection state.
    pub fn connection_state(&self) -> ConnectionState {
        self.engine.connection_state()
    }

    /// Largest inner packet that fits every path in use, while connected.
    pub fn mtu(&self) -> Option<u16> {
        self.engine.mtu()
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
    recv_buf: Vec<u8>,
}

impl UdpServer {
    /// Build a UDP server from a caller-provided socket (for example an
    /// interface-bound or port-51820 socket created by platform code).
    pub fn from_socket(engine: ServerEngine, socket: UdpSocket) -> io::Result<Self> {
        socket.set_nonblocking(true)?;
        Ok(Self {
            engine,
            socket,
            recv_buf: vec![0u8; RECV_BUF_LEN],
        })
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

    fn send_output(&mut self, out: ServerOutput, poll: &mut ServerUdpPoll) {
        poll.delivered.extend(out.delivered);
        poll.events.extend(out.events);
        for outbound in out.outbound {
            let sent = self
                .socket
                .send_to(&outbound.datagram, outbound.destination);
            if let Err(error) = sent
                && !is_harmless(error.kind())
            {
                poll.send_errors.push((outbound.destination, error.kind()));
            }
        }
    }

    /// Drain incoming UDP datagrams first, then advance server timers and flush queued/control output.
    pub fn poll(&mut self, now_us: u64) -> io::Result<ServerUdpPoll> {
        let mut poll = ServerUdpPoll::default();
        self.drain_incoming(now_us, &mut poll)?;
        let out = self.engine.tick(now_us).map_err(engine_io)?;
        self.send_output(out, &mut poll);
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
        self.send_output(out, &mut poll);
        Ok(poll)
    }

    /// Send an inner IPv4 packet to the client that owns its destination.
    pub fn route_packet(&mut self, packet: Vec<u8>, now_us: u64) -> io::Result<ServerUdpPoll> {
        let mut poll = ServerUdpPoll::default();
        let out = self
            .engine
            .route_packet(packet, now_us)
            .map_err(engine_io)?;
        self.send_output(out, &mut poll);
        Ok(poll)
    }

    fn drain_incoming(&mut self, now_us: u64, poll: &mut ServerUdpPoll) -> io::Result<()> {
        let mut buffer = std::mem::take(&mut self.recv_buf);
        if buffer.len() != RECV_BUF_LEN {
            buffer.resize(RECV_BUF_LEN, 0);
        }
        let result = (|| {
            for _ in 0..MAX_DATAGRAMS_PER_POLL {
                match self.socket.recv_from(&mut buffer) {
                    Ok((len, source)) => {
                        let out = self
                            .engine
                            .handle_datagram(source, &buffer[..len], now_us)
                            .map_err(engine_io)?;
                        self.send_output(out, poll);
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                    Err(error) if is_harmless(error.kind()) => {}
                    Err(error) => return Err(error),
                }
            }
            Ok(())
        })();
        self.recv_buf = buffer;
        result
    }

    /// The socket, for waiting until a datagram arrives.
    pub fn socket(&self) -> &UdpSocket {
        &self.socket
    }

    /// When `poll` has work to do next, unless a datagram arrives earlier.
    pub fn next_timer_us(&self) -> Option<u64> {
        self.engine.next_timer_us()
    }

    /// Say goodbye to every client and end all sessions.
    pub fn shutdown(&mut self, now_us: u64) -> ServerUdpPoll {
        let mut poll = ServerUdpPoll::default();
        let out = self.engine.shutdown(now_us);
        self.send_output(out, &mut poll);
        poll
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
