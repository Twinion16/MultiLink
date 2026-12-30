//! Established-session core shared by client and server engines.
//!
//! Handles encrypted transport send/receive, scheduler/reorder integration,
//! `PATH_HELLO`/`PATH_ACK`, heartbeats, PONG feedback and health transitions.
//! It performs no socket I/O; outbound datagrams are returned to the caller.

use std::collections::{BTreeMap, VecDeque};
use std::net::{IpAddr, SocketAddr};

use multilink_proto::{
    Body, CodecError, ErrorCode, HealthState, InnerPacket, MAX_PATHS, OuterFrame, OuterType,
    PathAck, PathAckStatus, PathConfig, PathHello, PathScheduler, PathSnapshot, Ping, Pong,
    ReorderBuffer, ReorderConfig, ReorderStats, ReorderStep, ReplayDecision, ReplayWindow,
    ScheduleOutcome, SchedulerConfig, SchedulerError, SchedulerStats, SessionCloseReason,
    TransportError, TransportSession, TransportStats, decode_outer_frame,
};

use crate::config::ClientPathConfig;
use crate::error::EngineError;
use crate::feedback::PathFeedback;

/// First delay before an unanswered `PATH_HELLO` is repeated; it doubles.
const HELLO_RETRY_INITIAL_US: u64 = 250_000;
const HELLO_RETRY_MAX_US: u64 = 4_000_000;
/// How soon to try again when packets wait for link capacity.
const QUEUE_RETRY_US: u64 = 1_000;

/// Extra probes sent after the first unanswered heartbeat.
const QUICK_PROBE_COUNT: u8 = 2;
/// Spacing between the heartbeat ping and the quick probes.
const QUICK_PROBE_GAP_US: u64 = 100_000;
/// Minimum wait after the last quick probe before calling the path suspect.
const QUICK_PROBE_DECISION_MIN_US: u64 = 100_000;

/// Which side of the session this engine instance represents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionRole {
    /// Client / initiator.
    Client,
    /// Server / responder.
    Server,
}

/// Observable session event emitted by the core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreEvent {
    /// A client `PATH_HELLO` was accepted and registered.
    PathRegistered { path_id: u8, mtu: u16 },
    /// A server `PATH_ACK` was received.
    PathAck {
        path_id: u8,
        status: PathAckStatus,
        server_mtu: u16,
        observed_ip: [u8; 16],
        observed_port: u16,
    },
    /// A heartbeat `PING` was received.
    PingReceived { path_id: u8, ping_id: u64 },
    /// A matching `PONG` updated path metrics.
    PongReceived {
        path_id: u8,
        ping_id: u64,
        rtt_us: u64,
    },
    /// A peer requested session close.
    SessionClose {
        reason: SessionCloseReason,
        text: String,
    },
    /// A peer sent an `ERROR` control message.
    RemoteError { code: ErrorCode, text: String },
    /// A peer closed a path.
    PathClose { path_id: u8 },
    /// The largest allowed inner packet changed. The tunnel device must use it.
    MtuChanged { mtu: u16 },
    /// Scheduler health transition.
    HealthChanged {
        path_id: u8,
        from: HealthState,
        to: HealthState,
    },
}

/// Where a datagram arrived.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Arrival {
    /// Client: the local path whose socket received it.
    Path(u8),
    /// Server: the source address.
    Address(SocketAddr),
}

/// Outbound datagram produced by the core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CoreOutbound {
    pub path_id: u8,
    pub destination: Option<SocketAddr>,
    pub datagram: Vec<u8>,
}

/// Output of one core operation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CoreOutput {
    pub outbound: Vec<CoreOutbound>,
    pub delivered: Vec<Vec<u8>>,
    pub events: Vec<CoreEvent>,
    /// The peer sent an authentic packet from an accepted address.
    pub peer_active: bool,
}

/// Settings shared by client and server session cores.
#[derive(Debug, Clone)]
pub(crate) struct SessionSettings {
    pub role: SessionRole,
    pub accepted_mtu: u16,
    pub max_paths: usize,
    pub heartbeat_interval_us: u64,
    pub dead_probe_interval_us: u64,
    pub default_path_capacity_bps: u64,
    pub max_path_capacity_bps: u64,
    pub default_path_rtt_us: u64,
    pub scheduler: SchedulerConfig,
    pub reorder: ReorderConfig,
}

impl SessionSettings {
    fn setup_deadline(&self, now_us: u64) -> Option<u64> {
        (self.role == SessionRole::Client)
            .then(|| now_us.saturating_add(self.heartbeat_interval_us.saturating_mul(3)))
    }

    pub(crate) fn for_client(config: &crate::config::ClientConfig, accepted_mtu: u16) -> Self {
        Self {
            role: SessionRole::Client,
            accepted_mtu,
            max_paths: MAX_PATHS,
            heartbeat_interval_us: config.heartbeat_interval_us,
            dead_probe_interval_us: config.dead_probe_interval_us,
            default_path_capacity_bps: 1,
            max_path_capacity_bps: 1,
            default_path_rtt_us: 1,
            scheduler: config.scheduler.clone(),
            reorder: config.reorder,
        }
    }

    pub(crate) fn for_server(config: &crate::config::ServerConfig) -> Self {
        Self {
            role: SessionRole::Server,
            accepted_mtu: config.accepted_mtu,
            max_paths: config.max_paths,
            heartbeat_interval_us: config.heartbeat_interval_us,
            dead_probe_interval_us: config.dead_probe_interval_us,
            default_path_capacity_bps: config.default_path_capacity_bps,
            max_path_capacity_bps: config.max_path_capacity_bps,
            default_path_rtt_us: config.default_path_rtt_us,
            scheduler: config.scheduler.clone(),
            reorder: config.reorder,
        }
    }
}

/// Client-side registration of a configured path with the server.
#[derive(Debug, Clone)]
struct PathSetup {
    config: ClientPathConfig,
    /// Next `PATH_HELLO` while the server has not answered.
    next_hello_at_us: Option<u64>,
    hello_delay_us: u64,
}

/// Extra probes fired after one unanswered heartbeat, before the normal
/// two-miss Suspect transition. The heartbeat ping itself is probe zero.
#[derive(Debug, Clone)]
struct QuickProbeState {
    /// Ping ids belonging to this sequence (heartbeat ping + quick probes).
    ping_ids: Vec<u64>,
    /// Quick probes already sent, excluding the heartbeat ping.
    extra_sent: u8,
    /// Next probe send time, or the decision deadline once all are out.
    next_event_at_us: u64,
}

#[derive(Debug, Clone)]
struct PathRuntime {
    setup: Option<PathSetup>,
    registered: bool,
    endpoint: Option<SocketAddr>,
    feedback: PathFeedback,
    tx_path_seq: u64,
    last_ping_at_us: Option<u64>,
    delayed_ping_at_us: Option<u64>,
    /// Active quick-probe sequence after the first missed heartbeat.
    quick_probes: Option<QuickProbeState>,
    /// Smoothed absolute RTT variation (jitter), microseconds.
    rtt_jitter_us: u64,
    /// Last matched-PONG RTT sample, for the jitter estimate.
    last_rtt_us: Option<u64>,
    /// One-heartbeat exemption so the post-Suspect probe from an early quick
    /// decision does not count as the next heartbeat miss (Dead timing).
    quick_grace: bool,
    rx_datagrams: u64,
    rx_data_bytes: u64,
    rx_data_packets: u64,
    path_hellos_sent: u64,
    path_acks_received: u64,
    last_ack_status: Option<PathAckStatus>,
    observed_endpoint: Option<SocketAddr>,
    /// Largest inner packet both ends accept on this path.
    mtu: Option<u16>,
    last_health: HealthState,
    /// DATA sequences that arrived on this path, including redundant copies.
    arrived: ReplayWindow,
    /// Newest `PATH_HELLO` or `PATH_CLOSE` applied to this path.
    last_control_seq: Option<u64>,
    /// End of the grace period after `PATH_CLOSE`.
    closing_until_us: Option<u64>,
}

impl PathRuntime {
    fn count_data(&mut self, len: u64) {
        self.rx_datagrams = self.rx_datagrams.saturating_add(1);
        self.rx_data_packets = self.rx_data_packets.saturating_add(1);
        self.rx_data_bytes = self.rx_data_bytes.saturating_add(len);
    }

    /// Forget everything except the order of control messages.
    fn reset(&mut self) {
        *self = Self {
            last_control_seq: self.last_control_seq,
            // The peer keeps its sequence across socket moves and reopens.
            tx_path_seq: self.tx_path_seq,
            rx_datagrams: self.rx_datagrams,
            ..Self::default()
        };
    }

    /// Whether a `PATH_HELLO` or `PATH_CLOSE` is newer than the last one.
    fn accept_control(&mut self, seq: u64) -> bool {
        let newer = self.last_control_seq.is_none_or(|last| seq > last);
        if newer {
            self.last_control_seq = Some(seq);
        }
        newer
    }
}

impl Default for PathRuntime {
    fn default() -> Self {
        Self {
            setup: None,
            registered: false,
            endpoint: None,
            feedback: PathFeedback::default(),
            tx_path_seq: 0,
            last_ping_at_us: None,
            delayed_ping_at_us: None,
            quick_probes: None,
            rtt_jitter_us: 0,
            last_rtt_us: None,
            quick_grace: false,
            rx_datagrams: 0,
            rx_data_bytes: 0,
            rx_data_packets: 0,
            path_hellos_sent: 0,
            path_acks_received: 0,
            last_ack_status: None,
            observed_endpoint: None,
            mtu: None,
            last_health: HealthState::Ready,
            arrived: ReplayWindow::new(),
            last_control_seq: None,
            closing_until_us: None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct InflightEntry {
    path_id: u8,
    bytes: u64,
    release_at_us: u64,
}

/// One address may be under validation alongside the working address.
/// Keep setup bytes and timers out of the active path's measurements.
struct Candidate {
    source: SocketAddr,
    challenge: multilink_proto::PathChallenge,
    mtu: u16,
    seq: u64,
    expires_us: u64,
    last_sent_us: Option<u64>,
    received: usize,
    sent: usize,
}

/// Established session data plane and control state.
pub(crate) struct SessionCore {
    transport: TransportSession,
    scheduler: PathScheduler,
    reorder: ReorderBuffer,
    paths: BTreeMap<u8, PathRuntime>,
    pending: BTreeMap<u8, Candidate>,
    settings: SessionSettings,
    next_ping_id: u64,
    next_heartbeat_at_us: u64,
    /// Armed only while the client is waiting for its first or next registered path.
    setup_deadline_us: Option<u64>,
    inflight: VecDeque<InflightEntry>,
    /// When to try again to send packets that wait for link capacity.
    queue_retry_at_us: Option<u64>,
    /// MTU last reported by an event.
    reported_mtu: u16,
    oversized_drops: u64,
    #[cfg(test)]
    pub(crate) fail_tick: bool,
}

impl SessionCore {
    pub(crate) fn new(
        established: multilink_proto::Established,
        settings: SessionSettings,
        now_us: u64,
    ) -> Result<Self, EngineError> {
        let scheduler = PathScheduler::new(settings.scheduler.clone())?;
        let reorder = ReorderBuffer::new(settings.reorder)?;
        let transport = TransportSession::from_established(established);
        let setup_deadline_us = settings.setup_deadline(now_us);
        let reported_mtu = settings.accepted_mtu;
        Ok(Self {
            transport,
            scheduler,
            reorder,
            paths: BTreeMap::new(),
            pending: BTreeMap::new(),
            settings,
            next_ping_id: 1,
            next_heartbeat_at_us: now_us,
            setup_deadline_us,
            inflight: VecDeque::new(),
            queue_retry_at_us: None,
            reported_mtu,
            oversized_drops: 0,
            #[cfg(test)]
            fail_tick: false,
        })
    }

    /// Configure a client path. It carries data once the server accepts it.
    pub(crate) fn configure_path(&mut self, config: ClientPathConfig, now_us: u64) {
        self.unregister_path(config.path_id, now_us);
        let runtime = self.paths.entry(config.path_id).or_default();
        runtime.reset();
        runtime.setup = Some(PathSetup {
            config,
            next_hello_at_us: Some(now_us),
            hello_delay_us: HELLO_RETRY_INITIAL_US,
        });
    }

    /// Largest inner packet that fits every path in use.
    pub(crate) fn mtu(&self) -> u16 {
        self.paths
            .values()
            .filter(|runtime| runtime.registered)
            .filter_map(|runtime| runtime.mtu)
            .fold(self.settings.accepted_mtu, u16::min)
    }

    pub(crate) fn oversized_drops(&self) -> u64 {
        self.oversized_drops
    }

    /// Whether a packet fits a path. Queued packets may be older than the
    /// current MTU.
    fn fits(&self, path_id: u8, len: usize) -> bool {
        self.paths
            .get(&path_id)
            .and_then(|runtime| runtime.mtu)
            .is_none_or(|mtu| len <= usize::from(mtu))
    }

    /// Give back the scheduler's reservation for a packet that is not sent.
    fn skip_oversized(&mut self, path_id: u8, len: usize) {
        let _ = self.scheduler.release_in_flight(path_id, len as u64);
        self.oversized_drops = self.oversized_drops.saturating_add(1);
    }

    pub(crate) fn session_id(&self) -> u64 {
        self.transport.session_id()
    }

    /// Stop using a client path and tell the server.
    pub(crate) fn close_path(
        &mut self,
        path_id: u8,
        now_us: u64,
    ) -> Result<CoreOutput, EngineError> {
        let mut output = CoreOutput::default();
        if self
            .paths
            .get(&path_id)
            .is_none_or(|runtime| runtime.setup.is_none())
        {
            return Ok(output);
        }
        self.unregister_path(path_id, now_us);
        if let Some(runtime) = self.paths.get_mut(&path_id) {
            runtime.setup = None;
        }
        output
            .outbound
            .push(self.send_control(path_id, Body::PathClose, now_us)?);
        self.pump_scheduler(now_us, &mut output)?;
        self.sync_events(&mut output);
        Ok(output)
    }

    /// Stop sending data on a path until heartbeats succeed again.
    pub(crate) fn path_failed(&mut self, path_id: u8, now_us: u64) {
        // Fails only when the path is not registered.
        let _ = self.scheduler.mark_suspect(path_id, now_us);
    }

    /// Remove a path from scheduling at once.
    fn unregister_path(&mut self, path_id: u8, now_us: u64) {
        if let Some(runtime) = self.paths.get_mut(&path_id) {
            let was_registered = std::mem::take(&mut runtime.registered);
            runtime.delayed_ping_at_us = None;
            // Only the transition to zero starts a new grace period. Retries
            // and repeated refusals of an unregistered path cannot extend it.
            if was_registered && !self.paths.values().any(|path| path.registered) {
                self.setup_deadline_us = self.settings.setup_deadline(now_us);
            }
        }
        // Fails only when the path was not registered.
        let _ = self.scheduler.remove_path(path_id);
        self.inflight.retain(|entry| entry.path_id != path_id);
    }

    fn release_closed_paths(&mut self, now_us: u64) {
        for runtime in self.paths.values_mut() {
            if runtime.closing_until_us.is_some_and(|at| now_us >= at) {
                runtime.reset();
            }
        }
    }

    /// The path a datagram arrived on. Paths may share an address, so the
    /// path named in the packet is preferred when its address matches.
    fn arrival_path(&self, arrival: Arrival, header_path: Option<u8>) -> Option<u8> {
        let address = match arrival {
            Arrival::Path(path_id) => return Some(path_id),
            Arrival::Address(address) => address,
        };
        let matches = |path_id: &u8| {
            self.paths
                .get(path_id)
                .is_some_and(|runtime| runtime.endpoint == Some(address))
        };
        header_path
            .filter(matches)
            .or_else(|| self.paths.keys().copied().find(matches))
    }

    /// Count a redundant copy for the path it used.
    fn count_copy(&mut self, arrival: Arrival, seq: u64, datagram: &[u8]) {
        let Some(path_id) = self.arrival_path(arrival, None) else {
            return;
        };
        let Some(runtime) = self.paths.get_mut(&path_id) else {
            return;
        };
        if runtime.arrived.check(seq) == ReplayDecision::Accept
            && let Some(len) = self.transport.authenticate_copy(datagram)
        {
            runtime.arrived.commit(seq);
            runtime.count_data(len as u64);
        }
    }

    fn add_path(&mut self, config: PathConfig, now_us: u64) -> Result<(), EngineError> {
        let path_id = config.path_id;
        if self.paths.get(&path_id).is_some_and(|rt| rt.registered) {
            return Ok(());
        }
        self.scheduler.register_path(config, now_us)?;
        let health = self.scheduler.health(path_id).unwrap_or(HealthState::Ready);
        let runtime = self.paths.entry(path_id).or_default();
        runtime.registered = true;
        runtime.last_health = health;
        self.reorder.expect_new_path();
        Ok(())
    }

    pub(crate) fn register_hello_path(
        &mut self,
        path_id: u8,
        now_us: u64,
    ) -> Result<(), EngineError> {
        let config = PathConfig::new(
            path_id,
            self.settings.max_path_capacity_bps,
            self.settings.default_path_rtt_us,
        )
        .with_initial_rate(self.settings.default_path_capacity_bps);
        self.add_path(config, now_us)
    }

    /// The registered path most likely to work, preferring healthy ones.
    pub(crate) fn best_path(&self) -> Option<u8> {
        let registered = || self.paths.iter().filter(|(_, runtime)| runtime.registered);
        registered()
            .find(|(id, _)| {
                self.scheduler
                    .health(**id)
                    .is_some_and(HealthState::is_schedulable)
            })
            .or_else(|| registered().next())
            .map(|(&id, _)| id)
    }

    /// Build and encrypt a control message on a path. Used by the client
    /// engine to send `PATH_HELLO` after install.
    pub(crate) fn send_control(
        &mut self,
        path_id: u8,
        body: Body,
        now_us: u64,
    ) -> Result<CoreOutbound, EngineError> {
        self.send_control_to(path_id, body, now_us, None)
    }

    fn send_control_to(
        &mut self,
        path_id: u8,
        body: Body,
        now_us: u64,
        destination_override: Option<SocketAddr>,
    ) -> Result<CoreOutbound, EngineError> {
        // Setup may be retried from another address, or refused statelessly.
        // Count only probes and data in path_seq on both ends.
        let measured = matches!(body, Body::Ping(_) | Body::Pong(_));
        let packet = InnerPacket::new(path_id, now_us, body);
        let datagram = self.transport.send(&packet)?;
        if measured {
            let runtime = self.paths.entry(path_id).or_default();
            runtime.tx_path_seq = runtime.tx_path_seq.saturating_add(1);
        }
        let destination = destination_override
            .or_else(|| self.paths.get(&path_id).and_then(|path| path.endpoint));
        Ok(CoreOutbound {
            path_id,
            destination,
            datagram,
        })
    }

    fn send_due_hellos(&mut self, now_us: u64, output: &mut CoreOutput) -> Result<(), EngineError> {
        let mut due = Vec::new();
        for (&path_id, runtime) in &mut self.paths {
            if let Some(setup) = &mut runtime.setup
                && setup.next_hello_at_us.is_some_and(|at| now_us >= at)
            {
                setup.next_hello_at_us = Some(now_us.saturating_add(setup.hello_delay_us));
                setup.hello_delay_us = (setup.hello_delay_us * 2).min(HELLO_RETRY_MAX_US);
                due.push(path_id);
            }
        }
        for path_id in due {
            self.send_path_hello(path_id, now_us, output)?;
        }
        Ok(())
    }

    fn send_path_hello(
        &mut self,
        path_id: u8,
        now_us: u64,
        output: &mut CoreOutput,
    ) -> Result<(), EngineError> {
        let Some(runtime) = self.paths.get_mut(&path_id) else {
            return Ok(());
        };
        let Some(setup) = &runtime.setup else {
            return Ok(());
        };
        let path = &setup.config;
        let body = Body::PathHello(PathHello {
            path_id: path.path_id,
            if_index: path.if_index,
            local_ip: path.local_ip,
            mtu: path.mtu.min(self.settings.accepted_mtu),
            label: path.label.clone(),
        });
        runtime.path_hellos_sent = runtime.path_hellos_sent.saturating_add(1);
        let outbound = self.send_control(path_id, body, now_us)?;
        output.outbound.push(outbound);
        Ok(())
    }

    /// Apply the server's answer to a `PATH_HELLO`.
    fn apply_path_status(
        &mut self,
        path_id: u8,
        status: PathAckStatus,
        server_mtu: u16,
        now_us: u64,
        output: &mut CoreOutput,
    ) -> Result<(), EngineError> {
        let Some(runtime) = self.paths.get_mut(&path_id) else {
            return Ok(());
        };
        let Some(setup) = &mut runtime.setup else {
            return Ok(());
        };
        setup.next_hello_at_us = None;
        if status == PathAckStatus::Accepted {
            let path = &setup.config;
            runtime.mtu = Some(path.mtu.min(server_mtu));
            let config = PathConfig::new(path_id, path.capacity_bps, path.base_rtt_us)
                .with_initial_rate(path.initial_bps)
                .with_backup(path.backup);
            if !runtime.registered {
                self.add_path(config, now_us)?;
                self.setup_deadline_us = None;
                self.send_ping(path_id, now_us, output)?;
            }
        } else if runtime.registered {
            self.unregister_path(path_id, now_us);
        }
        Ok(())
    }

    pub(crate) fn send_session_close(
        &mut self,
        path_id: u8,
        reason: SessionCloseReason,
        text: &str,
        now_us: u64,
    ) -> Result<CoreOutbound, EngineError> {
        let body = Body::SessionClose(multilink_proto::SessionClose {
            reason,
            text: text.to_owned(),
        });
        self.send_control(path_id, body, now_us)
    }

    /// `SESSION_CLOSE` on every registered path: any single copy may be lost.
    pub(crate) fn close_session(
        &mut self,
        reason: SessionCloseReason,
        text: &str,
        now_us: u64,
    ) -> Vec<CoreOutbound> {
        let registered: Vec<u8> = self
            .paths
            .iter()
            .filter(|(_, runtime)| runtime.registered)
            .map(|(&path_id, _)| path_id)
            .collect();
        registered
            .into_iter()
            .filter_map(|path_id| self.send_session_close(path_id, reason, text, now_us).ok())
            .collect()
    }

    pub(crate) fn tick(&mut self, now_us: u64) -> Result<CoreOutput, EngineError> {
        #[cfg(test)]
        if self.fail_tick {
            return Err(EngineError::NotConnected);
        }
        let mut output = CoreOutput::default();
        self.release_due_inflight(now_us)?;
        self.pending.retain(|_, p| now_us < p.expires_us);
        self.release_closed_paths(now_us);
        self.scheduler.tick(now_us);
        let steps = self.reorder.poll(now_us);
        append_reorder_steps(steps, &mut output);
        if now_us >= self.next_heartbeat_at_us {
            let interval = self.settings.heartbeat_interval_us.max(1);
            self.next_heartbeat_at_us = now_us.saturating_add(interval);
            self.heartbeat(now_us, &mut output)?;
        }
        self.send_due_hellos(now_us, &mut output)?;
        self.send_delayed_pings(now_us, &mut output)?;
        self.step_quick_probes(now_us, &mut output)?;
        self.pump_scheduler(now_us, &mut output)?;
        self.sync_events(&mut output);
        Ok(output)
    }

    pub(crate) fn submit_data(
        &mut self,
        payload: Vec<u8>,
        now_us: u64,
    ) -> Result<CoreOutput, EngineError> {
        let max = usize::from(self.mtu());
        if payload.is_empty() {
            return Err(EngineError::Codec(CodecError::EmptyData));
        }
        if payload.len() > max {
            self.oversized_drops = self.oversized_drops.saturating_add(1);
            return Err(EngineError::PayloadTooLarge {
                len: payload.len(),
                max,
            });
        }
        let result = self.scheduler.submit(payload, now_us);
        let mut output = CoreOutput::default();
        if let ScheduleOutcome::Sent { packet, path_ids } = result.outcome {
            if path_ids.len() > 1 {
                self.emit_redundant(&path_ids, &packet, now_us, &mut output)?;
            } else if let Some(&path_id) = path_ids.first() {
                self.emit_data(path_id, &packet, now_us, &mut output)?;
            }
        }
        self.pump_scheduler(now_us, &mut output)?;
        self.sync_events(&mut output);
        Ok(output)
    }

    pub(crate) fn handle_datagram(
        &mut self,
        arrival: Arrival,
        datagram: &[u8],
        now_us: u64,
    ) -> Result<CoreOutput, EngineError> {
        let mut output = CoreOutput::default();
        // Receiving a packet uses up its sequence number. DATA from an unknown
        // address must not do that, or it would block the genuine copy.
        if self.arrival_path(arrival, None).is_none()
            && matches!(
                decode_outer_frame(datagram),
                Ok(OuterFrame::Encrypted(frame)) if frame.outer_type == OuterType::Data
            )
        {
            return Ok(output);
        }
        let opened = match self.transport.receive(datagram) {
            Ok(opened) => opened,
            Err(TransportError::ReplayDuplicate(seq)) => {
                self.count_copy(arrival, seq, datagram);
                return Ok(output);
            }
            Err(_) => return Ok(output),
        };
        let path_id = opened.packet.path_id;
        let body = opened.packet.body;
        let seq = opened.seq;
        let role = self.settings.role;

        // Only HELLO and a matching proof may establish a new address.
        // DATA copies may arrive on any validated path.
        let arrival_path = self.arrival_path(arrival, Some(path_id));
        let accepted = match body {
            Body::PathHello(_) | Body::PathResponse(_) => role == SessionRole::Server,
            Body::PathChallenge(_) => {
                role == SessionRole::Client
                    && arrival_path == Some(path_id)
                    && self
                        .paths
                        .get(&path_id)
                        .is_some_and(|path| path.setup.is_some())
            }
            Body::PathClose if role == SessionRole::Server => {
                arrival_path == Some(path_id)
                    || matches!(arrival, Arrival::Address(src) if self.pending.get(&path_id)
                        .is_some_and(|c| c.source == src && now_us < c.expires_us))
            }
            Body::Data(_) | Body::SessionClose(_) | Body::Error(_) => arrival_path.is_some(),
            _ => arrival_path == Some(path_id),
        };
        if !matches!(body, Body::Data(_)) {
            let steps = self.reorder.note_control(seq, now_us);
            append_reorder_steps(steps, &mut output);
        }
        if !accepted {
            return Ok(output);
        }
        output.peer_active = !matches!(
            body,
            Body::PathHello(_) | Body::PathResponse(_) | Body::PathClose
        ) || arrival_path == Some(path_id) && matches!(body, Body::PathClose);
        let arrival_path = arrival_path.unwrap_or(path_id);
        if matches!(body, Body::Ping(_) | Body::Pong(_)) {
            self.paths.entry(arrival_path).or_default().rx_datagrams += 1;
        }

        match body {
            Body::Data(data) => {
                let runtime = self.paths.entry(arrival_path).or_default();
                runtime.arrived.commit(seq);
                runtime.count_data(data.len() as u64);
                let steps = self.reorder.push_data(seq, data, now_us);
                append_reorder_steps(steps, &mut output);
            }
            Body::PathHello(hello) => {
                if let Arrival::Address(source) = arrival {
                    self.handle_path_hello(
                        path_id,
                        hello,
                        seq,
                        (source, datagram.len()),
                        now_us,
                        &mut output,
                    )?;
                }
            }
            Body::PathResponse(response) => {
                if let Arrival::Address(source) = arrival
                    && let Some(proof) = self.pending.get(&path_id)
                    && source == proof.source
                    && now_us < proof.expires_us
                    && response.token == proof.challenge.token
                {
                    self.activate(path_id, source, proof.mtu, proof.seq, now_us, &mut output)?;
                }
            }
            Body::PathChallenge(challenge) if role == SessionRole::Client => {
                let answer = Body::PathResponse(multilink_proto::PathResponse {
                    token: challenge.token,
                });
                output
                    .outbound
                    .push(self.send_control_to(path_id, answer, now_us, None)?);
            }
            Body::PathChallenge(_) => {}
            Body::PathAck(ack) => {
                if role == SessionRole::Client {
                    let runtime = self.paths.entry(path_id).or_default();
                    runtime.path_acks_received = runtime.path_acks_received.saturating_add(1);
                    runtime.last_ack_status = Some(ack.status);
                    runtime.observed_endpoint = Some(SocketAddr::new(
                        ip_from_bytes(ack.observed_ip),
                        ack.observed_port,
                    ));
                    output.events.push(CoreEvent::PathAck {
                        path_id,
                        status: ack.status,
                        server_mtu: ack.server_mtu,
                        observed_ip: ack.observed_ip,
                        observed_port: ack.observed_port,
                    });
                    self.apply_path_status(
                        path_id,
                        ack.status,
                        ack.server_mtu,
                        now_us,
                        &mut output,
                    )?;
                }
            }
            Body::Ping(ping) => {
                let pong = {
                    let runtime = self.paths.entry(path_id).or_default();
                    let rx_lost = ping.path_seq.saturating_sub(runtime.rx_datagrams);
                    Pong {
                        ping_id: ping.ping_id,
                        echo_time_us: ping.send_time_us,
                        recv_time_us: now_us,
                        send_time_us: now_us,
                        path_seq: ping.path_seq,
                        rx_bytes: runtime.rx_data_bytes,
                        rx_packets: runtime.rx_data_packets,
                        rx_lost,
                        queue_delay_us: ping.queue_delay_us,
                    }
                };
                output.events.push(CoreEvent::PingReceived {
                    path_id,
                    ping_id: ping.ping_id,
                });
                let closed = role == SessionRole::Client
                    && self
                        .paths
                        .get(&path_id)
                        .is_none_or(|runtime| runtime.setup.is_none());
                // A ping for a closed path means that PATH_CLOSE was lost.
                let answer = if closed {
                    Body::PathClose
                } else {
                    Body::Pong(pong)
                };
                let reply = self.send_control_to(path_id, answer, now_us, None)?;
                output.outbound.push(reply);
            }
            Body::Pong(pong) => {
                // A PONG to any ping in the quick sequence cancels it, even
                // when a later probe replaced the single pending-ping slot.
                let quick_knows = self
                    .paths
                    .get(&path_id)
                    .and_then(|runtime| runtime.quick_probes.as_ref())
                    .is_some_and(|quick| quick.ping_ids.contains(&pong.ping_id));
                let pong_result = self
                    .paths
                    .get_mut(&path_id)
                    .and_then(|runtime| runtime.feedback.on_pong(&pong, now_us));
                if let Some((rtt_us, update)) = pong_result {
                    self.scheduler.apply_metrics(update, now_us)?;
                    self.scheduler.record_heartbeat_success(path_id, now_us)?;
                    if let Some(runtime) = self.paths.get_mut(&path_id) {
                        if let Some(previous) = runtime.last_rtt_us {
                            let variation = rtt_us.abs_diff(previous);
                            runtime.rtt_jitter_us = runtime
                                .rtt_jitter_us
                                .saturating_mul(3)
                                .saturating_add(variation)
                                / 4;
                        }
                        runtime.last_rtt_us = Some(rtt_us);
                    }
                    output.events.push(CoreEvent::PongReceived {
                        path_id,
                        ping_id: pong.ping_id,
                        rtt_us,
                    });
                } else if quick_knows {
                    // Late PONG to an earlier quick probe: the path answers,
                    // so clear the miss the unanswered heartbeat recorded.
                    self.scheduler.record_heartbeat_success(path_id, now_us)?;
                }
                if quick_knows && let Some(runtime) = self.paths.get_mut(&path_id) {
                    runtime.quick_probes = None;
                }
            }
            Body::PathClose => {
                let runtime = self.paths.entry(path_id).or_default();
                if role == SessionRole::Server && runtime.accept_control(seq) {
                    if self
                        .pending
                        .get(&path_id)
                        .is_some_and(|proof| seq > proof.seq)
                    {
                        self.pending.remove(&path_id);
                    }
                    if !output.peer_active {
                        return Ok(output);
                    }
                    let grace = self.settings.heartbeat_interval_us.saturating_mul(3);
                    runtime.closing_until_us = Some(now_us.saturating_add(grace));
                    self.unregister_path(path_id, now_us);
                    self.pump_scheduler(now_us, &mut output)?;
                    output.events.push(CoreEvent::PathClose { path_id });
                }
            }
            Body::SessionClose(close) => {
                output.events.push(CoreEvent::SessionClose {
                    reason: close.reason,
                    text: close.text,
                });
            }
            Body::Error(error) => {
                output.events.push(CoreEvent::RemoteError {
                    code: error.code,
                    text: error.text,
                });
            }
        }
        self.sync_events(&mut output);
        Ok(output)
    }

    fn handle_path_hello(
        &mut self,
        path_id: u8,
        hello: PathHello,
        seq: u64,
        incoming: (SocketAddr, usize),
        now_us: u64,
        output: &mut CoreOutput,
    ) -> Result<(), EngineError> {
        let (source, bytes) = incoming;
        self.pending.retain(|_, proof| now_us < proof.expires_us);
        let active = self.paths.get(&path_id);
        if active
            .and_then(|p| p.last_control_seq)
            .is_some_and(|last| seq <= last)
        {
            return Ok(());
        }
        let registered = active.is_some_and(|path| path.registered);
        let reserved = self.paths.values().filter(|p| p.registered).count()
            + self
                .pending
                .keys()
                .filter(|id| !self.paths.get(id).is_some_and(|p| p.registered))
                .count();
        let status = if !registered
            && !self.pending.contains_key(&path_id)
            && reserved >= self.settings.max_paths
        {
            PathAckStatus::PathLimit
        } else if hello.mtu > self.settings.accepted_mtu {
            PathAckStatus::Mtu
        } else {
            PathAckStatus::Accepted
        };
        if status != PathAckStatus::Accepted {
            return self.acknowledge(path_id, status, source, now_us, output);
        }
        if registered && active.and_then(|path| path.endpoint) == Some(source) {
            return self.activate(path_id, source, hello.mtu, seq, now_us, output);
        }

        let proof = match self.pending.entry(path_id) {
            std::collections::btree_map::Entry::Vacant(slot) => {
                let token = multilink_proto::random_bytes::<8>()
                    .map_err(|err| EngineError::Random(err.to_string()))?;
                slot.insert(Candidate {
                    source,
                    challenge: multilink_proto::PathChallenge { token },
                    mtu: hello.mtu,
                    seq,
                    expires_us: now_us.saturating_add(5_000_000),
                    last_sent_us: None,
                    received: 0,
                    sent: 0,
                })
            }
            std::collections::btree_map::Entry::Occupied(slot) => {
                let proof = slot.into_mut();
                if proof.source != source || seq <= proof.seq {
                    return Ok(());
                }
                proof.seq = seq;
                proof.mtu = hello.mtu;
                proof
            }
        };
        proof.received = proof.received.saturating_add(bytes);
        if proof
            .last_sent_us
            .is_some_and(|last| now_us.saturating_sub(last) < HELLO_RETRY_INITIAL_US)
        {
            return Ok(());
        }
        // The setup messages have fixed wire lengths. Check credit before
        // consuming a transport sequence number, including on retries.
        let cost = multilink_proto::PREFIX_LEN
            + multilink_proto::CLEAR_HEADER_LEN
            + multilink_proto::INNER_HEADER_LEN
            + multilink_proto::AEAD_TAG_LEN
            + proof.challenge.token.len();
        if proof.sent.saturating_add(cost) > proof.received.saturating_mul(3) {
            return Ok(());
        }
        proof.last_sent_us = Some(now_us);
        proof.sent += cost;
        let challenge = Body::PathChallenge(proof.challenge);
        output
            .outbound
            .push(self.send_control_to(path_id, challenge, now_us, Some(source))?);
        Ok(())
    }

    fn activate(
        &mut self,
        path_id: u8,
        source: SocketAddr,
        mtu: u16,
        seq: u64,
        now_us: u64,
        output: &mut CoreOutput,
    ) -> Result<(), EngineError> {
        let runtime = self.paths.entry(path_id).or_default();
        if !runtime.accept_control(seq) {
            return Ok(());
        }
        if self
            .pending
            .get(&path_id)
            .is_some_and(|candidate| candidate.source == source)
        {
            self.pending.remove(&path_id);
        }
        if !runtime.registered || runtime.endpoint != Some(source) {
            self.unregister_path(path_id, now_us);
            self.paths.entry(path_id).or_default().reset();
            self.register_hello_path(path_id, now_us)?;
        }
        let runtime = self.paths.entry(path_id).or_default();
        runtime.endpoint = Some(source);
        runtime.mtu = Some(mtu);
        runtime.last_ack_status = None;
        output.peer_active = true;
        output
            .events
            .push(CoreEvent::PathRegistered { path_id, mtu });
        self.acknowledge(path_id, PathAckStatus::Accepted, source, now_us, output)
    }

    fn acknowledge(
        &mut self,
        path_id: u8,
        status: PathAckStatus,
        source: SocketAddr,
        now_us: u64,
        output: &mut CoreOutput,
    ) -> Result<(), EngineError> {
        let ack = PathAck {
            path_id,
            status,
            observed_ip: ip_to_mapped_bytes(source.ip()),
            observed_port: source.port(),
            server_mtu: self.settings.accepted_mtu,
            server_time_us: now_us,
        };
        let reply = self.send_control_to(path_id, Body::PathAck(ack), now_us, Some(source))?;
        output.outbound.push(reply);
        Ok(())
    }

    fn heartbeat(&mut self, now_us: u64, output: &mut CoreOutput) -> Result<(), EngineError> {
        let ids: Vec<u8> = self
            .paths
            .iter()
            .filter(|(_, runtime)| runtime.registered)
            .map(|(&id, _)| id)
            .collect();
        for path_id in ids {
            let Some(health) = self.scheduler.health(path_id) else {
                continue;
            };
            let quick_grace = self
                .paths
                .get(&path_id)
                .is_some_and(|runtime| runtime.quick_grace);
            let unanswered = self.paths.get(&path_id).is_some_and(|runtime| {
                !runtime.quick_grace
                    && (runtime.feedback.pending_ping().is_some()
                        || runtime.delayed_ping_at_us.is_some())
            });
            let mut recorded_miss = false;
            if unanswered {
                recorded_miss = true;
                if let Some(runtime) = self.paths.get_mut(&path_id) {
                    runtime.feedback.on_heartbeat_miss();
                }
                self.scheduler.record_heartbeat_miss(path_id, now_us)?;
            }
            if quick_grace {
                // The verification probe scheduled by an early quick decision
                // must not count as this heartbeat's miss, keeping Dead on the
                // third heartbeat exactly as without quick probes.
                if let Some(runtime) = self.paths.get_mut(&path_id) {
                    runtime.quick_grace = false;
                }
            }
            let health_after = self.scheduler.health(path_id).unwrap_or(health);
            let skip_dead_probe = if health_after == HealthState::Dead {
                self.paths
                    .get(&path_id)
                    .and_then(|runtime| runtime.last_ping_at_us)
                    .is_some_and(|last| {
                        now_us < last.saturating_add(self.settings.dead_probe_interval_us)
                    })
            } else {
                false
            };
            if health != HealthState::Suspect && health_after == HealthState::Suspect {
                // Start address validation before the delayed probe. Otherwise
                // a rebound path's first probe beats its proof to the server.
                self.send_path_hello(path_id, now_us, output)?;
                // Data stops on this path now. An immediate ping would join
                // the queue that lost the previous ones, so let it drain.
                let delay = self.settings.heartbeat_interval_us / 4;
                if let Some(runtime) = self.paths.get_mut(&path_id) {
                    runtime.delayed_ping_at_us = Some(now_us.saturating_add(delay));
                }
            } else if !skip_dead_probe {
                self.send_ping(path_id, now_us, output)?;
            }
            // Only the first consecutive miss stays schedulable: the second
            // miss already transitions to Suspect in the block above.
            if recorded_miss
                && matches!(health, HealthState::Ready | HealthState::Degraded)
                && matches!(health_after, HealthState::Ready | HealthState::Degraded)
            {
                self.arm_quick_probes(path_id, now_us);
            }
        }
        Ok(())
    }

    /// Start the quick-probe sequence after one unanswered heartbeat. The
    /// heartbeat ping itself is probe zero; two more are sent by
    /// [`Self::step_quick_probes`].
    fn arm_quick_probes(&mut self, path_id: u8, now_us: u64) {
        let Some(ping_id) = self
            .paths
            .get(&path_id)
            .and_then(|runtime| runtime.feedback.pending_ping())
            .map(|pending| pending.ping_id)
        else {
            return;
        };
        if let Some(runtime) = self.paths.get_mut(&path_id) {
            runtime.quick_probes = Some(QuickProbeState {
                ping_ids: vec![ping_id],
                extra_sent: 0,
                next_event_at_us: now_us.saturating_add(QUICK_PROBE_GAP_US),
            });
        }
    }

    /// Send the two extra probes ~100 ms apart and, if no PONG from the
    /// sequence arrived by the adaptive deadline, move the path to Suspect.
    fn step_quick_probes(
        &mut self,
        now_us: u64,
        output: &mut CoreOutput,
    ) -> Result<(), EngineError> {
        let ids: Vec<u8> = self.paths.keys().copied().collect();
        for path_id in ids {
            let schedulable = self
                .scheduler
                .health(path_id)
                .is_some_and(|health| matches!(health, HealthState::Ready | HealthState::Degraded));
            let send_more = {
                let Some(runtime) = self.paths.get_mut(&path_id) else {
                    continue;
                };
                let Some(quick) = runtime.quick_probes.as_mut() else {
                    continue;
                };
                if !schedulable {
                    runtime.quick_probes = None;
                    continue;
                }
                if now_us < quick.next_event_at_us {
                    continue;
                }
                quick.extra_sent < QUICK_PROBE_COUNT
            };
            if send_more {
                self.send_ping(path_id, now_us, output)?;
                let last_probe = {
                    let Some(runtime) = self.paths.get_mut(&path_id) else {
                        continue;
                    };
                    let Some(quick) = runtime.quick_probes.as_mut() else {
                        continue;
                    };
                    if let Some(ping_id) = runtime
                        .feedback
                        .pending_ping()
                        .map(|pending| pending.ping_id)
                    {
                        quick.ping_ids.push(ping_id);
                    }
                    quick.extra_sent = quick.extra_sent.saturating_add(1);
                    if quick.extra_sent < QUICK_PROBE_COUNT {
                        quick.next_event_at_us = now_us.saturating_add(QUICK_PROBE_GAP_US);
                        false
                    } else {
                        true
                    }
                };
                if last_probe {
                    let wait_us = self.quick_decision_wait(path_id, now_us);
                    if let Some(runtime) = self.paths.get_mut(&path_id)
                        && let Some(quick) = runtime.quick_probes.as_mut()
                    {
                        quick.next_event_at_us = now_us.saturating_add(wait_us);
                    }
                }
            } else {
                // Decision deadline reached with no cancelling PONG.
                let still_schedulable = self.scheduler.health(path_id).is_some_and(|health| {
                    matches!(health, HealthState::Ready | HealthState::Degraded)
                });
                if !still_schedulable {
                    if let Some(runtime) = self.paths.get_mut(&path_id) {
                        runtime.quick_probes = None;
                    }
                    continue;
                }
                // Suspect early for scheduling, then mirror the normal
                // Suspect-transition probing: PATH_HELLO now and a verification
                // ping at heartbeat/4.
                self.scheduler.mark_suspect(path_id, now_us)?;
                self.send_path_hello(path_id, now_us, output)?;
                let delayed = self.settings.heartbeat_interval_us / 4;
                if let Some(runtime) = self.paths.get_mut(&path_id) {
                    // Drop the unanswered Q2 pending, but keep the normal
                    // delayed probe. quick_grace makes the next heartbeat
                    // ignore that probe's pending, preserving the third
                    // heartbeat Dead timing from the non-quick path.
                    runtime.feedback.on_heartbeat_miss();
                    runtime.delayed_ping_at_us = Some(now_us.saturating_add(delayed));
                    runtime.quick_grace = true;
                    runtime.quick_probes = None;
                }
            }
        }
        Ok(())
    }

    /// Wait after the last quick probe before Suspect. Grows with measured RTT
    /// and its variation so slow or jittery links are not judged dead before a
    /// PONG can return. The 100 ms floor matches the probe spacing.
    fn quick_decision_wait(&mut self, path_id: u8, now_us: u64) -> u64 {
        let (srtt, min_rtt) = self
            .scheduler
            .path_snapshot(path_id, now_us)
            .map(|snapshot| (snapshot.srtt_us, snapshot.min_rtt_us))
            .unwrap_or((0, 0));
        let rtt_base = srtt.max(min_rtt);
        let jitter = self
            .paths
            .get(&path_id)
            .map(|runtime| runtime.rtt_jitter_us)
            .unwrap_or(0);
        // RTO-style margin: a quarter RTT of safety plus four jitter EWMAs.
        let margin = rtt_base / 4 + jitter.saturating_mul(4);
        rtt_base
            .saturating_add(margin)
            .max(QUICK_PROBE_DECISION_MIN_US)
    }

    fn send_delayed_pings(
        &mut self,
        now_us: u64,
        output: &mut CoreOutput,
    ) -> Result<(), EngineError> {
        let due: Vec<u8> = self
            .paths
            .iter()
            .filter(|(_, runtime)| runtime.delayed_ping_at_us.is_some_and(|at| now_us >= at))
            .map(|(&id, _)| id)
            .collect();
        for path_id in due {
            self.send_ping(path_id, now_us, output)?;
        }
        Ok(())
    }

    fn send_ping(
        &mut self,
        path_id: u8,
        now_us: u64,
        output: &mut CoreOutput,
    ) -> Result<(), EngineError> {
        // The path may be silent because its address changed. The server only
        // answers known addresses, so introduce the path again.
        if matches!(
            self.scheduler.health(path_id),
            Some(HealthState::Suspect | HealthState::Dead)
        ) {
            self.send_path_hello(path_id, now_us, output)?;
        }
        let queue_delay_us = self
            .scheduler
            .path_snapshot(path_id, now_us)
            .map(|snapshot| snapshot.queue_delay_us.min(u64::from(u32::MAX)) as u32)
            .unwrap_or(0);
        let ping_id = self.next_ping_id;
        self.next_ping_id = self.next_ping_id.saturating_add(1);
        let (path_seq, rx_bytes, rx_packets) = {
            let runtime = self.paths.entry(path_id).or_default();
            (
                runtime.tx_path_seq.saturating_add(1),
                runtime.rx_data_bytes,
                runtime.rx_data_packets,
            )
        };
        let body = Body::Ping(Ping {
            ping_id,
            send_time_us: now_us,
            path_seq,
            rx_bytes,
            rx_packets,
            rx_lost: 0,
            queue_delay_us,
        });
        let outbound = self.send_control_to(path_id, body, now_us, None)?;
        let runtime = self.paths.entry(path_id).or_default();
        runtime.feedback.on_ping_sent(ping_id, now_us, path_id);
        runtime.last_ping_at_us = Some(now_us);
        runtime.delayed_ping_at_us = None;
        output.outbound.push(outbound);
        Ok(())
    }

    fn emit_data(
        &mut self,
        path_id: u8,
        payload: &[u8],
        now_us: u64,
        output: &mut CoreOutput,
    ) -> Result<(), EngineError> {
        if !self.fits(path_id, payload.len()) {
            self.skip_oversized(path_id, payload.len());
            return Ok(());
        }
        let packet = InnerPacket::new(path_id, now_us, Body::Data(payload.to_vec()));
        let datagram = match self.transport.send(&packet) {
            Ok(datagram) => datagram,
            Err(error) => {
                let _ = self
                    .scheduler
                    .release_in_flight(path_id, payload.len() as u64);
                return Err(error.into());
            }
        };
        let destination = if self.settings.role == SessionRole::Server {
            self.paths
                .get(&path_id)
                .and_then(|runtime| runtime.endpoint)
        } else {
            None
        };
        if self.settings.role == SessionRole::Server && destination.is_none() {
            let _ = self
                .scheduler
                .release_in_flight(path_id, payload.len() as u64);
            return Ok(());
        }
        if let Some(runtime) = self.paths.get_mut(&path_id) {
            runtime.tx_path_seq = runtime.tx_path_seq.saturating_add(1);
        }
        let release_delay = self
            .scheduler
            .path_snapshot(path_id, now_us)
            .map(|snapshot| snapshot.srtt_us)
            .unwrap_or(1)
            .max(1);
        self.inflight.push_back(InflightEntry {
            path_id,
            bytes: payload.len() as u64,
            release_at_us: now_us.saturating_add(release_delay),
        });
        output.outbound.push(CoreOutbound {
            path_id,
            destination,
            datagram,
        });
        Ok(())
    }

    fn emit_redundant(
        &mut self,
        path_ids: &[u8],
        payload: &[u8],
        now_us: u64,
        output: &mut CoreOutput,
    ) -> Result<(), EngineError> {
        let (path_ids, too_small): (Vec<u8>, Vec<u8>) = path_ids
            .iter()
            .partition(|&&path_id| self.fits(path_id, payload.len()));
        for path_id in too_small {
            self.skip_oversized(path_id, payload.len());
        }
        let Some(&primary_path) = path_ids.first() else {
            return Ok(());
        };
        let packet = InnerPacket::new(primary_path, now_us, Body::Data(payload.to_vec()));
        let datagram = match self.transport.send(&packet) {
            Ok(datagram) => datagram,
            Err(error) => {
                for &path_id in &path_ids {
                    let _ = self
                        .scheduler
                        .release_in_flight(path_id, payload.len() as u64);
                }
                return Err(error.into());
            }
        };
        for &path_id in &path_ids {
            let destination = if self.settings.role == SessionRole::Server {
                self.paths
                    .get(&path_id)
                    .and_then(|runtime| runtime.endpoint)
            } else {
                None
            };
            if self.settings.role == SessionRole::Server && destination.is_none() {
                let _ = self
                    .scheduler
                    .release_in_flight(path_id, payload.len() as u64);
                continue;
            }
            if let Some(runtime) = self.paths.get_mut(&path_id) {
                runtime.tx_path_seq = runtime.tx_path_seq.saturating_add(1);
            }
            let release_delay = self
                .scheduler
                .path_snapshot(path_id, now_us)
                .map(|snapshot| snapshot.srtt_us)
                .unwrap_or(1)
                .max(1);
            self.inflight.push_back(InflightEntry {
                path_id,
                bytes: payload.len() as u64,
                release_at_us: now_us.saturating_add(release_delay),
            });
            output.outbound.push(CoreOutbound {
                path_id,
                destination,
                datagram: datagram.clone(),
            });
        }
        Ok(())
    }

    fn pump_scheduler(&mut self, now_us: u64, output: &mut CoreOutput) -> Result<(), EngineError> {
        loop {
            let results = self.scheduler.poll(now_us);
            if results.is_empty() {
                break;
            }
            for result in results {
                if let ScheduleOutcome::Sent { packet, path_ids } = result.outcome {
                    if path_ids.len() > 1 {
                        self.emit_redundant(&path_ids, &packet, now_us, output)?;
                    } else if let Some(&path_id) = path_ids.first() {
                        self.emit_data(path_id, &packet, now_us, output)?;
                    }
                }
            }
        }
        // Without a healthy path, only a heartbeat can help.
        let waiting = self.scheduler.queue_len() > 0
            && self.paths.keys().any(|&path_id| {
                self.scheduler
                    .health(path_id)
                    .is_some_and(HealthState::is_schedulable)
            });
        self.queue_retry_at_us = waiting.then(|| now_us.saturating_add(QUEUE_RETRY_US));
        Ok(())
    }

    fn release_due_inflight(&mut self, now_us: u64) -> Result<(), EngineError> {
        let mut remaining = VecDeque::new();
        while let Some(entry) = self.inflight.pop_front() {
            if entry.release_at_us <= now_us {
                match self.scheduler.release_in_flight(entry.path_id, entry.bytes) {
                    Ok(()) => {}
                    Err(SchedulerError::UnknownPath(_)) | Err(SchedulerError::InvalidPathId(_)) => {
                    }
                    Err(error) => return Err(error.into()),
                }
            } else {
                remaining.push_back(entry);
            }
        }
        self.inflight = remaining;
        Ok(())
    }

    /// Report changes of the MTU and of path health.
    fn sync_events(&mut self, output: &mut CoreOutput) {
        let mtu = self.mtu();
        if self.reported_mtu != mtu {
            self.reported_mtu = mtu;
            output.events.push(CoreEvent::MtuChanged { mtu });
        }
        let ids: Vec<u8> = self.paths.keys().copied().collect();
        for path_id in ids {
            let Some(health) = self.scheduler.health(path_id) else {
                continue;
            };
            let Some(runtime) = self.paths.get_mut(&path_id) else {
                continue;
            };
            if !runtime.registered || runtime.last_health == health {
                continue;
            }
            let from = runtime.last_health;
            runtime.last_health = health;
            output.events.push(CoreEvent::HealthChanged {
                path_id,
                from,
                to: health,
            });
        }
    }

    pub(crate) fn next_timer_us(&self) -> Option<u64> {
        self.paths
            .values()
            .flat_map(|runtime| {
                let hello = runtime.setup.as_ref().and_then(|s| s.next_hello_at_us);
                let quick = runtime.quick_probes.as_ref().map(|q| q.next_event_at_us);
                [runtime.delayed_ping_at_us, hello, quick]
            })
            .flatten()
            .chain(self.reorder.gap_deadline_us())
            .chain(self.queue_retry_at_us)
            .chain(self.setup_deadline_us)
            .chain([self.next_heartbeat_at_us])
            .min()
    }

    pub(crate) fn setup_expired(&self, now_us: u64) -> bool {
        self.setup_deadline_us
            .is_some_and(|deadline| now_us >= deadline)
    }

    /// Whether every registered path is dead, or none was registered in time.
    pub(crate) fn has_no_usable_path(&self, now_us: u64) -> bool {
        let mut any = false;
        for (&path_id, runtime) in &self.paths {
            if !runtime.registered {
                continue;
            }
            any = true;
            if self.scheduler.health(path_id) != Some(HealthState::Dead) {
                return false;
            }
        }
        any || self.setup_expired(now_us)
    }

    pub(crate) fn snapshots(&mut self, now_us: u64) -> Vec<PathSnapshot> {
        self.scheduler.snapshots(now_us)
    }

    pub(crate) fn transport_stats(&self) -> &TransportStats {
        self.transport.stats()
    }

    pub(crate) fn scheduler_stats(&self) -> &SchedulerStats {
        self.scheduler.stats()
    }

    pub(crate) fn reorder_stats(&self) -> &ReorderStats {
        self.reorder.stats()
    }

    pub(crate) fn path_ack_count(&self, path_id: u8) -> u64 {
        self.paths
            .get(&path_id)
            .map_or(0, |runtime| runtime.path_acks_received)
    }

    pub(crate) fn path_hello_count(&self, path_id: u8) -> u64 {
        self.paths
            .get(&path_id)
            .map_or(0, |runtime| runtime.path_hellos_sent)
    }
}

fn append_reorder_steps(steps: Vec<ReorderStep>, output: &mut CoreOutput) {
    for step in steps {
        if let ReorderStep::Delivered(delivered) = step {
            output.delivered.push(delivered.data);
        }
    }
}

pub(crate) fn ip_to_mapped_bytes(ip: IpAddr) -> [u8; 16] {
    match ip {
        IpAddr::V4(v4) => {
            let mut out = [0u8; 16];
            out[10] = 0xff;
            out[11] = 0xff;
            out[12..16].copy_from_slice(&v4.octets());
            out
        }
        IpAddr::V6(v6) => v6.octets(),
    }
}

fn ip_from_bytes(bytes: [u8; 16]) -> IpAddr {
    if bytes[..10] == [0u8; 10] && bytes[10] == 0xff && bytes[11] == 0xff {
        IpAddr::V4(std::net::Ipv4Addr::new(
            bytes[12], bytes[13], bytes[14], bytes[15],
        ))
    } else {
        IpAddr::V6(std::net::Ipv6Addr::from(bytes))
    }
}
