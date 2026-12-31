//! Deterministic WDRR scheduler with pacing, in-flight caps and health feedback.
//!
//! The scheduler is transport-agnostic: it selects one path (or several paths
//! for redundant policy) for a packet, maintains per-path token buckets and
//! in-flight byte accounting, and queues packets when no path can accept them.
//! All state changes are driven by caller-supplied monotonic timestamps in
//! microseconds; there is no wall-clock access or OS networking here.
//!
//! Weighted Deficit Round Robin (WDRR) weights use the estimated path speed
//! clamped to `[min_rate_bps, capacity_bps]`, scaled by health (Degraded paths
//! get half weight and half pacing rate) and by policy (`throughput` squares
//! the normalized weight to favour higher-capacity paths). Each path's token
//! bucket is sized to one BDP (at least two MSS), and its in-flight cap is
//! `max(2 * mss, 2 * BDP)` as required by the architecture.
//!
//! Health feedback:
//! - two missed heartbeats -> [`HealthState::Suspect`] (removed from scheduling)
//! - three missed heartbeats -> [`HealthState::Dead`]
//! - two consecutive heartbeat successes -> recovered to [`HealthState::Ready`]
//! - loss above 20% or queue delay above `min_rtt + 100 ms` sustained for 2 s
//!   -> [`HealthState::Degraded`] (reduced weight/rate, still scheduled)
//!
//! Paths configured as backup are only used while no primary path is
//! schedulable (Ready or Degraded).

use std::collections::{BTreeMap, VecDeque};
use std::fmt;

use crate::error::SchedulerError;
use crate::{DEFAULT_INNER_MTU, MAX_PATHS};

/// Sustained loss threshold (20% in parts per million) for degradation.
pub const DEGRADED_LOSS_THRESHOLD_PPM: u32 = 200_000;
/// Queueing delay over `min_rtt` that contributes to degradation (100 ms).
pub const DEGRADED_QUEUE_DELAY_US: u64 = 100_000;
/// How long loss/queue-delay must persist before marking a path Degraded.
pub const DEGRADED_HOLD_US: u64 = 2_000_000;
/// Queue delay that marks a path as overloaded, if the path is also given more
/// than it delivers or the queue stays.
pub const OVERLOAD_QUEUE_DELAY_US: u64 = 10_000;
/// Loss that marks a path as overloaded without a measured queue (10%).
pub const OVERLOAD_LOSS_THRESHOLD_PPM: u32 = 100_000;
/// How long after an overload the estimate grows cautiously.
pub const CAUTIOUS_GROWTH_US: u64 = 10_000_000;
/// Default maximum number of queued packets when no path can accept them.
pub const DEFAULT_QUEUE_MAX_PACKETS: usize = 256;
/// Default maximum queued bytes.
pub const DEFAULT_QUEUE_MAX_BYTES: usize = 512 * 1024;
/// Default minimum effective delivery rate (1 kbit/s).
pub const DEFAULT_MIN_RATE_BPS: u64 = 1_000;
/// Default number of copies in redundant policy.
pub const DEFAULT_REDUNDANT_COPIES: u8 = 2;
/// `snow`-independent scaling constant: rates are in bits per second and
/// timestamps in microseconds, so bytes per microsecond-second conversion is
/// `rate_bps * time_us / (8 * 1_000_000)`.
const RATE_TIME_DIVISOR: u128 = 8_000_000;
const FULL_HEALTH_PERMILLE: u64 = 1_000;
const DEGRADED_HEALTH_PERMILLE: u64 = 500;

/// Configured scheduling policy (FR-026 / architecture section 6.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SchedulingPolicy {
    /// Weighted per-packet striping across healthy paths.
    Balanced,
    /// Aggressive striping that favours higher-capacity paths.
    Throughput,
    /// Prefer the lowest-SRTT eligible path.
    Latency,
    /// Prefer the lowest-id healthy primary path, spilling only when it is
    /// unavailable.
    Failover,
    /// Send each packet on up to `redundant_copies` healthy paths.
    Redundant,
}

impl SchedulingPolicy {
    /// Stable lowercase policy name for CLI/JSON output.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Balanced => "balanced",
            Self::Throughput => "throughput",
            Self::Latency => "latency",
            Self::Failover => "failover",
            Self::Redundant => "redundant",
        }
    }

    /// Parse a lowercase policy name (case-sensitive).
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "balanced" => Some(Self::Balanced),
            "throughput" => Some(Self::Throughput),
            "latency" => Some(Self::Latency),
            "failover" => Some(Self::Failover),
            "redundant" => Some(Self::Redundant),
            _ => None,
        }
    }
}

impl fmt::Display for SchedulingPolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Path health state (architecture section 5.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HealthState {
    /// Path is healthy and fully weighted.
    Ready,
    /// Path has sustained high loss or queue delay; still scheduled with
    /// reduced weight and pacing rate.
    Degraded,
    /// Heartbeats were missed; removed from scheduling immediately.
    Suspect,
    /// Heartbeats were missed further; removed and remains probe-only until
    /// recovery.
    Dead,
}

impl HealthState {
    /// Whether the scheduler may select this path.
    pub const fn is_schedulable(self) -> bool {
        matches!(self, Self::Ready | Self::Degraded)
    }

    /// Stable lowercase state name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Degraded => "degraded",
            Self::Suspect => "suspect",
            Self::Dead => "dead",
        }
    }
}

impl fmt::Display for HealthState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Immutable per-path configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathConfig {
    /// Path identifier (`0..=7`).
    pub path_id: u8,
    /// Configured maximum rate in bits per second (`> 0`).
    pub capacity_bps: u64,
    /// Speed assumed until the path has been measured; at most `capacity_bps`.
    pub initial_rate_bps: u64,
    /// Initial/base minimum RTT estimate in microseconds (`> 0`), used for
    /// BDP, token-bucket sizing and the degradation threshold.
    pub base_rtt_us: u64,
    /// Backup paths are used only when no primary path is schedulable.
    pub backup: bool,
}

impl PathConfig {
    /// Primary path configuration.
    pub const fn new(path_id: u8, capacity_bps: u64, base_rtt_us: u64) -> Self {
        Self {
            path_id,
            capacity_bps,
            initial_rate_bps: capacity_bps,
            base_rtt_us,
            backup: false,
        }
    }

    /// Backup path configuration.
    pub const fn backup(path_id: u8, capacity_bps: u64, base_rtt_us: u64) -> Self {
        Self {
            path_id,
            capacity_bps,
            initial_rate_bps: capacity_bps,
            base_rtt_us,
            backup: true,
        }
    }

    /// Start below the configured capacity and grow with use.
    pub const fn with_initial_rate(mut self, initial_rate_bps: u64) -> Self {
        self.initial_rate_bps = initial_rate_bps;
        self
    }

    /// Override the backup flag.
    pub const fn with_backup(mut self, backup: bool) -> Self {
        self.backup = backup;
        self
    }
}

/// Measured path feedback supplied by the caller (e.g. from PONG handling).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathMetricsUpdate {
    /// Path the metrics belong to.
    pub path_id: u8,
    /// Optional fresh RTT sample in microseconds.
    pub rtt_us: Option<u64>,
    /// Optional loss estimate in parts per million (`0..=1_000_000`).
    pub loss_ppm: Option<u32>,
    /// Optional queueing-delay estimate in microseconds.
    pub queue_delay_us: Option<u64>,
    /// Optional measured delivery rate in bits per second.
    pub delivery_rate_bps: Option<u64>,
}

impl PathMetricsUpdate {
    /// Empty update targeting `path_id`.
    pub const fn new(path_id: u8) -> Self {
        Self {
            path_id,
            rtt_us: None,
            loss_ppm: None,
            queue_delay_us: None,
            delivery_rate_bps: None,
        }
    }
}

/// Scheduler configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchedulerConfig {
    /// Path selection policy.
    pub policy: SchedulingPolicy,
    /// Number of paths used by redundant policy (`2..=8`).
    pub redundant_copies: u8,
    /// Maximum queued packets (drop-oldest on overflow).
    pub queue_max_packets: usize,
    /// Maximum queued payload bytes (drop-oldest on overflow).
    pub queue_max_bytes: usize,
    /// Lower clamp for effective delivery-rate weights.
    pub min_rate_bps: u64,
    /// Inner MSS used for token-bucket/in-flight minimums.
    pub mss_bytes: u32,
}

impl Default for SchedulerConfig {
    fn default() -> Self {
        Self {
            policy: SchedulingPolicy::Balanced,
            redundant_copies: DEFAULT_REDUNDANT_COPIES,
            queue_max_packets: DEFAULT_QUEUE_MAX_PACKETS,
            queue_max_bytes: DEFAULT_QUEUE_MAX_BYTES,
            min_rate_bps: DEFAULT_MIN_RATE_BPS,
            mss_bytes: DEFAULT_INNER_MTU as u32,
        }
    }
}

impl SchedulerConfig {
    /// Configured scheduler configuration defaults with the given policy.
    pub fn with_policy(policy: SchedulingPolicy) -> Self {
        Self {
            policy,
            ..Self::default()
        }
    }

    /// Validate configuration values.
    pub fn validate(&self) -> Result<(), SchedulerError> {
        if self.redundant_copies < 2 || self.redundant_copies as usize > MAX_PATHS {
            return Err(SchedulerError::InvalidRedundantCopies(
                self.redundant_copies,
            ));
        }
        if self.queue_max_packets == 0 {
            return Err(SchedulerError::ZeroQueuePackets);
        }
        if self.queue_max_bytes == 0 {
            return Err(SchedulerError::ZeroQueueBytes);
        }
        if self.mss_bytes == 0 {
            return Err(SchedulerError::ZeroMss);
        }
        if self.min_rate_bps == 0 {
            return Err(SchedulerError::ZeroMinRate);
        }
        Ok(())
    }
}

/// Reason a packet was not immediately dispatched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeferReason {
    /// No schedulable path (all Suspect/Dead, or only backups while a
    /// primary is active).
    NoHealthyPath,
    /// At least one path is active but token buckets or in-flight caps
    /// currently prevent dispatch.
    PacingOrInFlight,
    /// A packet was already waiting in the FIFO queue.
    BehindQueuedPacket,
}

/// Reason a packet was dropped instead of being queued.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DropReason {
    /// The packet alone exceeds `queue_max_bytes` and can never be queued.
    ExceedsQueueBytes,
}

/// Result of a dispatch attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScheduleOutcome {
    /// Packet was assigned to one path, or to several in redundant mode.
    /// `path_ids` is sorted ascending.
    Sent {
        /// Original packet payload.
        packet: Vec<u8>,
        /// Paths selected for transmission (at least one).
        path_ids: Vec<u8>,
    },
    /// Packet was appended to the bounded FIFO queue.
    Queued {
        /// Payload length in bytes.
        len: usize,
        /// Why it could not be sent immediately.
        reason: DeferReason,
    },
    /// Packet was dropped without being queued.
    Dropped {
        /// Payload length in bytes.
        len: usize,
        /// Why it was dropped.
        reason: DropReason,
    },
}

impl ScheduleOutcome {
    /// Payload length associated with this outcome.
    pub fn packet_len(&self) -> usize {
        match self {
            Self::Sent { packet, .. } => packet.len(),
            Self::Queued { len, .. } | Self::Dropped { len, .. } => *len,
        }
    }
}

/// Result returned by [`PathScheduler::submit`] and [`PathScheduler::poll`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleResult {
    /// What happened to the packet for this result.
    pub outcome: ScheduleOutcome,
    /// Queue length after the operation.
    pub queue_packets: usize,
    /// Queue payload bytes after the operation.
    pub queue_bytes: usize,
    /// True if accepting this packet dropped the oldest queued packet.
    pub dropped_oldest: bool,
}

/// Cumulative scheduler counters and queue high-water marks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SchedulerStats {
    /// Application packets offered via `submit`.
    pub packets_submitted: u64,
    /// Application payload bytes offered via `submit`.
    pub bytes_submitted: u64,
    /// Application packets dispatched (once per packet, not per copy).
    pub packets_sent: u64,
    /// Application payload bytes dispatched (not multiplied by copies).
    pub bytes_sent: u64,
    /// Individual path transmissions including redundant copies.
    pub copies_sent: u64,
    /// Payload bytes multiplied by transmissions including redundant copies.
    pub copy_bytes_sent: u64,
    /// Dispatches with more than one path (redundant mode).
    pub redundant_dispatches: u64,
    /// Packets appended to the queue.
    pub packets_queued: u64,
    /// Queued packets dispatched later via `poll`.
    pub packets_dequeued: u64,
    /// Queued (or unqueueable) packets dropped: oldest on overflow or an
    /// incoming packet exceeding the whole byte budget.
    pub queue_dropped_packets: u64,
    /// Bytes of those dropped packets.
    pub queue_dropped_bytes: u64,
    /// Bytes released from in-flight accounting by `release_in_flight`.
    pub inflight_released_bytes: u64,
    /// Highest number of packets simultaneously queued.
    pub queue_peak_packets: usize,
    /// Highest bytes simultaneously queued.
    pub queue_peak_bytes: usize,
}

/// Point-in-time view of one registered path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathSnapshot {
    /// Path identifier.
    pub path_id: u8,
    /// Current health state (degradation timers are evaluated at `now_us`).
    pub health: HealthState,
    /// Backup policy flag.
    pub backup: bool,
    /// Configured capacity in bits per second.
    pub capacity_bps: u64,
    /// Last measured delivery rate clamped to the configured capacity, in bits
    /// per second.
    pub delivery_rate_bps: u64,
    /// Effective rate used for pacing and weights (health-scaled).
    pub effective_rate_bps: u64,
    /// Minimum RTT estimate in microseconds.
    pub min_rtt_us: u64,
    /// Smoothed RTT estimate in microseconds.
    pub srtt_us: u64,
    /// Loss estimate in parts per million.
    pub loss_ppm: u32,
    /// Queue delay estimate in microseconds.
    pub queue_delay_us: u64,
    /// Consecutive or accumulated heartbeat misses since last success.
    pub heartbeat_misses: u32,
    /// Consecutive heartbeat successes since last miss.
    pub heartbeat_successes: u32,
    /// Remaining token-bucket bytes.
    pub tokens_bytes: u64,
    /// Token-bucket capacity in bytes.
    pub token_capacity_bytes: u64,
    /// Bytes currently in flight on this path.
    pub inflight_bytes: u64,
    /// In-flight cap in bytes.
    pub inflight_cap_bytes: u64,
    /// Current WDRR deficit in bytes.
    pub deficit_bytes: u64,
    /// Packets scheduled on this path.
    pub scheduled_packets: u64,
    /// Payload bytes scheduled on this path.
    pub scheduled_bytes: u64,
}

/// Tests whether a measured queue is really in front of this link. If it is,
/// it has to get shorter while the link delivers less than it can (ADR-0058).
#[derive(Debug, Clone, Copy)]
struct DrainCheck {
    first_us: u64,
    lowest_us: u64,
    /// Highest delivery rate since the queue last grew.
    busiest_bps: u64,
    /// How much shorter the queue should be by now.
    expected_us: u64,
}

/// Internal per-path state.
#[derive(Debug, Clone)]
struct PathState {
    config: PathConfig,
    health: HealthState,
    heartbeat_misses: u32,
    heartbeat_successes: u32,
    min_rtt_us: u64,
    srtt_us: u64,
    loss_ppm: u32,
    queue_delay_us: u64,
    delivery_rate_bps: u64,
    /// Speed the path is believed able to carry; drives pacing and weights.
    estimated_rate_bps: u64,
    /// Pacing or the in-flight cap held a packet back since the last update.
    rate_limited: bool,
    last_overload_us: Option<u64>,
    /// The previous metric update showed a queue.
    was_queueing: bool,
    drain_check: Option<DrainCheck>,
    /// Part of the measured queue delay that turned out to be a longer route.
    longer_route_us: u64,
    /// Estimate and last overload from before the current run of misses.
    before_misses: Option<(u64, Option<u64>)>,
    /// `scheduled_bytes` and time at the previous metric update.
    sample_scheduled_bytes: u64,
    sample_at_us: u64,
    degraded_since_us: Option<u64>,
    tokens_bytes: u64,
    /// Refill below one byte, in units of `1 / RATE_TIME_DIVISOR` bytes.
    token_remainder: u128,
    last_token_update_us: u64,
    deficit_bytes: u64,
    inflight_bytes: u64,
    scheduled_packets: u64,
    scheduled_bytes: u64,
}

impl PathState {
    fn new(config: PathConfig, now_us: u64) -> Self {
        Self {
            config,
            health: HealthState::Ready,
            heartbeat_misses: 0,
            heartbeat_successes: 0,
            min_rtt_us: config.base_rtt_us,
            srtt_us: config.base_rtt_us,
            loss_ppm: 0,
            queue_delay_us: 0,
            delivery_rate_bps: config.initial_rate_bps.min(config.capacity_bps),
            estimated_rate_bps: config.initial_rate_bps.min(config.capacity_bps),
            rate_limited: false,
            last_overload_us: None,
            was_queueing: false,
            drain_check: None,
            longer_route_us: 0,
            before_misses: None,
            sample_scheduled_bytes: 0,
            sample_at_us: now_us,
            degraded_since_us: None,
            tokens_bytes: 0,
            token_remainder: 0,
            last_token_update_us: now_us,
            deficit_bytes: 0,
            inflight_bytes: 0,
            scheduled_packets: 0,
            scheduled_bytes: 0,
        }
    }
}

/// Deterministic multipath packet scheduler.
#[derive(Debug, Clone)]
pub struct PathScheduler {
    config: SchedulerConfig,
    paths: BTreeMap<u8, PathState>,
    cursor_path_id: Option<u8>,
    queue: VecDeque<Vec<u8>>,
    queue_bytes: usize,
    stats: SchedulerStats,
}

impl PathScheduler {
    /// Validate `config` and create an empty scheduler.
    pub fn new(config: SchedulerConfig) -> Result<Self, SchedulerError> {
        config.validate()?;
        Ok(Self {
            config,
            paths: BTreeMap::new(),
            cursor_path_id: None,
            queue: VecDeque::new(),
            queue_bytes: 0,
            stats: SchedulerStats::default(),
        })
    }

    /// Active configuration.
    pub const fn config(&self) -> &SchedulerConfig {
        &self.config
    }

    /// Cumulative counters and high-water marks.
    pub const fn stats(&self) -> &SchedulerStats {
        &self.stats
    }

    /// Current queue length in packets.
    pub fn queue_len(&self) -> usize {
        self.queue.len()
    }

    /// Current queue payload size in bytes.
    pub const fn queue_bytes(&self) -> usize {
        self.queue_bytes
    }

    /// Register a path at `now_us`. A path starts Ready with optimistic
    /// metrics (`delivery_rate = capacity`, RTT `base_rtt_us`).
    pub fn register_path(&mut self, config: PathConfig, now_us: u64) -> Result<(), SchedulerError> {
        let id = config.path_id;
        if id as usize >= MAX_PATHS {
            return Err(SchedulerError::InvalidPathId(id));
        }
        if config.capacity_bps == 0 {
            return Err(SchedulerError::ZeroBandwidth(id));
        }
        if config.base_rtt_us == 0 {
            return Err(SchedulerError::ZeroBaseRtt(id));
        }
        if self.paths.contains_key(&id) {
            return Err(SchedulerError::DuplicatePath(id));
        }
        if self.paths.len() >= MAX_PATHS {
            return Err(SchedulerError::TooManyPaths(self.paths.len() + 1));
        }
        let mut path = PathState::new(config, now_us);
        let cfg = self.config.clone();
        path.tokens_bytes = token_capacity_bytes(&cfg, &path);
        self.paths.insert(id, path);
        Ok(())
    }

    /// Remove a registered path. In-flight bytes for the removed path are
    /// discarded with it.
    pub fn remove_path(&mut self, path_id: u8) -> Result<(), SchedulerError> {
        if path_id as usize >= MAX_PATHS {
            return Err(SchedulerError::InvalidPathId(path_id));
        }
        if self.paths.remove(&path_id).is_none() {
            return Err(SchedulerError::UnknownPath(path_id));
        }
        Ok(())
    }

    /// Number of registered paths.
    pub fn path_count(&self) -> usize {
        self.paths.len()
    }

    /// Current health of a registered path without advancing time.
    pub fn health(&self, path_id: u8) -> Option<HealthState> {
        self.paths.get(&path_id).map(|path| path.health)
    }

    /// Release `bytes` from a path's in-flight accounting (e.g. when a
    /// datagram is acknowledged, declared lost by the peer, or its send
    /// attempt completed).
    pub fn release_in_flight(&mut self, path_id: u8, bytes: u64) -> Result<(), SchedulerError> {
        if path_id as usize >= MAX_PATHS {
            return Err(SchedulerError::InvalidPathId(path_id));
        }
        let Some(path) = self.paths.get_mut(&path_id) else {
            return Err(SchedulerError::UnknownPath(path_id));
        };
        let released = bytes.min(path.inflight_bytes);
        path.inflight_bytes -= released;
        self.stats.inflight_released_bytes =
            self.stats.inflight_released_bytes.saturating_add(released);
        Ok(())
    }

    /// Record a missed heartbeat for a path and apply the Suspect/Dead
    /// transitions (2 misses -> Suspect, 3 misses -> Dead).
    pub fn record_heartbeat_miss(
        &mut self,
        path_id: u8,
        now_us: u64,
    ) -> Result<HealthState, SchedulerError> {
        self.refresh_path(path_id, now_us)?;
        let cfg = self.config.clone();
        let path = self
            .paths
            .get_mut(&path_id)
            .ok_or(SchedulerError::UnknownPath(path_id))?;
        path.heartbeat_misses = path.heartbeat_misses.saturating_add(1);
        path.heartbeat_successes = 0;
        // Heartbeats are lost first when a link is flooded, so without this a
        // badly overrated path dies before any delivery rate is measured.
        let loaded = path.rate_limited
            || sent_since_sample_bps(path, now_us) >= u128::from(path.estimated_rate_bps / 4);
        if loaded && path.health.is_schedulable() {
            path.before_misses
                .get_or_insert((path.estimated_rate_bps, path.last_overload_us));
            path.estimated_rate_bps =
                (path.estimated_rate_bps / 2).max(lowest_rate_bps(&cfg, path));
            path.last_overload_us = Some(now_us);
            path.rate_limited = false;
            path.tokens_bytes = path.tokens_bytes.min(token_capacity_bytes(&cfg, path));
        }
        let was = path.health;
        if path.heartbeat_misses >= 3 {
            path.health = HealthState::Dead;
            // Also silent without load: an outage, which says nothing about speed.
            restore_estimate(path);
        } else if path.heartbeat_misses >= 2 && path.health != HealthState::Dead {
            path.health = HealthState::Suspect;
        }
        if path.health != was {
            after_health_change(&cfg, path, now_us);
        }
        Ok(path.health)
    }

    /// Stop scheduling a path whose local socket failed. Heartbeats decide
    /// about recovery, as after missed heartbeats.
    pub fn mark_suspect(&mut self, path_id: u8, now_us: u64) -> Result<(), SchedulerError> {
        let cfg = self.config.clone();
        let path = self
            .paths
            .get_mut(&path_id)
            .ok_or(SchedulerError::UnknownPath(path_id))?;
        if path.health.is_schedulable() {
            path.health = HealthState::Suspect;
            path.heartbeat_misses = path.heartbeat_misses.max(2);
            path.heartbeat_successes = 0;
            after_health_change(&cfg, path, now_us);
        }
        Ok(())
    }

    /// Record a successful heartbeat for a path. Two consecutive successes
    /// recover a Suspect or Dead path to Ready (subject to the degradation
    /// overlay).
    pub fn record_heartbeat_success(
        &mut self,
        path_id: u8,
        now_us: u64,
    ) -> Result<HealthState, SchedulerError> {
        self.refresh_path(path_id, now_us)?;
        let cfg = self.config.clone();
        let path = self
            .paths
            .get_mut(&path_id)
            .ok_or(SchedulerError::UnknownPath(path_id))?;
        if queueing(path) || heavy_loss(path) {
            path.before_misses = None;
        } else {
            restore_estimate(path);
        }
        path.heartbeat_misses = 0;
        path.heartbeat_successes = path.heartbeat_successes.saturating_add(1);
        let was = path.health;
        if matches!(path.health, HealthState::Suspect | HealthState::Dead)
            && path.heartbeat_successes >= 2
        {
            path.health = HealthState::Ready;
        }
        if path.health != was {
            after_health_change(&cfg, path, now_us);
        }
        Ok(path.health)
    }

    /// Apply path metrics feedback and re-evaluate degradation state.
    pub fn apply_metrics(
        &mut self,
        update: PathMetricsUpdate,
        now_us: u64,
    ) -> Result<HealthState, SchedulerError> {
        let id = update.path_id;
        if id as usize >= MAX_PATHS {
            return Err(SchedulerError::InvalidPathId(id));
        }
        self.refresh_path(id, now_us)?;
        let cfg = self.config.clone();
        let only_path = self.is_only_path(id);
        let path = self
            .paths
            .get_mut(&id)
            .ok_or(SchedulerError::UnknownPath(id))?;
        if let Some(rtt_us) = update.rtt_us {
            let sample = rtt_us.max(1);
            path.min_rtt_us = path.min_rtt_us.min(sample);
            let smoothed = ((path.srtt_us as u128 * 7 + sample as u128) / 8) as u64;
            path.srtt_us = smoothed.max(1);
        }
        if let Some(loss_ppm) = update.loss_ppm {
            path.loss_ppm = loss_ppm.min(1_000_000);
        }
        if let Some(queue_delay_us) = update.queue_delay_us {
            path.longer_route_us = if only_path {
                path.longer_route_us.min(queue_delay_us)
            } else {
                0
            };
            path.queue_delay_us = queue_delay_us - path.longer_route_us;
            let delivered_bps = update.delivery_rate_bps.unwrap_or(0);
            check_drain(path, only_path, delivered_bps, now_us);
        } else {
            path.drain_check = None;
        }
        if let Some(delivery_rate_bps) = update.delivery_rate_bps {
            path.delivery_rate_bps = delivery_rate_bps.min(path.config.capacity_bps);
            // A sample that spans missed heartbeats averages over the gap.
            if path.heartbeat_misses == 0 {
                update_rate_estimate(&cfg, path, now_us);
            }
        }
        path.rate_limited = false;
        path.sample_scheduled_bytes = path.scheduled_bytes;
        path.sample_at_us = now_us;
        let before = path.health;
        evaluate_degraded(path, now_us);
        if path.health != before {
            after_health_change(&cfg, path, now_us);
        } else {
            let cap = token_capacity_bytes(&cfg, path);
            path.tokens_bytes = path.tokens_bytes.min(cap);
        }
        Ok(path.health)
    }

    /// Whether no other path would take the traffic of this one without delay.
    /// A backup would not take it from a primary that still answers.
    fn is_only_path(&self, path_id: u8) -> bool {
        let backup = self
            .paths
            .get(&path_id)
            .is_some_and(|path| path.config.backup);
        !self.paths.iter().any(|(&id, path)| {
            id != path_id
                && path.health.is_schedulable()
                && (backup || !path.config.backup)
                && !queueing(path)
                && path.longer_route_us == 0
        })
    }

    /// Advance health/degradation timers and token buckets to `now_us`.
    pub fn tick(&mut self, now_us: u64) {
        self.refresh_all(now_us);
    }

    /// Snapshot one registered path after refreshing timers to `now_us`.
    pub fn path_snapshot(&mut self, path_id: u8, now_us: u64) -> Option<PathSnapshot> {
        if self.refresh_path(path_id, now_us).is_err() {
            return None;
        }
        let cfg = self.config.clone();
        self.paths.get(&path_id).map(|path| snapshot(&cfg, path))
    }

    /// Snapshot all registered paths in ascending path-id order.
    pub fn snapshots(&mut self, now_us: u64) -> Vec<PathSnapshot> {
        self.refresh_all(now_us);
        let cfg = self.config.clone();
        self.paths
            .values()
            .map(|path| snapshot(&cfg, path))
            .collect()
    }

    /// Submit a packet for immediate dispatch or queueing.
    ///
    /// If pending packets are already queued, the new packet joins the queue
    /// to preserve FIFO order; use [`Self::poll`] to drain queued packets.
    /// If the queue overflows, the oldest queued packets are dropped and
    /// counted, and `dropped_oldest` is set on the result.
    pub fn submit(&mut self, packet: Vec<u8>, now_us: u64) -> ScheduleResult {
        self.stats.packets_submitted = self.stats.packets_submitted.saturating_add(1);
        self.stats.bytes_submitted = self
            .stats
            .bytes_submitted
            .saturating_add(packet.len() as u64);
        if self.queue.is_empty() {
            match self.try_dispatch(packet, now_us) {
                DispatchAttempt::Sent { packet, path_ids } => {
                    return self.result(ScheduleOutcome::Sent { packet, path_ids }, false);
                }
                DispatchAttempt::Deferred { packet, reason } => {
                    return self.enqueue(packet, reason);
                }
            }
        }
        self.enqueue(packet, DeferReason::BehindQueuedPacket)
    }

    /// Attempt to dispatch queued packets in FIFO order at `now_us`.
    ///
    /// Draining stops at the first packet that still cannot be dispatched
    /// (or when the queue empties).
    pub fn poll(&mut self, now_us: u64) -> Vec<ScheduleResult> {
        let mut results = Vec::new();
        while let Some(packet) = self.queue.pop_front() {
            let len = packet.len();
            self.queue_bytes -= len;
            match self.try_dispatch(packet, now_us) {
                DispatchAttempt::Sent { packet, path_ids } => {
                    self.stats.packets_dequeued = self.stats.packets_dequeued.saturating_add(1);
                    results.push(self.result(ScheduleOutcome::Sent { packet, path_ids }, false));
                }
                DispatchAttempt::Deferred { packet, .. } => {
                    self.queue_bytes += packet.len();
                    self.queue.push_front(packet);
                    break;
                }
            }
        }
        results
    }

    fn result(&self, outcome: ScheduleOutcome, dropped_oldest: bool) -> ScheduleResult {
        ScheduleResult {
            outcome,
            queue_packets: self.queue.len(),
            queue_bytes: self.queue_bytes,
            dropped_oldest,
        }
    }

    fn enqueue(&mut self, packet: Vec<u8>, reason: DeferReason) -> ScheduleResult {
        let len = packet.len();
        if len > self.config.queue_max_bytes {
            self.stats.queue_dropped_packets = self.stats.queue_dropped_packets.saturating_add(1);
            self.stats.queue_dropped_bytes =
                self.stats.queue_dropped_bytes.saturating_add(len as u64);
            return self.result(
                ScheduleOutcome::Dropped {
                    len,
                    reason: DropReason::ExceedsQueueBytes,
                },
                false,
            );
        }
        let mut dropped_oldest = false;
        while !self.queue.is_empty()
            && (self.queue.len() >= self.config.queue_max_packets
                || self.queue_bytes.saturating_add(len) > self.config.queue_max_bytes)
        {
            if let Some(old) = self.queue.pop_front() {
                self.queue_bytes -= old.len();
                self.stats.queue_dropped_packets =
                    self.stats.queue_dropped_packets.saturating_add(1);
                self.stats.queue_dropped_bytes = self
                    .stats
                    .queue_dropped_bytes
                    .saturating_add(old.len() as u64);
                dropped_oldest = true;
            }
        }
        self.queue.push_back(packet);
        self.queue_bytes += len;
        self.stats.packets_queued = self.stats.packets_queued.saturating_add(1);
        self.stats.queue_peak_packets = self.stats.queue_peak_packets.max(self.queue.len());
        self.stats.queue_peak_bytes = self.stats.queue_peak_bytes.max(self.queue_bytes);
        self.result(ScheduleOutcome::Queued { len, reason }, dropped_oldest)
    }

    fn try_dispatch(&mut self, packet: Vec<u8>, now_us: u64) -> DispatchAttempt {
        self.refresh_all(now_us);
        let cfg = self.config.clone();
        let len = packet.len() as u64;
        let ids: Vec<u8> = self.paths.keys().copied().collect();
        let has_active_primary = ids.iter().any(|id| {
            let path = &self.paths[id];
            !path.config.backup && path.health.is_schedulable()
        });
        // Backup paths are only in the allowed pool when no primary path is
        // in a schedulable state.
        let pool: Vec<u8> = ids
            .iter()
            .copied()
            .filter(|id| {
                let path = &self.paths[id];
                path.health.is_schedulable() && (!path.config.backup || !has_active_primary)
            })
            .collect();
        if pool.is_empty() {
            return DispatchAttempt::Deferred {
                packet,
                reason: DeferReason::NoHealthyPath,
            };
        }
        let mut eligible = Vec::with_capacity(pool.len());
        for id in pool {
            let path = self.paths.get_mut(&id).expect("pooled path registered");
            let cap = inflight_cap_bytes(&cfg, path);
            if path.tokens_bytes >= len && path.inflight_bytes.saturating_add(len) <= cap {
                eligible.push(id);
            } else {
                path.rate_limited = true;
            }
        }
        if eligible.is_empty() {
            return DispatchAttempt::Deferred {
                packet,
                reason: DeferReason::PacingOrInFlight,
            };
        }
        let chosen: Vec<u8> = match cfg.policy {
            SchedulingPolicy::Balanced | SchedulingPolicy::Throughput => {
                vec![self.select_wdrr(&eligible, len)]
            }
            SchedulingPolicy::Latency => {
                vec![
                    eligible
                        .iter()
                        .copied()
                        .min_by_key(|id| {
                            let path = &self.paths[id];
                            (path.srtt_us, *id)
                        })
                        .expect("non-empty eligible paths"),
                ]
            }
            SchedulingPolicy::Failover => {
                vec![*eligible.iter().min().expect("non-empty eligible paths")]
            }
            SchedulingPolicy::Redundant => {
                let copies = cfg.redundant_copies as usize;
                eligible.iter().copied().take(copies).collect()
            }
        };
        for id in &chosen {
            let path = self.paths.get_mut(id).expect("selected path registered");
            path.tokens_bytes = path.tokens_bytes.saturating_sub(len);
            path.inflight_bytes = path.inflight_bytes.saturating_add(len);
            path.scheduled_packets = path.scheduled_packets.saturating_add(1);
            path.scheduled_bytes = path.scheduled_bytes.saturating_add(len);
        }
        self.stats.packets_sent = self.stats.packets_sent.saturating_add(1);
        self.stats.bytes_sent = self.stats.bytes_sent.saturating_add(len);
        self.stats.copies_sent = self.stats.copies_sent.saturating_add(chosen.len() as u64);
        self.stats.copy_bytes_sent = self
            .stats
            .copy_bytes_sent
            .saturating_add(len.saturating_mul(chosen.len() as u64));
        if chosen.len() > 1 {
            self.stats.redundant_dispatches = self.stats.redundant_dispatches.saturating_add(1);
        }
        DispatchAttempt::Sent {
            packet,
            path_ids: chosen,
        }
    }

    fn select_wdrr(&mut self, eligible: &[u8], len: u64) -> u8 {
        let cfg = self.config.clone();
        let max_base = eligible
            .iter()
            .map(|id| base_weight_bps(&cfg, &self.paths[id]))
            .max()
            .unwrap_or(1)
            .max(1);
        let weights: Vec<(u8, u64)> = eligible
            .iter()
            .map(|&id| {
                let base = base_weight_bps(&cfg, &self.paths[&id]).max(1);
                let weight = match cfg.policy {
                    SchedulingPolicy::Throughput => {
                        ((base as u128 * base as u128) / max_base as u128)
                            .clamp(1, u64::MAX as u128) as u64
                    }
                    _ => base,
                };
                (id, weight)
            })
            .collect();
        let max_weight = weights
            .iter()
            .map(|&(_, weight)| weight)
            .max()
            .unwrap_or(1)
            .max(1);
        let quanta: Vec<(u8, u64)> = weights
            .iter()
            .map(|&(id, weight)| {
                let quantum = (cfg.mss_bytes as u128 * weight as u128) / max_weight as u128;
                (id, quantum.clamp(1, u64::MAX as u128) as u64)
            })
            .collect();
        // How many WDRR rounds are needed before at least one eligible path
        // can afford this packet? Adding the minimum needed rounds to all
        // eligible paths preserves the weighted share while remaining O(n).
        let mut rounds = u64::MAX;
        for &(id, quantum) in &quanta {
            let deficit = self.paths[&id].deficit_bytes;
            let needed = if deficit >= len {
                0
            } else {
                let remaining = len - deficit;
                (remaining as u128)
                    .div_ceil(quantum as u128)
                    .min(u64::MAX as u128) as u64
            };
            rounds = rounds.min(needed);
        }
        if rounds > 0 && rounds != u64::MAX {
            for &(id, quantum) in &quanta {
                let added = (quantum as u128 * rounds as u128).min(u64::MAX as u128) as u64;
                let path = self.paths.get_mut(&id).expect("eligible path registered");
                path.deficit_bytes = path.deficit_bytes.saturating_add(added);
            }
        }
        let ids: Vec<u8> = self.paths.keys().copied().collect();
        let start = self
            .cursor_path_id
            .and_then(|cursor| ids.iter().position(|&id| id >= cursor))
            .unwrap_or(0);
        let mut selected = quanta[0].0;
        'scan: for offset in 0..ids.len() {
            let id = ids[(start + offset) % ids.len()];
            if quanta.iter().any(|&(candidate, _)| candidate == id)
                && self.paths[&id].deficit_bytes >= len
            {
                selected = id;
                break 'scan;
            }
        }
        if let Some(path) = self.paths.get_mut(&selected) {
            path.deficit_bytes = path.deficit_bytes.saturating_sub(len);
        }
        if let Some(position) = ids.iter().position(|&id| id == selected) {
            self.cursor_path_id = Some(ids[(position + 1) % ids.len()]);
        }
        selected
    }

    fn refresh_path(&mut self, path_id: u8, now_us: u64) -> Result<(), SchedulerError> {
        if path_id as usize >= MAX_PATHS {
            return Err(SchedulerError::InvalidPathId(path_id));
        }
        let Some(path) = self.paths.get_mut(&path_id) else {
            return Err(SchedulerError::UnknownPath(path_id));
        };
        refresh_state(&self.config, path, now_us);
        Ok(())
    }

    fn refresh_all(&mut self, now_us: u64) {
        let ids: Vec<u8> = self.paths.keys().copied().collect();
        for id in ids {
            if let Some(path) = self.paths.get_mut(&id) {
                refresh_state(&self.config, path, now_us);
            }
        }
    }
}

enum DispatchAttempt {
    Sent {
        packet: Vec<u8>,
        path_ids: Vec<u8>,
    },
    Deferred {
        packet: Vec<u8>,
        reason: DeferReason,
    },
}

fn bdp_bytes(rate_bps: u64, rtt_us: u64) -> u64 {
    ((rate_bps as u128 * rtt_us as u128) / RATE_TIME_DIVISOR).min(u64::MAX as u128) as u64
}

fn lowest_rate_bps(cfg: &SchedulerConfig, path: &PathState) -> u64 {
    cfg.min_rate_bps.min(path.config.capacity_bps).max(1)
}

fn clamped_rate_bps(cfg: &SchedulerConfig, path: &PathState) -> u64 {
    let capacity = path.config.capacity_bps;
    let low = lowest_rate_bps(cfg, path);
    path.estimated_rate_bps.clamp(low, capacity.max(low)).max(1)
}

/// Update the speed estimate from the delivery rate just recorded.
///
/// A delivery rate only shows what the path carried, so a queue or heavy loss
/// lowers the estimate only when the path was clearly given more than it
/// delivered, or was well used and the queue stays. The second case matters
/// for TCP, which slows down to what the path delivers. An unloaded path keeps
/// its estimate, and a path held back by its own estimate is allowed to grow.
fn update_rate_estimate(cfg: &SchedulerConfig, path: &mut PathState, now_us: u64) {
    let delivered_bps = path.delivery_rate_bps;
    let sent_bps = sent_since_sample_bps(path, now_us);
    let oversent = u128::from(delivered_bps) * 100 < sent_bps * 80;
    let well_used = u128::from(delivered_bps) * 100 >= u128::from(path.estimated_rate_bps) * 40;
    let queueing = queueing(path);
    let lasting = queueing && path.was_queueing || heavy_loss(path);
    let overloaded = queueing || heavy_loss(path);
    path.was_queueing = queueing;

    if overloaded && (oversent || well_used && lasting) {
        // Slightly below the delivered rate, so that a standing queue drains.
        let drained = (delivered_bps / 100 * 95).max(lowest_rate_bps(cfg, path));
        path.estimated_rate_bps = path.estimated_rate_bps.min(drained);
        path.last_overload_us = Some(now_us);
    } else if delivered_bps > path.estimated_rate_bps {
        path.estimated_rate_bps = delivered_bps;
    } else if path.rate_limited && !overloaded {
        let cautious = path
            .last_overload_us
            .is_some_and(|at| now_us.saturating_sub(at) < CAUTIOUS_GROWTH_US);
        let growth = if cautious {
            path.estimated_rate_bps / 8
        } else {
            path.estimated_rate_bps
        };
        path.estimated_rate_bps = path
            .estimated_rate_bps
            .saturating_add(growth.max(1))
            .min(path.config.capacity_bps);
    }
}

/// Tell a longer route from a queue on the only path, where a wrong estimate
/// has no other path to move the traffic to.
fn check_drain(path: &mut PathState, only_path: bool, delivered_bps: u64, now_us: u64) {
    if !only_path || !queueing(path) {
        path.drain_check = None;
        return;
    }
    let queue_us = path.queue_delay_us;
    let noise_us = (queue_us / 8).max(OVERLOAD_QUEUE_DELAY_US);
    let known = path
        .drain_check
        .filter(|check| queue_us <= check.lowest_us.saturating_add(noise_us));
    let Some(mut check) = known else {
        // This sample still covers time before the queue, maybe a faster link.
        path.drain_check = Some(DrainCheck {
            first_us: queue_us,
            lowest_us: queue_us,
            busiest_bps: 1,
            expected_us: 0,
        });
        return;
    };
    check.lowest_us = check.lowest_us.min(queue_us);
    check.busiest_bps = check.busiest_bps.max(delivered_bps);
    // The queue shrinks by the unused share of the time. 10% is noise.
    let used = (u128::from(delivered_bps) * 1_000 / u128::from(check.busiest_bps)) as u64;
    let interval_us = now_us.saturating_sub(path.sample_at_us);
    let unused_us = interval_us.saturating_mul(900_u64.saturating_sub(used)) / 1_000;
    check.expected_us = check.expected_us.saturating_add(unused_us);

    let fell_us = check.first_us.saturating_sub(queue_us);
    let enough_us = (queue_us / 4).max(100_000);
    if check.expected_us <= enough_us || fell_us >= check.expected_us / 2 {
        path.drain_check = Some(check);
        return;
    }
    path.longer_route_us = path.longer_route_us.saturating_add(queue_us);
    path.queue_delay_us = 0;
    path.was_queueing = false;
    path.drain_check = None;
    // Bursts can look like a short queue. They are no reason to grow fast.
    if queue_us > 100_000 {
        path.last_overload_us = None;
    }
    // Undo the cuts, but not above what really arrived.
    let proven_bps = check.busiest_bps.min(path.config.capacity_bps);
    path.estimated_rate_bps = path.estimated_rate_bps.max(proven_bps);
}

fn queueing(path: &PathState) -> bool {
    path.queue_delay_us > OVERLOAD_QUEUE_DELAY_US.max(path.min_rtt_us / 4)
}

fn heavy_loss(path: &PathState) -> bool {
    path.loss_ppm > OVERLOAD_LOSS_THRESHOLD_PPM
}

/// Undo the reduction made for missed heartbeats.
fn restore_estimate(path: &mut PathState) {
    if let Some((estimate, last_overload_us)) = path.before_misses.take() {
        path.estimated_rate_bps = estimate;
        path.last_overload_us = last_overload_us;
    }
}

/// Average rate handed to the path since its last metric update.
fn sent_since_sample_bps(path: &PathState, now_us: u64) -> u128 {
    let elapsed_us = now_us.saturating_sub(path.sample_at_us).max(1);
    let sent_bytes = path.scheduled_bytes - path.sample_scheduled_bytes;
    u128::from(sent_bytes) * RATE_TIME_DIVISOR / u128::from(elapsed_us)
}

fn pacing_rate_bps(cfg: &SchedulerConfig, path: &PathState) -> u64 {
    let base = clamped_rate_bps(cfg, path);
    match path.health {
        HealthState::Ready => base,
        HealthState::Degraded => (base / 2).max(1),
        HealthState::Suspect | HealthState::Dead => 0,
    }
}

fn base_weight_bps(cfg: &SchedulerConfig, path: &PathState) -> u64 {
    let permille = match path.health {
        HealthState::Ready => FULL_HEALTH_PERMILLE,
        HealthState::Degraded => DEGRADED_HEALTH_PERMILLE,
        HealthState::Suspect | HealthState::Dead => 0,
    };
    if permille == 0 {
        return 0;
    }
    let base = clamped_rate_bps(cfg, path);
    ((base as u128 * permille as u128) / 1_000)
        .max(1)
        .min(u64::MAX as u128) as u64
}

fn token_capacity_bytes(cfg: &SchedulerConfig, path: &PathState) -> u64 {
    let bdp = bdp_bytes(pacing_rate_bps(cfg, path), path.min_rtt_us);
    let floor = (cfg.mss_bytes as u64).saturating_mul(2).max(1);
    bdp.max(floor)
}

fn inflight_cap_bytes(cfg: &SchedulerConfig, path: &PathState) -> u64 {
    let route_rtt_us = path.min_rtt_us.saturating_add(path.longer_route_us);
    let bdp = bdp_bytes(pacing_rate_bps(cfg, path), route_rtt_us);
    let floor = (cfg.mss_bytes as u64).saturating_mul(2).max(1);
    bdp.saturating_mul(2).max(floor)
}

fn evaluate_degraded(path: &mut PathState, now_us: u64) {
    let queue_threshold = path.min_rtt_us.saturating_add(DEGRADED_QUEUE_DELAY_US);
    let bad = path.loss_ppm > DEGRADED_LOSS_THRESHOLD_PPM || path.queue_delay_us > queue_threshold;
    if bad {
        let since = *path.degraded_since_us.get_or_insert(now_us);
        if path.health == HealthState::Ready && now_us.saturating_sub(since) >= DEGRADED_HOLD_US {
            path.health = HealthState::Degraded;
        }
    } else {
        path.degraded_since_us = None;
        if path.health == HealthState::Degraded {
            path.health = HealthState::Ready;
        }
    }
}

fn after_health_change(cfg: &SchedulerConfig, path: &mut PathState, now_us: u64) {
    // Re-evaluate the degradation overlay (e.g. recovery from Dead while bad
    // metrics persist) and then clamp accounting to the new rate.
    evaluate_degraded(path, now_us);
    let cap = token_capacity_bytes(cfg, path);
    path.tokens_bytes = path.tokens_bytes.min(cap);
    if !path.health.is_schedulable() {
        path.deficit_bytes = 0;
    }
}

fn refresh_state(cfg: &SchedulerConfig, path: &mut PathState, now_us: u64) {
    if now_us > path.last_token_update_us {
        let elapsed = now_us - path.last_token_update_us;
        let rate = pacing_rate_bps(cfg, path);
        let cap = token_capacity_bytes(cfg, path);
        let earned = (elapsed as u128 * rate as u128).saturating_add(path.token_remainder);
        let added = (earned / RATE_TIME_DIVISOR).min(u64::MAX as u128) as u64;
        path.token_remainder = earned % RATE_TIME_DIVISOR;
        path.tokens_bytes = path.tokens_bytes.saturating_add(added).min(cap);
        path.last_token_update_us = now_us;
    }
    let before = path.health;
    evaluate_degraded(path, now_us);
    if path.health != before {
        after_health_change(cfg, path, now_us);
    }
}

fn snapshot(cfg: &SchedulerConfig, path: &PathState) -> PathSnapshot {
    PathSnapshot {
        path_id: path.config.path_id,
        health: path.health,
        backup: path.config.backup,
        capacity_bps: path.config.capacity_bps,
        delivery_rate_bps: path.delivery_rate_bps,
        effective_rate_bps: pacing_rate_bps(cfg, path),
        min_rtt_us: path.min_rtt_us,
        srtt_us: path.srtt_us,
        loss_ppm: path.loss_ppm,
        queue_delay_us: path.queue_delay_us,
        heartbeat_misses: path.heartbeat_misses,
        heartbeat_successes: path.heartbeat_successes,
        tokens_bytes: path.tokens_bytes,
        token_capacity_bytes: token_capacity_bytes(cfg, path),
        inflight_bytes: path.inflight_bytes,
        inflight_cap_bytes: inflight_cap_bytes(cfg, path),
        deficit_bytes: path.deficit_bytes,
        scheduled_packets: path.scheduled_packets,
        scheduled_bytes: path.scheduled_bytes,
    }
}

#[cfg(test)]
#[path = "scheduler_tests.rs"]
mod tests;
