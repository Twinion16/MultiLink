//! One turn of the server: datagrams in, packets out, and the other way round.

use std::io;
use std::io::Write;
use std::net::UdpSocket;

use anyhow::{Context, Result};
use multilink_engine::{PacketDevice, ServerUdpPoll, UdpServer};
use serde_json::json;

use crate::config::Settings;
use crate::journal::{Journal, Level};
use crate::status::{
    Counters, STATUS_VERSION, SessionStatus, Status, Totals, TunnelStatus, write_file,
};

const STATUS_INTERVAL_US: u64 = 1_000_000;
/// Device packets per turn, so that neither direction can starve the other.
const MAX_PACKETS_PER_TURN: usize = 256;
const DEVICE_FAILED: &str = "the tunnel device failed";

pub struct Service<D, W> {
    settings: Settings,
    server: UdpServer,
    device: D,
    journal: Journal<W>,
    counters: Counters,
    started_us: u64,
    next_status_us: u64,
    status_failed: bool,
}

impl<D: PacketDevice, W: Write> Service<D, W> {
    pub fn new(
        settings: Settings,
        socket: UdpSocket,
        device: D,
        log: W,
        now_us: u64,
    ) -> Result<Self> {
        let server = UdpServer::from_socket(settings.new_engine()?, socket)?;
        let mut journal = Journal::new(log);
        let details = json!({
            "listen": server.local_addr()?,
            "interface": settings.tunnel.interface,
            "clients": settings.client_names.len(),
        });
        journal.write(now_us, Level::Info, "server_started", details);
        Ok(Self {
            settings,
            server,
            device,
            journal,
            counters: Counters::default(),
            started_us: now_us,
            next_status_us: now_us,
            status_failed: false,
        })
    }

    pub fn socket(&self) -> &UdpSocket {
        self.server.socket()
    }

    pub fn device(&self) -> &D {
        &self.device
    }

    /// When the next turn is due, even if nothing arrives.
    pub fn next_turn_us(&self) -> u64 {
        self.server
            .next_timer_us()
            .map_or(self.next_status_us, |timer| timer.min(self.next_status_us))
    }

    /// Move everything that is waiting. An error means the socket or the
    /// device is unusable.
    pub fn turn(&mut self, now_us: u64) -> Result<()> {
        let poll = self.server.poll(now_us)?;
        self.handle(poll, now_us).context(DEVICE_FAILED)?;
        for _ in 0..MAX_PACKETS_PER_TURN {
            let packet = match self.device.read_packet() {
                Ok(packet) => packet,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                    self.counters.device_read_errors += 1;
                    continue;
                }
                Err(error) => return Err(error).context(DEVICE_FAILED),
            };
            self.counters.to_clients_packets += 1;
            self.counters.to_clients_bytes += packet.len() as u64;
            let poll = self.server.route_packet(packet, now_us)?;
            self.handle(poll, now_us).context(DEVICE_FAILED)?;
        }
        if now_us >= self.next_status_us {
            self.next_status_us = now_us.saturating_add(STATUS_INTERVAL_US);
            self.report(now_us);
        }
        Ok(())
    }

    /// An error means the device is gone. Everything else in `poll` is still
    /// handled. Any other write error loses only that packet.
    fn handle(&mut self, poll: ServerUdpPoll, now_us: u64) -> io::Result<()> {
        let mut device = Ok(());
        for delivery in poll.delivered {
            match self.device.write_packet(&delivery.payload) {
                Ok(()) => {
                    self.counters.from_clients_packets += 1;
                    self.counters.from_clients_bytes += delivery.payload.len() as u64;
                }
                Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {
                    device = Err(error);
                    break;
                }
                Err(_) => self.counters.device_write_errors += 1,
            }
        }
        for event in poll.events {
            self.journal.server_event(now_us, event);
        }
        self.counters.udp_send_errors += poll.send_errors.len() as u64;
        device
    }

    fn report(&mut self, now_us: u64) {
        let status = self.status(now_us);
        let Some(path) = &self.settings.status_file else {
            return;
        };
        let failed = status
            .and_then(|status| Ok(write_file(path, &status)?))
            .err();
        if let Some(error) = &failed
            && !self.status_failed
        {
            let details = json!({ "reason": error.to_string() });
            self.journal
                .write(now_us, Level::Warning, "status_file_failed", details);
        }
        self.status_failed = failed.is_some();
    }

    /// Current state. Also logs what was refused since the last call.
    pub fn status(&mut self, now_us: u64) -> Result<Status> {
        let metrics = self.server.metrics(now_us);
        self.journal.summarise(now_us, &metrics);
        let names = &self.settings.client_names;
        Ok(Status {
            version: STATUS_VERSION,
            unix_ms: now_us / 1_000,
            uptime_ms: now_us.saturating_sub(self.started_us) / 1_000,
            listen: self.server.local_addr()?,
            tunnel: TunnelStatus::new(&self.settings.tunnel, self.device.mtu()),
            traffic: self.counters,
            totals: Totals::new(&metrics),
            sessions: metrics
                .sessions
                .into_iter()
                .map(|session| SessionStatus::new(session, names, now_us))
                .collect(),
        })
    }

    /// Say goodbye to all clients and release the device.
    pub fn shutdown(&mut self, reason: &str, now_us: u64) -> Result<()> {
        self.end_sessions(reason, now_us);
        Ok(self.device.shutdown()?)
    }

    /// Say goodbye to all clients and write the final status.
    pub fn end_sessions(&mut self, reason: &str, now_us: u64) {
        let poll = self.server.shutdown(now_us);
        // The service ends anyway, so a device that is gone changes nothing.
        let _ = self.handle(poll, now_us);
        self.report(now_us);
        let details = json!({ "reason": reason });
        self.journal
            .write(now_us, Level::Info, "server_stopped", details);
    }

    /// Give back the socket and the device for a new service.
    pub fn into_parts(self) -> Result<(Settings, UdpSocket, D)> {
        let socket = self.server.socket().try_clone()?;
        Ok((self.settings, socket, self.device))
    }
}
