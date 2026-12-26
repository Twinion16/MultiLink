//! Deterministic simulation report types and scenario checks.

use serde::{Deserialize, Serialize};

/// One scenario assertion result.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Check {
    /// Stable check identifier (for example `SIM-001-throughput`).
    pub id: String,
    /// Whether the assertion passed.
    pub passed: bool,
    /// Human-readable detail with observed values.
    pub detail: String,
}

/// Health transition recorded during a run.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HealthTransition {
    /// Path identifier.
    pub path_id: u8,
    /// Previous health state name.
    pub from: String,
    /// New health state name.
    pub to: String,
    /// Virtual time of the transition.
    pub at_us: u64,
    /// Why the transition happened (`heartbeat_miss`, `heartbeat_success`).
    pub cause: String,
}

/// Latency summary in microseconds.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct LatencyReport {
    /// Number of samples.
    pub samples: u64,
    /// Median.
    pub p50_us: u64,
    /// 95th percentile.
    pub p95_us: u64,
    /// Maximum.
    pub max_us: u64,
}

/// Per-path simulation report.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PathReport {
    /// Path identifier.
    pub path_id: u8,
    /// Configured scheduler capacity (inner payload bits/s).
    pub capacity_bps: u64,
    /// Path MTU used by the simulated link.
    pub mtu: u16,
    /// Backup policy flag.
    pub backup: bool,
    /// Scheduler-dispatched packets across the whole run (all sessions).
    pub scheduled_packets: u64,
    /// Scheduler-dispatched payload bytes across the whole run.
    pub scheduled_bytes: u64,
    /// Data transmissions offered to the path model.
    pub model_data_tx_packets: u64,
    /// Inner payload bytes offered to the path model.
    pub model_data_tx_bytes: u64,
    /// Control transmissions offered to the path model.
    pub model_control_tx_packets: u64,
    /// Packets dropped by outage windows.
    pub dropped_outage: u64,
    /// Packets dropped by random loss.
    pub dropped_loss: u64,
    /// Packets dropped for exceeding path MTU (never fragmented).
    pub dropped_oversize: u64,
    /// Packets delayed to create reordering.
    pub reordered_packets: u64,
    /// Extra duplicate/replay copies injected.
    pub duplicate_copies: u64,
    /// Maximum serialization queue delay observed.
    pub max_queue_delay_us: u64,
    /// Authenticated datagrams received on this path in the current session.
    pub server_received_datagrams: u64,
    /// Authenticated DATA packets received on this path.
    pub server_received_data_packets: u64,
    /// Inner DATA payload bytes received on this path.
    pub server_received_data_bytes: u64,
    /// DATA packets delivered to the application from this path.
    pub delivered_packets: u64,
    /// DATA payload bytes delivered from this path (whole run).
    pub delivered_bytes_total: u64,
    /// DATA payload bytes delivered from this path inside the measurement window.
    pub delivered_bytes_window: u64,
    /// Final scheduler health state name.
    pub health: String,
    /// All health transitions for this path.
    pub health_transitions: Vec<HealthTransition>,
    /// First time the path became Suspect.
    pub first_suspect_at_us: Option<u64>,
    /// First time the path became Dead.
    pub first_dead_at_us: Option<u64>,
    /// Last accepted PONG timestamp.
    pub last_pong_at_us: Option<u64>,
    /// PATH_HELLO control packets sent (initial and re-registrations).
    pub path_hellos_sent: u64,
    /// PATH_ACK controls accepted.
    pub path_acks_received: u64,
}

/// Scheduler counters mirrored for JSON output.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SchedulerReport {
    pub packets_submitted: u64,
    pub bytes_submitted: u64,
    pub packets_sent: u64,
    pub bytes_sent: u64,
    pub copies_sent: u64,
    pub copy_bytes_sent: u64,
    pub redundant_dispatches: u64,
    pub packets_queued: u64,
    pub packets_dequeued: u64,
    pub queue_dropped_packets: u64,
    pub queue_dropped_bytes: u64,
    pub inflight_released_bytes: u64,
    pub queue_peak_packets: usize,
    pub queue_peak_bytes: usize,
    pub final_queue_packets: usize,
    pub final_queue_bytes: usize,
}

/// Reorder buffer counters, configuration and final state.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReorderReport {
    pub timeout_us: u64,
    pub max_packets: usize,
    pub max_bytes: usize,
    pub data_received: u64,
    pub data_delivered: u64,
    pub bytes_delivered: u64,
    pub duplicate_packets: u64,
    pub late_packets: u64,
    pub oversized_dropped: u64,
    pub gaps_skipped: u64,
    pub sequences_skipped: u64,
    pub timeout_skips: u64,
    pub overflow_skips: u64,
    pub controls_recorded: u64,
    pub controls_advanced: u64,
    pub controls_evicted: u64,
    pub peak_buffered_packets: usize,
    pub peak_buffered_bytes: usize,
    pub final_buffered_packets: usize,
    pub final_buffered_bytes: usize,
}

/// Transport session counters.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TransportReport {
    pub sent: usize,
    pub received: usize,
    pub codec_errors: usize,
    pub wrong_session: usize,
    pub wrong_outer_type: usize,
    pub replay_duplicates: usize,
    pub replay_too_old: usize,
    pub sequence_out_of_range: usize,
    pub aead_failures: usize,
    pub type_mismatches: usize,
    pub send_exhausted: usize,
}

/// Handshake and reconnect accounting.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct HandshakeReport {
    /// Successful session establishments including the initial one.
    pub sessions_established: u32,
    /// Failed reconnect handshake attempts while the server was down.
    pub failed_attempts: u32,
    /// Total reconnect attempts.
    pub reconnect_attempts: u32,
    /// Backoff delays scheduled after failed reconnect attempts.
    pub backoff_us: Vec<u64>,
    /// Virtual time of the successful reconnect, if one occurred.
    pub reconnect_success_at_us: Option<u64>,
    /// Current session id.
    pub session_id: u64,
}

/// Complete deterministic report for one simulated scenario run.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SimReport {
    /// Always `true`: these numbers are simulated, not internet measurements.
    pub simulated: bool,
    /// Label equivalent to `simulated: true`.
    pub label: String,
    /// Scenario id (`SIM-001` ... `SIM-012`).
    pub scenario: String,
    /// Scenario title.
    pub title: String,
    /// RNG seed used for the run.
    pub seed: u64,
    /// Virtual run duration.
    pub duration_us: u64,
    /// Start of the throughput measurement window.
    pub measurement_start_us: u64,
    /// End of the throughput measurement window (exclusive).
    pub measurement_end_us: u64,
    /// Inner MTU derived from active path MTUs and configured limit.
    pub effective_inner_mtu: u16,
    /// Configured default inner MTU (1400).
    pub configured_inner_mtu: u16,
    /// Per-path reports sorted by path id.
    pub paths: Vec<PathReport>,
    /// Scheduler counters for the current (most recently installed) session;
    /// reset when a reconnect installs a new session scheduler.
    pub scheduler: SchedulerReport,
    /// Reorder buffer counters for the current (most recently installed)
    /// session; reset when a reconnect installs a new session.
    pub reorder: ReorderReport,
    /// Client-side transport counters for the current session.
    pub client_transport: TransportReport,
    /// Server-side transport counters for the current session.
    pub server_transport: TransportReport,
    /// Payload packets generated by the source.
    pub generated_packets: u64,
    /// Payload bytes generated by the source.
    pub generated_bytes: u64,
    /// Payload packets the source dropped because no session existed.
    pub dropped_no_session: u64,
    /// Datagrams arriving while the server was down.
    pub server_down_drops: u64,
    /// Datagrams arriving after server restart but before re-handshake.
    pub server_unknown_session_drops: u64,
    /// Extra scheduler queue drop-oldest events observed.
    pub queue_drop_oldest_events: u64,
    /// Oversized probe packets injected on purpose.
    pub oversize_probes_sent: u64,
    /// Oversized probes dropped without fragmentation.
    pub oversize_probes_dropped: u64,
    /// IP fragmentation events (always zero: oversized packets are dropped).
    pub fragmentation_events: u64,
    /// Packets delayed inside the reorder buffer/genuinely out of order.
    pub delivered_packets: u64,
    /// Payload bytes delivered across the whole run.
    pub delivered_bytes: u64,
    /// Payload packets delivered inside the measurement window.
    pub delivered_packets_window: u64,
    /// Payload bytes delivered inside the measurement window.
    pub delivered_bytes_window: u64,
    /// Sum of configured path capacities in bits per second.
    pub sum_path_capacity_bps: u64,
    /// Simulated aggregate payload throughput in the measurement window.
    pub throughput_bps_window: u64,
    /// Throughput as parts-per-million of the sum of path capacities.
    pub throughput_ratio_ppm: u64,
    /// Added reorder-buffer hold latency (0 for in-order packets).
    pub reorder_hold_latency: LatencyReport,
    /// Protocol header bytes sent on original DATA transmissions.
    pub protocol_overhead_bytes: u64,
    /// Original DATA datagrams sent (each encrypted DATA packet, one per path
    /// transmission).
    pub original_data_datagrams: u64,
    /// DATA payload bytes sent on original DATA transmissions.
    pub protocol_payload_bytes: u64,
    /// MultiLink protocol header overhead ratio in ppm of protocol datagrams.
    pub protocol_overhead_ratio_ppm: u64,
    /// Outer IPv4+UDP+MultiLink overhead ratio in ppm of wire bytes.
    pub wire_overhead_ratio_ppm: u64,
    /// Packet-id regressions/duplicates delivered to the application.
    pub ordering_violations: u64,
    /// Engine invariant violations (scheduler/health/bounds).
    pub invariant_violations: u64,
    /// Controls processed immediately (never delayed by reorder).
    pub controls_processed: u64,
    /// Maximum control processing delay observed (always zero in this engine).
    pub max_control_processing_delay_us: u64,
    /// Total events processed.
    pub events_processed: u64,
    /// Handshake/reconnect report.
    pub handshake: HandshakeReport,
    /// Scenario checks.
    pub checks: Vec<Check>,
    /// Honest caveats/warnings (for example heartbeat/NFR wording gaps).
    pub warnings: Vec<String>,
}

impl SimReport {
    /// True when every scenario check passed.
    pub fn all_checks_passed(&self) -> bool {
        self.checks.iter().all(|check| check.passed)
    }
}
