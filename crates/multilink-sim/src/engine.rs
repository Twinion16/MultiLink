//! Deterministic virtual-clock simulation engine.
//!
//! The engine wires the real `multilink-proto` handshake, transport, replay
//! window, reorder buffer and scheduler to simulated paths. Every event is
//! driven by a virtual microsecond clock and every random choice comes from
//! the seeded [`Rng`]. No wall-clock time, sleep, socket or OS network API is
//! used.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap};

use multilink_proto::handshake::{accept_handshake, start_handshake};
use multilink_proto::{
    Body, Capabilities, DEFAULT_INNER_MTU, DEFAULT_PORT, HealthState, InitPayload, InnerPacket,
    PROTOCOL_VERSION_U16, PathAck, PathAckStatus, PathConfig, PathHello, PathMetricsUpdate,
    PathScheduler, Ping, Pong, ReorderBuffer, ReorderStep, ResponsePayload, ScheduleOutcome,
    TransportError, TransportSession, TransportStats, generate_static_keypair,
};

use crate::config::{SimConfig, SourceConfig};
use crate::error::SimError;
use crate::model::{
    IPV4_TUNNEL_OVERHEAD, IPV4_UDP_OVERHEAD, OutageWindow, PROTOCOL_OVERHEAD, PacketKind,
    PathDropReason, PathEnqueueResult, PathModel,
};
use crate::report::{
    HandshakeReport, HealthTransition, LatencyReport, PathReport, ReorderReport, SchedulerReport,
    SimReport, TransportReport,
};
use crate::rng::Rng;

const FIRST_SESSION_ID: u64 = 0x1000;
const SIM_PSK_BYTE: u8 = 0x5A;
const SIM_CLIENT_LABEL: &str = "sim-client";
const SIM_SERVER_LABEL: &str = "sim-server";
const SIM_PATH_LABEL_PREFIX: &str = "sim-path-";
const DEFAULT_CLIENT_IPV4: [u8; 4] = [10, 77, 0, 1];
const DEFAULT_SERVER_IPV4: [u8; 4] = [10, 77, 0, 2];

/// One pending heartbeat on a path. At most one PING is outstanding per path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PendingPing {
    ping_id: u64,
    sent_at_us: u64,
}

/// Per-path record keeping that is not already held by the scheduler, model or
/// reorder buffer.
#[derive(Debug, Clone)]
struct PathRuntime {
    health: HealthState,
    first_suspect_at_us: Option<u64>,
    first_dead_at_us: Option<u64>,
    last_pong_at_us: Option<u64>,
    path_hellos_sent: u64,
    path_acks_received: u64,
    validated: bool,
    pending_proof: Option<([u8; 8], u64, Option<u64>)>,
    pending_ping: Option<PendingPing>,
    /// Client datagrams offered on this path in the current session. `PING`
    /// reports this counter (including the PING itself) to the server.
    tx_path_seq: u64,
    /// Authenticated client datagrams received on this path in this session.
    server_rx_datagrams: u64,
    server_rx_data_packets: u64,
    server_rx_data_bytes: u64,
    /// Last PONG delivery-rate baseline `(rx_bytes, at_us)` in this session.
    pong_rate_sample: Option<(u64, u64)>,
    /// Last PONG cumulative per-path loss sample `(path_seq, rx_lost)` so the
    /// client can derive interval loss rather than lifetime loss.
    pong_loss_sample: Option<(u64, u64)>,
    delivered_packets: u64,
    delivered_bytes_total: u64,
    delivered_bytes_window: u64,
    health_transitions: Vec<HealthTransition>,
}

impl PathRuntime {
    fn new() -> Self {
        Self {
            health: HealthState::Ready,
            first_suspect_at_us: None,
            first_dead_at_us: None,
            last_pong_at_us: None,
            path_hellos_sent: 0,
            path_acks_received: 0,
            validated: false,
            pending_proof: None,
            pending_ping: None,
            tx_path_seq: 0,
            server_rx_datagrams: 0,
            server_rx_data_packets: 0,
            server_rx_data_bytes: 0,
            pong_rate_sample: None,
            pong_loss_sample: None,
            delivered_packets: 0,
            delivered_bytes_total: 0,
            delivered_bytes_window: 0,
            health_transitions: Vec::new(),
        }
    }

    fn reset_for_session(&mut self) {
        self.validated = false;
        self.pending_proof = None;
        self.pending_ping = None;
        self.tx_path_seq = 0;
        self.server_rx_datagrams = 0;
        self.server_rx_data_packets = 0;
        self.server_rx_data_bytes = 0;
        self.pong_rate_sample = None;
        self.pong_loss_sample = None;
    }
}

/// Event payloads processed by the engine.
enum EventKind {
    Source,
    Heartbeat,
    SetupDeadline {
        generation: u32,
    },
    RetryHello {
        path_id: u8,
        generation: u32,
        delay_us: u64,
    },
    ServerDownStart,
    ReconnectAttempt,
    ReorderTimer {
        deadline_us: u64,
    },
    DeliverToServer {
        path_id: u8,
        datagram: Vec<u8>,
        inner_len: usize,
        /// Payload bytes to release from scheduler in-flight accounting if this
        /// transmission is the scheduled original (`0` for controls and copies).
        inflight_bytes: u64,
        copy: bool,
        generation: u32,
    },
    DeliverToClient {
        path_id: u8,
        datagram: Vec<u8>,
        inner_len: usize,
        generation: u32,
    },
    OversizeProbe {
        path_id: u8,
        payload_len: usize,
    },
}

struct Scheduled {
    at_us: u64,
    order: u64,
    kind: EventKind,
}

impl PartialEq for Scheduled {
    fn eq(&self, other: &Self) -> bool {
        self.at_us == other.at_us && self.order == other.order
    }
}

impl Eq for Scheduled {}

impl PartialOrd for Scheduled {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Scheduled {
    fn cmp(&self, other: &Self) -> Ordering {
        // Reverse so `BinaryHeap` (a max-heap) pops the earliest `(time, order)`.
        (other.at_us, other.order).cmp(&(self.at_us, self.order))
    }
}

struct Engine {
    cfg: SimConfig,
    rng: Rng,
    // A retry must not consume random draws from the simulated link model.
    challenge_rng: Rng,
    initial_seed: u64,
    now_us: u64,
    events: BinaryHeap<Scheduled>,
    next_order: u64,

    effective_inner_mtu: u16,
    source_payload_len: usize,

    paths: BTreeMap<u8, PathModel>,
    runtime: BTreeMap<u8, PathRuntime>,
    scheduler: PathScheduler,
    reorder: ReorderBuffer,
    reorder_timer_deadline: Option<u64>,

    initiator_config: multilink_proto::InitiatorConfig,
    responder_config: multilink_proto::ResponderConfig,
    client_transport: Option<TransportSession>,
    server_transport: Option<TransportSession>,
    generation: u32,
    current_session_id: u64,
    session_active: bool,

    next_packet_id: u32,
    next_ping_id: u64,
    events_processed: u64,

    generated_packets: u64,
    generated_bytes: u64,
    dropped_no_session: u64,
    server_down_drops: u64,
    server_unknown_session_drops: u64,
    queue_drop_oldest_events: u64,
    oversize_probes_sent: u64,
    oversize_probes_dropped: u64,

    delivered_packets: u64,
    delivered_bytes: u64,
    delivered_packets_window: u64,
    delivered_bytes_window: u64,
    last_delivered_packet_id: Option<u32>,
    ordering_violations: u64,
    invariant_violations: u64,
    controls_processed: u64,
    max_control_processing_delay_us: u64,

    protocol_overhead_bytes: u64,
    protocol_payload_bytes: u64,
    original_data_datagrams: u64,
    prior_scheduled: BTreeMap<u8, (u64, u64)>,
    reorder_hold_samples: Vec<u64>,
    seq_path: BTreeMap<u64, u8>,
    seq_received_at: BTreeMap<u64, u64>,

    sessions_established: u32,
    reconnect_attempts: u32,
    failed_reconnect_attempts: u32,
    backoff_us: Vec<u64>,
    reconnect_success_at_us: Option<u64>,
    reconnecting: bool,
    current_backoff_us: u64,
}

/// Run one deterministic simulation.
///
/// The returned report is labelled `simulated = true` and contains only
/// integer virtual-clock measurements. Two calls with the same configuration
/// and seed produce identical reports.
pub fn simulate(cfg: &SimConfig, seed: u64) -> Result<SimReport, SimError> {
    let (effective_inner_mtu, source_payload_len) = validate_config(cfg)?;

    let client_keys = generate_static_keypair()?;
    let server_keys = generate_static_keypair()?;
    let psk = multilink_proto::Psk::from_bytes([SIM_PSK_BYTE; 32]);
    let initiator_config =
        multilink_proto::InitiatorConfig::new(&client_keys, server_keys.public, psk.clone());
    let responder_config =
        multilink_proto::ResponderConfig::new(&server_keys, vec![client_keys.public], psk);

    let scheduler = PathScheduler::new(cfg.scheduler.clone())?;
    let reorder = ReorderBuffer::new(cfg.reorder)?;

    let mut paths = BTreeMap::new();
    let mut runtime = BTreeMap::new();
    for spec in &cfg.paths {
        paths.insert(spec.id, PathModel::new(spec.clone()));
        runtime.insert(spec.id, PathRuntime::new());
    }

    let mut engine = Engine {
        cfg: cfg.clone(),
        rng: Rng::new(seed),
        challenge_rng: Rng::new(seed ^ u64::from_be_bytes(*b"validate")),
        initial_seed: seed,
        now_us: 0,
        events: BinaryHeap::new(),
        next_order: 0,
        effective_inner_mtu,
        source_payload_len,
        paths,
        runtime,
        scheduler,
        reorder,
        reorder_timer_deadline: None,
        initiator_config,
        responder_config,
        client_transport: None,
        server_transport: None,
        generation: 0,
        current_session_id: 0,
        session_active: false,
        next_packet_id: 0,
        next_ping_id: 1,
        events_processed: 0,
        generated_packets: 0,
        generated_bytes: 0,
        dropped_no_session: 0,
        server_down_drops: 0,
        server_unknown_session_drops: 0,
        queue_drop_oldest_events: 0,
        oversize_probes_sent: 0,
        oversize_probes_dropped: 0,
        delivered_packets: 0,
        delivered_bytes: 0,
        delivered_packets_window: 0,
        delivered_bytes_window: 0,
        last_delivered_packet_id: None,
        ordering_violations: 0,
        invariant_violations: 0,
        controls_processed: 0,
        max_control_processing_delay_us: 0,
        protocol_overhead_bytes: 0,
        protocol_payload_bytes: 0,
        original_data_datagrams: 0,
        prior_scheduled: BTreeMap::new(),
        reorder_hold_samples: Vec::new(),
        seq_path: BTreeMap::new(),
        seq_received_at: BTreeMap::new(),
        sessions_established: 0,
        reconnect_attempts: 0,
        failed_reconnect_attempts: 0,
        backoff_us: Vec::new(),
        reconnect_success_at_us: None,
        reconnecting: false,
        current_backoff_us: cfg.reconnect_initial_backoff_us.max(1),
    };

    engine.connect_initial(0)?;

    if cfg.heartbeats {
        engine.push_event(cfg.heartbeat_interval_us, EventKind::Heartbeat);
    }
    if let Some(source) = &cfg.source {
        engine.push_event(source.start_us, EventKind::Source);
    }
    for window in &cfg.server_down_windows {
        engine.push_event(window.start_us, EventKind::ServerDownStart);
    }
    if let Some(at_us) = cfg.oversize_probe_at_us
        && let (Some(path_id), Some(payload_len)) = (
            cfg.oversize_probe_path_id,
            Some(cfg.oversize_probe_payload_len),
        )
    {
        engine.push_event(
            at_us,
            EventKind::OversizeProbe {
                path_id,
                payload_len,
            },
        );
    }

    while let Some(event) = engine.events.pop() {
        if event.at_us > cfg.duration_us {
            break;
        }
        engine.now_us = event.at_us;
        engine.events_processed = engine.events_processed.saturating_add(1);
        engine.handle_event(event.kind)?;
        engine.after_event(event.at_us)?;
    }

    engine.now_us = cfg.duration_us;
    engine.scheduler.tick(cfg.duration_us);
    engine.sync_all_health("final_refresh", cfg.duration_us)?;
    engine.build_report()
}

fn validate_config(cfg: &SimConfig) -> Result<(u16, usize), SimError> {
    if cfg.duration_us == 0 {
        return Err(SimError("simulation duration must be non-zero".to_owned()));
    }
    if cfg.measurement_end_us <= cfg.measurement_start_us
        || cfg.measurement_end_us > cfg.duration_us
    {
        return Err(SimError(
            "measurement window must be non-empty and inside the run duration".to_owned(),
        ));
    }
    if cfg.paths.is_empty() {
        return Err(SimError("at least one path is required".to_owned()));
    }
    if cfg.paths.len() > multilink_proto::MAX_PATHS {
        return Err(SimError("too many paths (maximum 8)".to_owned()));
    }
    let mut seen = BTreeMap::new();
    for spec in &cfg.paths {
        if usize::from(spec.id) >= multilink_proto::MAX_PATHS {
            return Err(SimError(format!("invalid path id {}", spec.id)));
        }
        if seen.insert(spec.id, ()).is_some() {
            return Err(SimError(format!("duplicate path id {}", spec.id)));
        }
        if spec.capacity_bps == 0 {
            return Err(SimError(format!(
                "path {} capacity must be non-zero",
                spec.id
            )));
        }
        if spec.mtu <= IPV4_TUNNEL_OVERHEAD as u16 {
            return Err(SimError(format!(
                "path {} MTU {} is too small",
                spec.id, spec.mtu
            )));
        }
        for window in &spec.outages {
            if window.start_us >= window.end_us || window.end_us > cfg.duration_us {
                return Err(SimError(format!(
                    "path {} has an invalid outage window",
                    spec.id
                )));
            }
        }
    }
    let mut effective = DEFAULT_INNER_MTU as usize;
    for spec in &cfg.paths {
        effective = effective.min(spec.effective_inner_mtu());
    }
    if effective == 0 || effective > u16::MAX as usize {
        return Err(SimError("effective inner MTU is invalid".to_owned()));
    }
    let effective_u16 = effective as u16;

    let source_payload_len = match &cfg.source {
        Some(source) => {
            if source.start_us >= source.end_us || source.end_us > cfg.duration_us {
                return Err(SimError("invalid source start/end window".to_owned()));
            }
            if source.offered_bps == 0 {
                return Err(SimError("source offered rate must be non-zero".to_owned()));
            }
            let len = if source.payload_len == 0 {
                effective
            } else {
                source.payload_len
            };
            if len < 4 {
                return Err(SimError(
                    "source payload must be at least 4 bytes for the simulated packet id"
                        .to_owned(),
                ));
            }
            if len + PROTOCOL_OVERHEAD > multilink_proto::MAX_UDP_DATAGRAM {
                return Err(SimError(
                    "source payload exceeds the transport limit".to_owned(),
                ));
            }
            len
        }
        None => effective,
    };

    if cfg.heartbeats && cfg.heartbeat_interval_us == 0 {
        return Err(SimError("heartbeat interval must be non-zero".to_owned()));
    }
    if cfg.reconnect_enabled
        && (cfg.reconnect_initial_backoff_us == 0
            || cfg.reconnect_max_backoff_us < cfg.reconnect_initial_backoff_us)
    {
        return Err(SimError(
            "invalid reconnect backoff configuration".to_owned(),
        ));
    }

    let mut previous_end = 0u64;
    for (index, window) in cfg.server_down_windows.iter().enumerate() {
        if window.start_us >= window.end_us
            || window.end_us > cfg.duration_us
            || window.start_us == 0
            || (index > 0 && window.start_us < previous_end)
        {
            return Err(SimError(
                "invalid or overlapping server-down window".to_owned(),
            ));
        }
        previous_end = window.end_us;
    }

    if let Some(at_us) = cfg.oversize_probe_at_us {
        if at_us > cfg.duration_us {
            return Err(SimError("oversize probe time is beyond the run".to_owned()));
        }
        let Some(path_id) = cfg.oversize_probe_path_id else {
            return Err(SimError("oversize probe needs a target path id".to_owned()));
        };
        let Some(spec) = cfg.paths.iter().find(|spec| spec.id == path_id) else {
            return Err(SimError(
                "oversize probe targets an unknown path".to_owned(),
            ));
        };
        let payload_len = cfg.oversize_probe_payload_len;
        if payload_len == 0 || payload_len + PROTOCOL_OVERHEAD > multilink_proto::MAX_UDP_DATAGRAM {
            return Err(SimError("invalid oversize probe payload length".to_owned()));
        }
        if payload_len + PROTOCOL_OVERHEAD + IPV4_UDP_OVERHEAD <= usize::from(spec.mtu) {
            return Err(SimError(
                "oversize probe would fit the target path MTU".to_owned(),
            ));
        }
    }

    // Validate scheduler and reorder configuration up front.
    cfg.scheduler.validate()?;
    cfg.reorder.validate()?;

    Ok((effective_u16, source_payload_len))
}

fn ipv4_mapped(ip: [u8; 4]) -> [u8; 16] {
    let mut out = [0u8; 16];
    out[10] = 0xff;
    out[11] = 0xff;
    out[12..16].copy_from_slice(&ip);
    out
}

fn transport_report(stats: &TransportStats) -> TransportReport {
    TransportReport {
        sent: stats.sent,
        received: stats.received,
        codec_errors: stats.codec_errors,
        wrong_session: stats.wrong_session,
        wrong_outer_type: stats.wrong_outer_type,
        replay_duplicates: stats.replay_duplicates,
        replay_too_old: stats.replay_too_old,
        sequence_out_of_range: stats.sequence_out_of_range,
        aead_failures: stats.aead_failures,
        type_mismatches: stats.type_mismatches,
        send_exhausted: stats.send_exhausted,
    }
}

impl Engine {
    fn push_event(&mut self, at_us: u64, kind: EventKind) {
        if at_us > self.cfg.duration_us {
            return;
        }
        let order = self.next_order;
        self.next_order = self.next_order.saturating_add(1);
        self.events.push(Scheduled { at_us, order, kind });
    }

    fn connect_initial(&mut self, now: u64) -> Result<(), SimError> {
        let session_id = FIRST_SESSION_ID;
        let (client, server) = self
            .perform_handshake(now, session_id)?
            .ok_or_else(|| SimError("initial simulated handshake failed".to_owned()))?;
        self.install_session(client, server, now, session_id, false)
    }

    fn perform_handshake(
        &mut self,
        now: u64,
        session_id: u64,
    ) -> Result<Option<(TransportSession, TransportSession)>, SimError> {
        let mut nonce = [0u8; 16];
        nonce[0] = SIM_PSK_BYTE;
        nonce[8..16].copy_from_slice(&session_id.to_be_bytes());
        let init_payload = InitPayload {
            timestamp_us: now,
            client_nonce: nonce,
            proto_version: PROTOCOL_VERSION_U16,
            capabilities: Capabilities::V1_CLIENT,
            client_label: SIM_CLIENT_LABEL.to_owned(),
        };
        let (hello, initiator) = start_handshake(&self.initiator_config, &init_payload)?;
        let responder = accept_handshake(&self.responder_config, &hello.frame, now)?;
        let (response, server_established) = responder.respond(ResponsePayload {
            session_id,
            server_time_us: now,
            accepted_mtu: DEFAULT_INNER_MTU,
            server_capabilities: Capabilities(Capabilities::V1_CLIENT.bits() | Capabilities::IPV6),
            server_label: SIM_SERVER_LABEL.to_owned(),
        })?;
        let client_established = initiator.finish(&response.frame, now)?;
        Ok(Some((
            TransportSession::from_established(client_established),
            TransportSession::from_established(server_established),
        )))
    }

    fn install_session(
        &mut self,
        client: TransportSession,
        server: TransportSession,
        now: u64,
        session_id: u64,
        is_reconnect: bool,
    ) -> Result<(), SimError> {
        // The scheduler is replaced on reconnect (fresh session state), so
        // carry its per-path dispatch totals forward to keep path scheduled
        // counters run-wide like the other per-path transmission totals.
        if self.scheduler.path_count() > 0 {
            for snapshot in self.scheduler.snapshots(now) {
                let entry = self
                    .prior_scheduled
                    .entry(snapshot.path_id)
                    .or_insert((0, 0));
                entry.0 = entry.0.saturating_add(snapshot.scheduled_packets);
                entry.1 = entry.1.saturating_add(snapshot.scheduled_bytes);
            }
        }
        self.scheduler = PathScheduler::new(self.cfg.scheduler.clone())?;
        self.reorder = ReorderBuffer::new(self.cfg.reorder)?;
        self.reorder_timer_deadline = None;
        self.seq_path.clear();
        self.seq_received_at.clear();

        let ids: Vec<u8> = self.runtime.keys().copied().collect();
        for path_id in &ids {
            if let Some(runtime) = self.runtime.get_mut(path_id) {
                let old = runtime.health;
                runtime.reset_for_session();
                runtime.health = HealthState::Ready;
                if old != HealthState::Ready {
                    runtime.health_transitions.push(HealthTransition {
                        path_id: *path_id,
                        from: old.as_str().to_owned(),
                        to: HealthState::Ready.as_str().to_owned(),
                        at_us: now,
                        cause: "reconnect".to_owned(),
                    });
                }
            }
        }

        self.client_transport = Some(client);
        self.server_transport = Some(server);
        self.current_session_id = session_id;
        self.session_active = true;
        let budget = self.cfg.heartbeat_interval_us.max(1).saturating_mul(3);
        self.push_event(
            now.saturating_add(budget),
            EventKind::SetupDeadline {
                generation: self.generation,
            },
        );
        self.sessions_established = self.sessions_established.saturating_add(1);
        if is_reconnect {
            self.reconnecting = false;
            self.reconnect_success_at_us = Some(now);
            self.current_backoff_us = self.cfg.reconnect_initial_backoff_us.max(1);
        }

        for path_id in ids {
            self.send_path_hello(path_id, now)?;
            self.retry_hello(path_id, now, 250_000);
        }
        Ok(())
    }

    fn is_server_down(&self, now_us: u64) -> bool {
        self.cfg
            .server_down_windows
            .iter()
            .any(|window: &OutageWindow| window.contains(now_us))
    }

    fn handle_event(&mut self, kind: EventKind) -> Result<(), SimError> {
        match kind {
            EventKind::Source => self.handle_source(self.now_us),
            EventKind::SetupDeadline { generation } => {
                if generation == self.generation && self.session_active {
                    for id in self.runtime.keys().copied().collect::<Vec<_>>() {
                        if self.scheduler.health(id).is_none() {
                            // An unvalidated link is unusable, even though
                            // there is no scheduler entry to miss a PONG.
                            self.mark_health(id, HealthState::Dead, "setup_timeout", self.now_us)?;
                        }
                    }
                }
                Ok(())
            }
            EventKind::RetryHello {
                path_id,
                generation,
                delay_us,
            } => {
                if self.session_active
                    && generation == self.generation
                    && self.scheduler.health(path_id).is_none()
                {
                    self.send_path_hello(path_id, self.now_us)?;
                    self.retry_hello(path_id, self.now_us, (delay_us * 2).min(4_000_000));
                }
                Ok(())
            }
            EventKind::Heartbeat => self.handle_heartbeat(self.now_us),
            EventKind::ServerDownStart => {
                if self.is_server_down(self.now_us) {
                    self.server_transport = None;
                }
                Ok(())
            }
            EventKind::ReconnectAttempt => self.handle_reconnect_attempt(self.now_us),
            EventKind::ReorderTimer { deadline_us } => {
                self.handle_reorder_timer(deadline_us, self.now_us)
            }
            EventKind::DeliverToServer {
                path_id,
                datagram,
                inner_len,
                inflight_bytes,
                copy,
                generation,
            } => self.handle_server_arrival(
                path_id,
                datagram,
                inner_len,
                inflight_bytes,
                copy,
                generation,
                self.now_us,
            ),
            EventKind::DeliverToClient {
                path_id,
                datagram,
                inner_len,
                generation,
            } => {
                let _ = inner_len;
                self.handle_client_arrival(path_id, datagram, generation, self.now_us)
            }
            EventKind::OversizeProbe {
                path_id,
                payload_len,
            } => self.handle_oversize_probe(path_id, payload_len, self.now_us),
        }
    }

    fn after_event(&mut self, now_us: u64) -> Result<(), SimError> {
        self.scheduler.tick(now_us);
        self.sync_all_health("refresh", now_us)?;
        self.update_reorder_timer();
        self.pump(now_us)?;
        self.maybe_start_reconnect(now_us)?;
        Ok(())
    }

    fn sync_all_health(&mut self, cause: &str, now_us: u64) -> Result<(), SimError> {
        let ids: Vec<u8> = self.runtime.keys().copied().collect();
        for path_id in ids {
            self.sync_path_health(path_id, cause, now_us)?;
        }
        Ok(())
    }

    fn sync_path_health(&mut self, path_id: u8, cause: &str, now_us: u64) -> Result<(), SimError> {
        let Some(new_health) = self.scheduler.health(path_id) else {
            return Ok(());
        };
        self.mark_health(path_id, new_health, cause, now_us)
    }

    fn mark_health(
        &mut self,
        path_id: u8,
        new_health: HealthState,
        cause: &str,
        now_us: u64,
    ) -> Result<(), SimError> {
        let Some(runtime) = self.runtime.get_mut(&path_id) else {
            return Ok(());
        };
        if runtime.health == new_health {
            return Ok(());
        }
        let old_health = runtime.health;
        runtime.health = new_health;
        runtime.health_transitions.push(HealthTransition {
            path_id,
            from: old_health.as_str().to_owned(),
            to: new_health.as_str().to_owned(),
            at_us: now_us,
            cause: cause.to_owned(),
        });
        if new_health == HealthState::Suspect && runtime.first_suspect_at_us.is_none() {
            runtime.first_suspect_at_us = Some(now_us);
        }
        if new_health == HealthState::Dead && runtime.first_dead_at_us.is_none() {
            runtime.first_dead_at_us = Some(now_us);
        }
        let recovered = new_health == HealthState::Ready
            && matches!(old_health, HealthState::Suspect | HealthState::Dead);
        if recovered {
            self.send_path_hello(path_id, now_us)?;
        }
        Ok(())
    }

    fn maybe_start_reconnect(&mut self, now_us: u64) -> Result<(), SimError> {
        if !self.cfg.reconnect_enabled
            || self.reconnecting
            || !self.session_active
            || self.runtime.is_empty()
        {
            return Ok(());
        }
        if self
            .runtime
            .values()
            .all(|runtime| runtime.health == HealthState::Dead)
        {
            self.reconnecting = true;
            self.current_backoff_us = self.cfg.reconnect_initial_backoff_us.max(1);
            self.push_event(now_us, EventKind::ReconnectAttempt);
        }
        Ok(())
    }

    fn handle_reconnect_attempt(&mut self, now_us: u64) -> Result<(), SimError> {
        if !self.reconnecting {
            return Ok(());
        }
        self.reconnect_attempts = self.reconnect_attempts.saturating_add(1);
        if self.is_server_down(now_us) {
            self.reconnect_failed(now_us);
            return Ok(());
        }
        let next_generation = self.generation.saturating_add(1);
        let session_id = FIRST_SESSION_ID.saturating_add(u64::from(next_generation));
        match self.perform_handshake(now_us, session_id)? {
            Some((client, server)) => {
                self.generation = next_generation;
                self.install_session(client, server, now_us, session_id, true)?;
            }
            None => self.reconnect_failed(now_us),
        }
        Ok(())
    }

    fn reconnect_failed(&mut self, now_us: u64) {
        self.failed_reconnect_attempts = self.failed_reconnect_attempts.saturating_add(1);
        let delay = self
            .current_backoff_us
            .max(1)
            .min(self.cfg.reconnect_max_backoff_us.max(1));
        self.backoff_us.push(delay);
        self.current_backoff_us = delay
            .saturating_mul(2)
            .min(self.cfg.reconnect_max_backoff_us.max(1))
            .max(1);
        self.push_event(now_us.saturating_add(delay), EventKind::ReconnectAttempt);
    }

    fn handle_heartbeat(&mut self, now_us: u64) -> Result<(), SimError> {
        if self.session_active {
            let ids: Vec<u8> = self.runtime.keys().copied().collect();
            for path_id in ids {
                if self.scheduler.health(path_id).is_none() {
                    continue;
                }
                let has_pending = self
                    .runtime
                    .get(&path_id)
                    .is_some_and(|runtime| runtime.pending_ping.is_some());
                if has_pending {
                    if let Some(runtime) = self.runtime.get_mut(&path_id) {
                        runtime.pending_ping = None;
                    }
                    self.scheduler.record_heartbeat_miss(path_id, now_us)?;
                    self.sync_path_health(path_id, "heartbeat_miss", now_us)?;
                }
                self.send_ping(path_id, now_us)?;
            }
        }
        if self.cfg.heartbeats {
            let next = now_us.saturating_add(self.cfg.heartbeat_interval_us);
            self.push_event(next, EventKind::Heartbeat);
        }
        Ok(())
    }

    fn handle_source(&mut self, now_us: u64) -> Result<(), SimError> {
        let Some(source) = self.cfg.source.clone() else {
            return Ok(());
        };
        if now_us < source.start_us || now_us >= source.end_us {
            return Ok(());
        }
        let len = self.source_payload_len;
        let mut payload = vec![0u8; len];
        let packet_id = self.next_packet_id;
        payload[..4].copy_from_slice(&packet_id.to_be_bytes());
        self.rng.fill_bytes(&mut payload[4..]);
        self.next_packet_id = self.next_packet_id.wrapping_add(1);
        self.generated_packets = self.generated_packets.saturating_add(1);
        self.generated_bytes = self.generated_bytes.saturating_add(len as u64);

        if self.session_active {
            let result = self.scheduler.submit(payload, now_us);
            self.apply_schedule_result(result, now_us)?;
        } else {
            self.dropped_no_session = self.dropped_no_session.saturating_add(1);
        }

        let next = now_us.saturating_add(self.source_interval_us(&source));
        if next < source.end_us {
            self.push_event(next, EventKind::Source);
        }
        Ok(())
    }

    fn source_interval_us(&self, source: &SourceConfig) -> u64 {
        let numerator = (self.source_payload_len as u128) * 8 * 1_000_000;
        let interval = numerator.div_ceil(u128::from(source.offered_bps));
        u64::try_from(interval).unwrap_or(u64::MAX).max(1)
    }

    fn send_ping(&mut self, path_id: u8, now_us: u64) -> Result<(), SimError> {
        let Some(runtime) = self.runtime.get(&path_id) else {
            return Ok(());
        };
        let path_seq = runtime.tx_path_seq.saturating_add(1);
        let ping_id = self.next_ping_id;
        self.next_ping_id = self.next_ping_id.saturating_add(1);
        let queue_delay_us = self
            .paths
            .get(&path_id)
            .map(|model| model.last_queue_delay_us())
            .unwrap_or(0)
            .min(u64::from(u32::MAX)) as u32;
        let body = Body::Ping(Ping {
            ping_id,
            send_time_us: now_us,
            path_seq,
            rx_bytes: 0,
            rx_packets: 0,
            rx_lost: 0,
            queue_delay_us,
        });
        self.client_send_body(path_id, body, now_us, PacketKind::Control)?;
        if let Some(runtime) = self.runtime.get_mut(&path_id) {
            runtime.pending_ping = Some(PendingPing {
                ping_id,
                sent_at_us: now_us,
            });
        }
        Ok(())
    }

    fn retry_hello(&mut self, path_id: u8, now_us: u64, delay_us: u64) {
        self.push_event(
            now_us.saturating_add(delay_us),
            EventKind::RetryHello {
                path_id,
                generation: self.generation,
                delay_us,
            },
        );
    }

    fn register_validated(&mut self, path_id: u8, now_us: u64) -> Result<(), SimError> {
        let spec = &self
            .paths
            .get(&path_id)
            .ok_or_else(|| SimError("unknown validation path".into()))?
            .spec;
        let config = if spec.backup {
            PathConfig::backup(path_id, spec.capacity_bps, spec.rtt_us)
        } else {
            PathConfig::new(path_id, spec.capacity_bps, spec.rtt_us)
        };
        self.scheduler.register_path(config, now_us)?;
        Ok(())
    }

    // The virtual link ID stands for one source address. Use a seeded token
    // for repeatability; only the live engine generates cryptographic tokens.
    fn check_proof(&mut self, id: u8, body: Body, now: u64) -> Result<bool, SimError> {
        let Some(runtime) = self.runtime.get_mut(&id) else {
            return Ok(false);
        };
        match body {
            Body::PathHello(_) if runtime.validated => Ok(true),
            Body::PathHello(_) => {
                if runtime
                    .pending_proof
                    .is_none_or(|(_, since, _)| now.saturating_sub(since) >= 5_000_000)
                {
                    let mut token = [0; 8];
                    self.challenge_rng.fill_bytes(&mut token);
                    runtime.pending_proof = Some((token, now, None));
                }
                let Some((token, _, last)) = &mut runtime.pending_proof else {
                    return Ok(false);
                };
                if last.is_none_or(|at| now.saturating_sub(at) >= 250_000) {
                    *last = Some(now);
                    let proof = multilink_proto::PathChallenge { token: *token };
                    self.send_server_control(id, Body::PathChallenge(proof), now)?;
                }
                Ok(false)
            }
            Body::PathResponse(reply)
                if runtime.pending_proof.is_some_and(|(token, since, _)| {
                    reply.token == token && now.saturating_sub(since) < 5_000_000
                }) =>
            {
                runtime.pending_proof = None;
                runtime.validated = true;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    fn send_path_hello(&mut self, path_id: u8, now_us: u64) -> Result<(), SimError> {
        if !self.runtime.contains_key(&path_id) {
            return Ok(());
        }
        if let Some(runtime) = self.runtime.get_mut(&path_id) {
            runtime.path_hellos_sent = runtime.path_hellos_sent.saturating_add(1);
        }
        let body = Body::PathHello(PathHello {
            path_id,
            if_index: u32::from(path_id),
            local_ip: ipv4_mapped(DEFAULT_CLIENT_IPV4),
            mtu: self.effective_inner_mtu,
            label: format!("{SIM_PATH_LABEL_PREFIX}{path_id}"),
        });
        self.client_send_body(path_id, body, now_us, PacketKind::Control)
    }

    fn client_send_body(
        &mut self,
        path_id: u8,
        body: Body,
        now_us: u64,
        kind: PacketKind,
    ) -> Result<(), SimError> {
        let measured = matches!(body, Body::Ping(_) | Body::Pong(_));
        let inner_len = body.encode_payload()?.len();
        let packet = InnerPacket::new(path_id, now_us, body);
        let Some(transport) = self.client_transport.as_mut() else {
            return Ok(());
        };
        let datagram = transport.send(&packet)?;
        if measured && let Some(runtime) = self.runtime.get_mut(&path_id) {
            runtime.tx_path_seq = runtime.tx_path_seq.saturating_add(1);
        }
        let enqueue = {
            let (paths, rng) = (&mut self.paths, &mut self.rng);
            let Some(model) = paths.get_mut(&path_id) else {
                return Err(SimError(format!("unknown path id {path_id}")));
            };
            model.enqueue(now_us, datagram.len(), inner_len, kind, rng)
        };
        if let PathEnqueueResult::Scheduled(arrivals) = enqueue {
            for arrival in arrivals {
                self.push_event(
                    arrival.at_us,
                    EventKind::DeliverToServer {
                        path_id,
                        datagram: datagram.clone(),
                        inner_len,
                        inflight_bytes: 0,
                        copy: arrival.copy,
                        generation: self.generation,
                    },
                );
            }
        }
        Ok(())
    }

    fn send_server_control(
        &mut self,
        path_id: u8,
        body: Body,
        now_us: u64,
    ) -> Result<(), SimError> {
        let inner_len = body.encode_payload()?.len();
        let packet = InnerPacket::new(path_id, now_us, body);
        let Some(transport) = self.server_transport.as_mut() else {
            return Ok(());
        };
        let datagram = transport.send(&packet)?;
        let enqueue = {
            let (paths, rng) = (&mut self.paths, &mut self.rng);
            let Some(model) = paths.get_mut(&path_id) else {
                return Err(SimError(format!("unknown path id {path_id}")));
            };
            model.enqueue(now_us, datagram.len(), inner_len, PacketKind::Control, rng)
        };
        if let PathEnqueueResult::Scheduled(arrivals) = enqueue {
            for arrival in arrivals {
                self.push_event(
                    arrival.at_us,
                    EventKind::DeliverToClient {
                        path_id,
                        datagram: datagram.clone(),
                        inner_len,
                        generation: self.generation,
                    },
                );
            }
        }
        Ok(())
    }

    fn dispatch_data(
        &mut self,
        path_id: u8,
        payload: Vec<u8>,
        now_us: u64,
    ) -> Result<(), SimError> {
        let payload_len = payload.len();
        let packet = InnerPacket::new(path_id, now_us, Body::Data(payload));
        let Some(transport) = self.client_transport.as_mut() else {
            self.invariant_violations = self.invariant_violations.saturating_add(1);
            return Ok(());
        };
        let datagram = transport.send(&packet)?;
        if let Some(runtime) = self.runtime.get_mut(&path_id) {
            runtime.tx_path_seq = runtime.tx_path_seq.saturating_add(1);
        }
        if datagram.len() != payload_len + PROTOCOL_OVERHEAD {
            self.invariant_violations = self.invariant_violations.saturating_add(1);
        }
        self.protocol_overhead_bytes = self
            .protocol_overhead_bytes
            .saturating_add(datagram.len().saturating_sub(payload_len) as u64);
        self.protocol_payload_bytes = self
            .protocol_payload_bytes
            .saturating_add(payload_len as u64);
        self.original_data_datagrams = self.original_data_datagrams.saturating_add(1);

        let enqueue = {
            let (paths, rng) = (&mut self.paths, &mut self.rng);
            let Some(model) = paths.get_mut(&path_id) else {
                return Err(SimError(format!("unknown path id {path_id}")));
            };
            model.enqueue(now_us, datagram.len(), payload_len, PacketKind::Data, rng)
        };
        match enqueue {
            PathEnqueueResult::Scheduled(arrivals) => {
                for arrival in arrivals {
                    self.push_event(
                        arrival.at_us,
                        EventKind::DeliverToServer {
                            path_id,
                            datagram: datagram.clone(),
                            inner_len: payload_len,
                            inflight_bytes: if arrival.copy { 0 } else { payload_len as u64 },
                            copy: arrival.copy,
                            generation: self.generation,
                        },
                    );
                }
            }
            PathEnqueueResult::Dropped(_) => {
                self.scheduler
                    .release_in_flight(path_id, payload_len as u64)?;
            }
        }
        Ok(())
    }

    fn apply_schedule_result(
        &mut self,
        result: multilink_proto::ScheduleResult,
        now_us: u64,
    ) -> Result<(), SimError> {
        if result.dropped_oldest {
            self.queue_drop_oldest_events = self.queue_drop_oldest_events.saturating_add(1);
        }
        if let ScheduleOutcome::Sent { packet, path_ids } = result.outcome {
            for path_id in path_ids {
                self.dispatch_data(path_id, packet.clone(), now_us)?;
            }
        }
        Ok(())
    }

    fn pump(&mut self, now_us: u64) -> Result<(), SimError> {
        loop {
            let results = self.scheduler.poll(now_us);
            if results.is_empty() {
                break;
            }
            for result in results {
                self.apply_schedule_result(result, now_us)?;
            }
        }
        Ok(())
    }

    fn handle_oversize_probe(
        &mut self,
        path_id: u8,
        payload_len: usize,
        now_us: u64,
    ) -> Result<(), SimError> {
        let Some(transport) = self.client_transport.as_mut() else {
            return Ok(());
        };
        let payload = vec![0xA5u8; payload_len];
        let packet = InnerPacket::new(path_id, now_us, Body::Data(payload));
        let datagram = transport.send(&packet)?;
        if let Some(runtime) = self.runtime.get_mut(&path_id) {
            runtime.tx_path_seq = runtime.tx_path_seq.saturating_add(1);
        }
        self.oversize_probes_sent = self.oversize_probes_sent.saturating_add(1);
        let enqueue = {
            let (paths, rng) = (&mut self.paths, &mut self.rng);
            let Some(model) = paths.get_mut(&path_id) else {
                return Err(SimError(format!("unknown path id {path_id}")));
            };
            model.enqueue(now_us, datagram.len(), payload_len, PacketKind::Probe, rng)
        };
        match enqueue {
            PathEnqueueResult::Dropped(PathDropReason::Oversize) => {
                self.oversize_probes_dropped = self.oversize_probes_dropped.saturating_add(1);
            }
            PathEnqueueResult::Dropped(_) => {}
            PathEnqueueResult::Scheduled(_) => {
                self.invariant_violations = self.invariant_violations.saturating_add(1);
            }
        }
        Ok(())
    }

    fn release_inflight_checked(&mut self, path_id: u8, bytes: u64) -> Result<(), SimError> {
        if bytes > 0 {
            self.scheduler.release_in_flight(path_id, bytes)?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_server_arrival(
        &mut self,
        path_id: u8,
        datagram: Vec<u8>,
        inner_len: usize,
        inflight_bytes: u64,
        _copy: bool,
        generation: u32,
        now_us: u64,
    ) -> Result<(), SimError> {
        if generation != self.generation {
            self.server_unknown_session_drops = self.server_unknown_session_drops.saturating_add(1);
            return Ok(());
        }
        if self.is_server_down(now_us) {
            self.server_down_drops = self.server_down_drops.saturating_add(1);
            self.release_inflight_checked(path_id, inflight_bytes)?;
            return Ok(());
        }
        if self.server_transport.is_none() {
            self.server_unknown_session_drops = self.server_unknown_session_drops.saturating_add(1);
            self.release_inflight_checked(path_id, inflight_bytes)?;
            return Ok(());
        }
        let received = self
            .server_transport
            .as_mut()
            .expect("server transport checked above")
            .receive(&datagram);
        let opened = match received {
            Ok(opened) => opened,
            Err(TransportError::ReplayDuplicate(_)) => return Ok(()),
            Err(_) => {
                self.server_unknown_session_drops =
                    self.server_unknown_session_drops.saturating_add(1);
                self.release_inflight_checked(path_id, inflight_bytes)?;
                return Ok(());
            }
        };
        let opened_path = opened.packet.path_id;
        if opened_path != path_id {
            self.invariant_violations = self.invariant_violations.saturating_add(1);
        }
        match opened.packet.body {
            Body::Data(data) => {
                let data_len = data.len();
                if data_len != inner_len {
                    self.invariant_violations = self.invariant_violations.saturating_add(1);
                }
                self.release_inflight_checked(opened_path, inflight_bytes)?;
                if let Some(runtime) = self.runtime.get_mut(&opened_path) {
                    runtime.server_rx_datagrams = runtime.server_rx_datagrams.saturating_add(1);
                    runtime.server_rx_data_packets =
                        runtime.server_rx_data_packets.saturating_add(1);
                    runtime.server_rx_data_bytes =
                        runtime.server_rx_data_bytes.saturating_add(data_len as u64);
                }
                self.seq_path.insert(opened.seq, opened_path);
                self.seq_received_at.insert(opened.seq, now_us);
                let steps = self.reorder.push_data(opened.seq, data, now_us);
                self.handle_reorder_steps(steps, now_us)?;
            }
            other_body => {
                let steps = self.reorder.note_control(opened.seq, now_us);
                self.handle_reorder_steps(steps, now_us)?;
                if matches!(other_body, Body::Ping(_) | Body::Pong(_))
                    && let Some(runtime) = self.runtime.get_mut(&opened_path)
                {
                    runtime.server_rx_datagrams = runtime.server_rx_datagrams.saturating_add(1);
                }
                self.controls_processed = self.controls_processed.saturating_add(1);
                match other_body {
                    Body::Ping(ping) => {
                        let Some(runtime) = self.runtime.get(&opened_path) else {
                            return Ok(());
                        };
                        let pong = Pong {
                            ping_id: ping.ping_id,
                            echo_time_us: ping.send_time_us,
                            recv_time_us: now_us,
                            send_time_us: now_us,
                            path_seq: ping.path_seq,
                            rx_bytes: runtime.server_rx_data_bytes,
                            rx_packets: runtime.server_rx_data_packets,
                            rx_lost: ping.path_seq.saturating_sub(runtime.server_rx_datagrams),
                            queue_delay_us: ping.queue_delay_us,
                        };
                        self.send_server_control(opened_path, Body::Pong(pong), now_us)?;
                    }
                    Body::PathHello(_) | Body::PathResponse(_) => {
                        if self.check_proof(opened_path, other_body, now_us)? {
                            let ack = PathAck {
                                path_id: opened_path,
                                status: PathAckStatus::Accepted,
                                observed_ip: ipv4_mapped(DEFAULT_SERVER_IPV4),
                                observed_port: DEFAULT_PORT.saturating_add(u16::from(opened_path)),
                                server_mtu: DEFAULT_INNER_MTU,
                                server_time_us: now_us,
                            };
                            self.send_server_control(opened_path, Body::PathAck(ack), now_us)?;
                        }
                    }
                    Body::PathChallenge(_)
                    | Body::PathAck(_)
                    | Body::Pong(_)
                    | Body::PathClose
                    | Body::SessionClose(_)
                    | Body::Error(_) => {
                        self.invariant_violations = self.invariant_violations.saturating_add(1);
                    }
                    Body::Data(_) => unreachable!("handled in the data arm"),
                }
            }
        }
        Ok(())
    }

    fn handle_client_arrival(
        &mut self,
        path_id: u8,
        datagram: Vec<u8>,
        generation: u32,
        now_us: u64,
    ) -> Result<(), SimError> {
        if generation != self.generation {
            return Ok(());
        }
        let received = match self.client_transport.as_mut() {
            Some(transport) => transport.receive(&datagram),
            None => return Ok(()),
        };
        match received {
            Ok(opened) => match opened.packet.body {
                Body::Pong(pong) => {
                    self.controls_processed = self.controls_processed.saturating_add(1);
                    self.handle_pong(path_id, pong, now_us)?;
                }
                Body::PathChallenge(challenge) => {
                    self.controls_processed = self.controls_processed.saturating_add(1);
                    let body = Body::PathResponse(multilink_proto::PathResponse {
                        token: challenge.token,
                    });
                    self.client_send_body(path_id, body, now_us, PacketKind::Control)?;
                }
                Body::PathAck(ack) => {
                    self.controls_processed = self.controls_processed.saturating_add(1);
                    if ack.path_id == path_id
                        && ack.status == PathAckStatus::Accepted
                        && self.runtime.get(&path_id).is_some_and(|r| r.validated)
                    {
                        if self.scheduler.health(path_id).is_none() {
                            self.register_validated(path_id, now_us)?;
                            if self.cfg.heartbeats {
                                self.send_ping(path_id, now_us)?;
                            }
                        }
                        if let Some(runtime) = self.runtime.get_mut(&path_id) {
                            runtime.path_acks_received =
                                runtime.path_acks_received.saturating_add(1);
                        }
                    } else {
                        self.invariant_violations = self.invariant_violations.saturating_add(1);
                    }
                }
                _ => {
                    self.invariant_violations = self.invariant_violations.saturating_add(1);
                }
            },
            Err(TransportError::ReplayDuplicate(_)) => {}
            Err(_) => {}
        }
        Ok(())
    }

    fn handle_pong(&mut self, path_id: u8, pong: Pong, now_us: u64) -> Result<(), SimError> {
        let Some(runtime) = self.runtime.get_mut(&path_id) else {
            return Ok(());
        };
        let Some(pending) = runtime.pending_ping else {
            return Ok(());
        };
        if pending.ping_id != pong.ping_id {
            return Ok(());
        }
        runtime.pending_ping = None;
        runtime.last_pong_at_us = Some(now_us);
        let rtt_us = now_us.saturating_sub(pending.sent_at_us);
        // Derive interval loss from the cumulative path_seq/rx_lost counters
        // in PONG. Lifetime loss would permanently mark a path degraded after
        // an outage even once it is healthy again; interval loss recovers as
        // soon as new heartbeats succeed without loss.
        let loss_ppm = match runtime.pong_loss_sample {
            Some((previous_seq, previous_lost))
                if pong.path_seq >= previous_seq && pong.rx_lost >= previous_lost =>
            {
                let interval_sent = pong.path_seq - previous_seq;
                let interval_lost = pong.rx_lost - previous_lost;
                if interval_sent == 0 {
                    0
                } else {
                    ((u128::from(interval_lost) * 1_000_000) / u128::from(interval_sent))
                        .min(1_000_000) as u32
                }
            }
            _ => {
                // First PONG of the session (or a counter reset): use the
                // cumulative figures echoed by the server.
                if pong.path_seq == 0 {
                    0
                } else {
                    ((u128::from(pong.rx_lost) * 1_000_000) / u128::from(pong.path_seq))
                        .min(1_000_000) as u32
                }
            }
        };
        runtime.pong_loss_sample = Some((pong.path_seq, pong.rx_lost));
        // Only report a delivery-rate sample when the server received new DATA
        // bytes since the previous PONG. A zero delta can mean the path was
        // idle or down, not that its capacity is zero; feeding 0 bps would
        // collapse pacing to the minimum rate and starve the path after
        // recovery.
        let delivery_rate_bps = match runtime.pong_rate_sample {
            Some((previous_bytes, previous_at_us))
                if now_us > previous_at_us && pong.rx_bytes > previous_bytes =>
            {
                let delta_bytes = pong.rx_bytes - previous_bytes;
                let delta_us = now_us - previous_at_us;
                Some(
                    ((u128::from(delta_bytes) * 8 * 1_000_000) / u128::from(delta_us))
                        .min(u128::from(u64::MAX)) as u64,
                )
            }
            _ => None,
        };
        runtime.pong_rate_sample = Some((pong.rx_bytes, now_us));

        let update = PathMetricsUpdate {
            path_id,
            rtt_us: Some(rtt_us),
            loss_ppm: Some(loss_ppm),
            queue_delay_us: Some(u64::from(pong.queue_delay_us)),
            delivery_rate_bps,
        };
        self.scheduler.apply_metrics(update, now_us)?;
        self.sync_path_health(path_id, "metrics", now_us)?;
        self.scheduler.record_heartbeat_success(path_id, now_us)?;
        self.sync_path_health(path_id, "heartbeat_success", now_us)?;
        Ok(())
    }

    fn update_reorder_timer(&mut self) {
        match self.reorder.gap_deadline_us() {
            Some(deadline_us) => {
                if self.reorder_timer_deadline != Some(deadline_us) {
                    self.reorder_timer_deadline = Some(deadline_us);
                    self.push_event(deadline_us, EventKind::ReorderTimer { deadline_us });
                }
            }
            None => {
                self.reorder_timer_deadline = None;
            }
        }
    }

    fn handle_reorder_timer(&mut self, deadline_us: u64, now_us: u64) -> Result<(), SimError> {
        if self.reorder.gap_deadline_us() == Some(deadline_us) {
            let steps = self.reorder.poll(now_us);
            self.handle_reorder_steps(steps, now_us)?;
        }
        self.update_reorder_timer();
        Ok(())
    }

    fn handle_reorder_steps(
        &mut self,
        steps: Vec<ReorderStep>,
        now_us: u64,
    ) -> Result<(), SimError> {
        for step in steps {
            match step {
                ReorderStep::Delivered(delivered) => {
                    let len = delivered.data.len() as u64;
                    let in_window = now_us >= self.cfg.measurement_start_us
                        && now_us < self.cfg.measurement_end_us;
                    self.delivered_packets = self.delivered_packets.saturating_add(1);
                    self.delivered_bytes = self.delivered_bytes.saturating_add(len);
                    if in_window {
                        self.delivered_packets_window =
                            self.delivered_packets_window.saturating_add(1);
                        self.delivered_bytes_window =
                            self.delivered_bytes_window.saturating_add(len);
                    }
                    if delivered.data.len() >= 4 {
                        let packet_id = u32::from_be_bytes([
                            delivered.data[0],
                            delivered.data[1],
                            delivered.data[2],
                            delivered.data[3],
                        ]);
                        if self
                            .last_delivered_packet_id
                            .is_some_and(|last| packet_id <= last)
                        {
                            self.ordering_violations = self.ordering_violations.saturating_add(1);
                        }
                        self.last_delivered_packet_id = Some(
                            self.last_delivered_packet_id
                                .map_or(packet_id, |last| last.max(packet_id)),
                        );
                    } else {
                        self.invariant_violations = self.invariant_violations.saturating_add(1);
                    }
                    let path_id = self.seq_path.remove(&delivered.seq);
                    if let Some(received_at_us) = self.seq_received_at.remove(&delivered.seq)
                        && now_us >= received_at_us
                    {
                        self.reorder_hold_samples
                            .push(now_us.saturating_sub(received_at_us));
                    }
                    if let Some(path_id) = path_id {
                        if let Some(runtime) = self.runtime.get_mut(&path_id) {
                            runtime.delivered_packets = runtime.delivered_packets.saturating_add(1);
                            runtime.delivered_bytes_total =
                                runtime.delivered_bytes_total.saturating_add(len);
                            if in_window {
                                runtime.delivered_bytes_window =
                                    runtime.delivered_bytes_window.saturating_add(len);
                            }
                        } else {
                            self.invariant_violations = self.invariant_violations.saturating_add(1);
                        }
                    } else {
                        self.invariant_violations = self.invariant_violations.saturating_add(1);
                    }
                }
                ReorderStep::Buffered { .. } | ReorderStep::Duplicate { .. } => {}
                ReorderStep::Late { seq } => {
                    self.seq_path.remove(&seq);
                    self.seq_received_at.remove(&seq);
                }
                ReorderStep::DroppedOversized { seq, .. } => {
                    self.seq_path.remove(&seq);
                    self.seq_received_at.remove(&seq);
                }
                ReorderStep::GapSkipped { to_seq, .. } => {
                    self.seq_path = self.seq_path.split_off(&to_seq);
                    self.seq_received_at = self.seq_received_at.split_off(&to_seq);
                }
            }
        }
        self.update_reorder_timer();
        Ok(())
    }

    fn build_report(&mut self) -> Result<SimReport, SimError> {
        let snapshots: BTreeMap<u8, multilink_proto::PathSnapshot> = self
            .scheduler
            .snapshots(self.now_us)
            .into_iter()
            .map(|snapshot| (snapshot.path_id, snapshot))
            .collect();

        let mut path_reports = Vec::with_capacity(self.paths.len());
        for (path_id, model) in &self.paths {
            let Some(runtime) = self.runtime.get(path_id) else {
                return Err(SimError(format!(
                    "missing runtime state for path {path_id}"
                )));
            };
            let snapshot = snapshots.get(path_id);
            let stats = model.stats();
            let prior = self.prior_scheduled.get(path_id).copied().unwrap_or((0, 0));
            path_reports.push(PathReport {
                path_id: *path_id,
                capacity_bps: model.spec.capacity_bps,
                mtu: model.spec.mtu,
                backup: model.spec.backup,
                scheduled_packets: prior
                    .0
                    .saturating_add(snapshot.map_or(0, |path| path.scheduled_packets)),
                scheduled_bytes: prior
                    .1
                    .saturating_add(snapshot.map_or(0, |path| path.scheduled_bytes)),
                model_data_tx_packets: stats.data_tx_packets,
                model_data_tx_bytes: stats.data_tx_bytes,
                model_control_tx_packets: stats.control_tx_packets,
                dropped_outage: stats.dropped_outage,
                dropped_loss: stats.dropped_loss,
                dropped_oversize: stats.dropped_oversize,
                reordered_packets: stats.reordered_packets,
                duplicate_copies: stats.duplicate_copies,
                max_queue_delay_us: stats.max_queue_delay_us,
                server_received_datagrams: runtime.server_rx_datagrams,
                server_received_data_packets: runtime.server_rx_data_packets,
                server_received_data_bytes: runtime.server_rx_data_bytes,
                delivered_packets: runtime.delivered_packets,
                delivered_bytes_total: runtime.delivered_bytes_total,
                delivered_bytes_window: runtime.delivered_bytes_window,
                health: runtime.health.as_str().to_owned(),
                health_transitions: runtime.health_transitions.clone(),
                first_suspect_at_us: runtime.first_suspect_at_us,
                first_dead_at_us: runtime.first_dead_at_us,
                last_pong_at_us: runtime.last_pong_at_us,
                path_hellos_sent: runtime.path_hellos_sent,
                path_acks_received: runtime.path_acks_received,
            });
        }

        let scheduler_stats = self.scheduler.stats();
        let scheduler = SchedulerReport {
            packets_submitted: scheduler_stats.packets_submitted,
            bytes_submitted: scheduler_stats.bytes_submitted,
            packets_sent: scheduler_stats.packets_sent,
            bytes_sent: scheduler_stats.bytes_sent,
            copies_sent: scheduler_stats.copies_sent,
            copy_bytes_sent: scheduler_stats.copy_bytes_sent,
            redundant_dispatches: scheduler_stats.redundant_dispatches,
            packets_queued: scheduler_stats.packets_queued,
            packets_dequeued: scheduler_stats.packets_dequeued,
            queue_dropped_packets: scheduler_stats.queue_dropped_packets,
            queue_dropped_bytes: scheduler_stats.queue_dropped_bytes,
            inflight_released_bytes: scheduler_stats.inflight_released_bytes,
            queue_peak_packets: scheduler_stats.queue_peak_packets,
            queue_peak_bytes: scheduler_stats.queue_peak_bytes,
            final_queue_packets: self.scheduler.queue_len(),
            final_queue_bytes: self.scheduler.queue_bytes(),
        };

        let reorder_stats = self.reorder.stats();
        let reorder = ReorderReport {
            timeout_us: self.cfg.reorder.timeout_us,
            max_packets: self.cfg.reorder.max_packets,
            max_bytes: self.cfg.reorder.max_bytes,
            data_received: reorder_stats.data_received,
            data_delivered: reorder_stats.data_delivered,
            bytes_delivered: reorder_stats.bytes_delivered,
            duplicate_packets: reorder_stats.duplicate_packets,
            late_packets: reorder_stats.late_packets,
            oversized_dropped: reorder_stats.oversized_dropped,
            gaps_skipped: reorder_stats.gaps_skipped,
            sequences_skipped: reorder_stats.sequences_skipped,
            timeout_skips: reorder_stats.timeout_skips,
            overflow_skips: reorder_stats.overflow_skips,
            controls_recorded: reorder_stats.controls_recorded,
            controls_advanced: reorder_stats.controls_advanced,
            controls_evicted: reorder_stats.controls_evicted,
            peak_buffered_packets: reorder_stats.peak_buffered_packets,
            peak_buffered_bytes: reorder_stats.peak_buffered_bytes,
            final_buffered_packets: self.reorder.buffered_packets(),
            final_buffered_bytes: self.reorder.buffered_bytes(),
        };

        let client_transport = self
            .client_transport
            .as_ref()
            .map(|transport| transport_report(transport.stats()))
            .unwrap_or_default();
        let server_transport = self
            .server_transport
            .as_ref()
            .map(|transport| transport_report(transport.stats()))
            .unwrap_or_default();

        let sum_path_capacity_bps = self
            .cfg
            .paths
            .iter()
            .fold(0u64, |acc, spec| acc.saturating_add(spec.capacity_bps));
        let window_us = self
            .cfg
            .measurement_end_us
            .saturating_sub(self.cfg.measurement_start_us)
            .max(1);
        let throughput_bps_window = ((u128::from(self.delivered_bytes_window) * 8 * 1_000_000)
            / u128::from(window_us))
        .min(u128::from(u64::MAX)) as u64;
        let throughput_ratio_ppm = if sum_path_capacity_bps == 0 {
            0
        } else {
            ((u128::from(throughput_bps_window) * 1_000_000) / u128::from(sum_path_capacity_bps))
                .min(u128::from(u64::MAX)) as u64
        };

        let protocol_total = self
            .protocol_overhead_bytes
            .saturating_add(self.protocol_payload_bytes);
        let protocol_overhead_ratio_ppm = if protocol_total == 0 {
            0
        } else {
            ((u128::from(self.protocol_overhead_bytes) * 1_000_000) / u128::from(protocol_total))
                .min(u128::from(u64::MAX)) as u64
        };
        let wire_ip_udp_overhead = self
            .original_data_datagrams
            .saturating_mul(IPV4_UDP_OVERHEAD as u64);
        let wire_overhead_bytes = self
            .protocol_overhead_bytes
            .saturating_add(wire_ip_udp_overhead);
        let wire_total = self
            .protocol_payload_bytes
            .saturating_add(wire_overhead_bytes);
        let wire_overhead_ratio_ppm = if wire_total == 0 {
            0
        } else {
            ((u128::from(wire_overhead_bytes) * 1_000_000) / u128::from(wire_total))
                .min(u128::from(u64::MAX)) as u64
        };

        let reorder_hold_latency = latency_report(&mut self.reorder_hold_samples);

        Ok(SimReport {
            simulated: true,
            label: "simulated".to_owned(),
            scenario: self.cfg.scenario.clone(),
            title: self.cfg.title.clone(),
            seed: self.initial_seed,
            duration_us: self.cfg.duration_us,
            measurement_start_us: self.cfg.measurement_start_us,
            measurement_end_us: self.cfg.measurement_end_us,
            effective_inner_mtu: self.effective_inner_mtu,
            configured_inner_mtu: DEFAULT_INNER_MTU,
            paths: path_reports,
            scheduler,
            reorder,
            client_transport,
            server_transport,
            generated_packets: self.generated_packets,
            generated_bytes: self.generated_bytes,
            dropped_no_session: self.dropped_no_session,
            server_down_drops: self.server_down_drops,
            server_unknown_session_drops: self.server_unknown_session_drops,
            queue_drop_oldest_events: self.queue_drop_oldest_events,
            oversize_probes_sent: self.oversize_probes_sent,
            oversize_probes_dropped: self.oversize_probes_dropped,
            fragmentation_events: 0,
            delivered_packets: self.delivered_packets,
            delivered_bytes: self.delivered_bytes,
            delivered_packets_window: self.delivered_packets_window,
            delivered_bytes_window: self.delivered_bytes_window,
            sum_path_capacity_bps,
            throughput_bps_window,
            throughput_ratio_ppm,
            reorder_hold_latency,
            protocol_overhead_bytes: self.protocol_overhead_bytes,
            original_data_datagrams: self.original_data_datagrams,
            protocol_payload_bytes: self.protocol_payload_bytes,
            protocol_overhead_ratio_ppm,
            wire_overhead_ratio_ppm,
            ordering_violations: self.ordering_violations,
            invariant_violations: self.invariant_violations,
            controls_processed: self.controls_processed,
            max_control_processing_delay_us: self.max_control_processing_delay_us,
            events_processed: self.events_processed,
            handshake: HandshakeReport {
                sessions_established: self.sessions_established,
                failed_attempts: self.failed_reconnect_attempts,
                reconnect_attempts: self.reconnect_attempts,
                backoff_us: self.backoff_us.clone(),
                reconnect_success_at_us: self.reconnect_success_at_us,
                session_id: self.current_session_id,
            },
            checks: Vec::new(),
            warnings: Vec::new(),
        })
    }
}

fn latency_report(samples: &mut [u64]) -> LatencyReport {
    if samples.is_empty() {
        return LatencyReport::default();
    }
    samples.sort_unstable();
    LatencyReport {
        samples: samples.len() as u64,
        p50_us: nearest_rank(samples, 50),
        p95_us: nearest_rank(samples, 95),
        max_us: *samples.last().unwrap_or(&0),
    }
}

fn nearest_rank(sorted: &[u64], percentile: usize) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let count = sorted.len();
    let rank = (percentile.saturating_mul(count)).div_ceil(100).max(1);
    sorted[(rank - 1).min(count - 1)]
}
