//! Status snapshot written as JSON for local tools.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;

use multilink_engine::{ServerMetrics, SessionMetrics};
use multilink_proto::HealthState;
use serde::Serialize;

use crate::config::Tunnel;

pub const STATUS_VERSION: u32 = 1;

/// Traffic of the tunnel device and problems outside the engine.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Counters {
    /// Packets and bytes from clients, written to the tunnel device.
    pub from_clients_packets: u64,
    pub from_clients_bytes: u64,
    /// Packets and bytes read from the tunnel device.
    pub to_clients_packets: u64,
    pub to_clients_bytes: u64,
    /// Damaged packets that the tunnel device reported and dropped.
    pub device_read_errors: u64,
    pub device_write_errors: u64,
    pub udp_send_errors: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub version: u32,
    pub unix_ms: u64,
    pub uptime_ms: u64,
    pub listen: SocketAddr,
    pub tunnel: TunnelStatus,
    pub traffic: Counters,
    pub totals: Totals,
    pub sessions: Vec<SessionStatus>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TunnelStatus {
    pub interface: String,
    pub address: String,
    pub mtu: u16,
}

#[derive(Debug, Clone, Serialize)]
pub struct Totals {
    pub handshakes_accepted: u64,
    pub handshakes_rejected: u64,
    pub rate_limited: u64,
    pub session_limit_hits: u64,
    pub malformed_datagrams: u64,
    pub unknown_session_drops: u64,
    pub no_route_drops: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionStatus {
    pub id: String,
    pub client: Option<String>,
    pub address: Option<Ipv4Addr>,
    pub mtu: u16,
    pub idle_ms: u64,
    pub sent_packets: u64,
    pub sent_bytes: u64,
    pub queue_dropped_packets: u64,
    pub oversized_drops: u64,
    pub received_packets: u64,
    pub received_bytes: u64,
    pub missing_packets: u64,
    pub late_packets: u64,
    pub replayed_packets: usize,
    pub invalid_source_drops: u64,
    pub paths: Vec<PathStatus>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PathStatus {
    pub id: u8,
    pub health: &'static str,
    pub backup: bool,
    pub rtt_us: u64,
    pub loss_ppm: u32,
    pub queue_delay_us: u64,
    /// Speed that the server currently assumes for this path.
    pub estimated_bps: u64,
}

/// Session IDs do not fit into a JSON number.
pub fn session_name(session_id: u64) -> String {
    format!("{session_id:016x}")
}

pub fn health_name(health: HealthState) -> &'static str {
    match health {
        HealthState::Ready => "ready",
        HealthState::Degraded => "degraded",
        HealthState::Suspect => "suspect",
        HealthState::Dead => "dead",
    }
}

impl SessionStatus {
    pub fn new(session: SessionMetrics, names: &BTreeMap<Ipv4Addr, String>, now_us: u64) -> Self {
        let address = session.inner_address;
        Self {
            id: session_name(session.session_id),
            client: address.and_then(|address| names.get(&address).cloned()),
            address,
            mtu: session.mtu,
            idle_ms: now_us.saturating_sub(session.last_activity_us) / 1_000,
            sent_packets: session.scheduler.packets_sent,
            sent_bytes: session.scheduler.bytes_sent,
            queue_dropped_packets: session.scheduler.queue_dropped_packets,
            oversized_drops: session.oversized_drops,
            received_packets: session.reorder.data_delivered,
            received_bytes: session.reorder.bytes_delivered,
            missing_packets: session.reorder.sequences_skipped,
            late_packets: session.reorder.late_packets,
            replayed_packets: session.transport.replay_duplicates
                + session.transport.replay_too_old,
            invalid_source_drops: session.invalid_source_drops,
            paths: session
                .paths
                .iter()
                .map(|path| PathStatus {
                    id: path.path_id,
                    health: health_name(path.health),
                    backup: path.backup,
                    rtt_us: path.srtt_us,
                    loss_ppm: path.loss_ppm,
                    queue_delay_us: path.queue_delay_us,
                    estimated_bps: path.effective_rate_bps,
                })
                .collect(),
        }
    }
}

impl Totals {
    pub fn new(metrics: &ServerMetrics) -> Self {
        Self {
            handshakes_accepted: metrics.handshake_accepts,
            handshakes_rejected: metrics.handshake_rejections,
            rate_limited: metrics.rate_limited,
            session_limit_hits: metrics.session_limit_hits,
            malformed_datagrams: metrics.malformed_datagrams,
            unknown_session_drops: metrics.unknown_session_drops,
            no_route_drops: metrics.no_route_drops,
        }
    }
}

impl TunnelStatus {
    pub fn new(tunnel: &Tunnel, mtu: u16) -> Self {
        Self {
            interface: tunnel.interface.clone(),
            address: format!("{}/{}", tunnel.address, tunnel.prefix_len),
            mtu,
        }
    }
}

/// Replace the status file in one step, so readers never see half a file.
pub fn write_file(path: &Path, status: &Status) -> io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    fs::write(&temporary, serde_json::to_vec_pretty(status)?)?;
    fs::rename(&temporary, path)
}
