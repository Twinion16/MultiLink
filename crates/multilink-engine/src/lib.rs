//! Portable MultiLink client/server session engine.
//!
//! This crate owns the OS-independent state machines shared by the future
//! Windows client and Linux aggregation server: authentication handshake
//! orchestration, session/path management, heartbeats and feedback, encrypted
//! data plane, scheduler/reorder integration, reconnect timers and metrics.
//! It performs no socket, TUN, Wintun or filesystem I/O; platform transports
//! feed datagrams in and send the returned outbound datagrams. `std::net::SocketAddr`
//! is used only as an opaque peer endpoint identifier on the server side.

#![forbid(unsafe_code)]

mod addressing;
pub mod client;
pub mod clock;
pub mod config;
mod device;
pub mod error;
mod feedback;
pub mod server;
mod session;
pub mod udp;

pub use addressing::InnerAddressing;
pub use client::{
    ClientEngine, ClientEvent, ClientMetrics, ClientOutbound, ClientOutput, ConnectionState,
};
pub use config::{
    ClientConfig, ClientPathConfig, DEFAULT_DEAD_PROBE_INTERVAL_US, DEFAULT_HANDSHAKE_MAX_ATTEMPTS,
    DEFAULT_HANDSHAKE_RATE_GLOBAL_PER_SEC, DEFAULT_HANDSHAKE_RATE_PER_IP_PER_SEC,
    DEFAULT_HANDSHAKE_RETRY_INITIAL_US, DEFAULT_HEARTBEAT_INTERVAL_US, DEFAULT_IDLE_TIMEOUT_US,
    DEFAULT_MAX_SESSIONS, DEFAULT_RECONNECT_INITIAL_BACKOFF_US, DEFAULT_RECONNECT_MAX_BACKOFF_US,
    DEFAULT_SERVER_PATH_CAPACITY_BPS, DEFAULT_SERVER_PATH_MAX_CAPACITY_BPS,
    DEFAULT_SERVER_PATH_RTT_US, ServerConfig,
};
pub use device::{PacketDevice, ShutdownHandle, WaitableDevice, WakeReason};
pub use error::EngineError;
pub use server::{
    ServerDelivery, ServerEngine, ServerEvent, ServerMetrics, ServerOutbound, ServerOutput,
    SessionMetrics,
};
pub use session::{CoreEvent, SessionRole};
pub use udp::{ClientUdpPoll, ServerUdpPoll, UdpClient, UdpServer};
