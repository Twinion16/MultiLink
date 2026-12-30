//! What the client reports about itself.

use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::{Arc, Mutex, PoisonError};

use multilink_proto::HealthState;
use serde::Serialize;

pub const STATUS_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// None of the configured networks is connected.
    WaitingForNetwork,
    Connecting,
    Connected,
    /// Waiting before the next login.
    Reconnecting,
    Stopped,
}

/// Totals since the client started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Traffic {
    /// Packets of applications, handed to the tunnel.
    pub sent_packets: u64,
    pub sent_bytes: u64,
    /// Packets for applications, handed to the device.
    pub received_packets: u64,
    pub received_bytes: u64,
    /// Packets of applications that were lost without a connection.
    pub dropped_offline: u64,
    /// Packets of applications that the tunnel did not accept.
    pub dropped_unsendable: u64,
    pub device_read_errors: u64,
    pub device_write_errors: u64,
    /// Packets that were lost because the device did not take them in time.
    pub device_queue_drops: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Status {
    pub version: u32,
    pub unix_ms: u64,
    pub state: State,
    pub server: SocketAddrV4,
    /// Session IDs do not fit into a JSON number.
    pub session: Option<String>,
    pub tunnel: TunnelStatus,
    pub traffic: Traffic,
    pub paths: Vec<PathStatus>,
    /// Why the last login failed or the last session ended.
    pub last_problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TunnelStatus {
    pub address: Ipv4Addr,
    pub mtu: u16,
    pub dns: Ipv4Addr,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PathStatus {
    pub id: u8,
    pub name: String,
    pub backup: bool,
    /// Windows index of the adapter, or `None` while the network is missing.
    pub interface: Option<u32>,
    /// `None` until the server has accepted the path in this session. The
    /// numbers below are then 0.
    pub health: Option<&'static str>,
    pub rtt_us: u64,
    pub loss_ppm: u32,
    pub queue_delay_us: u64,
    /// Upload speed that the client currently assumes for this path.
    pub estimated_bps: u64,
    pub sent_packets: u64,
    pub sent_bytes: u64,
}

pub(crate) fn health_name(health: HealthState) -> &'static str {
    match health {
        HealthState::Ready => "ready",
        HealthState::Degraded => "degraded",
        HealthState::Suspect => "suspect",
        HealthState::Dead => "dead",
    }
}

/// The latest status, readable from any thread while the client runs.
#[derive(Clone)]
pub struct StatusHandle(Arc<Mutex<Status>>);

impl StatusHandle {
    pub(crate) fn new(status: Status) -> Self {
        Self(Arc::new(Mutex::new(status)))
    }

    pub(crate) fn publish(&self, status: Status) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = status;
    }

    pub fn latest(&self) -> Status {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}
