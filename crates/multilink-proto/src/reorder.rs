//! Bounded reorder buffer for session-global DATA sequence numbers.
//!
//! Only DATA packets pass through this buffer. Control packets are processed
//! immediately by the caller and reported with [`ReorderBuffer::note_control`];
//! their sequence slots are remembered so the data stream can advance over
//! them without waiting for the reorder timeout.
//!
//! The buffer is deterministic: all timing inputs are caller-supplied
//! monotonic timestamps in microseconds and no wall-clock or allocator timing
//! is observed. Memory is bounded by both a packet count and a byte count;
//! when a new packet does not fit, the oldest missing gap is skipped, its
//! buffered successors are released in order, and the new packet is retried.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

use crate::error::ReorderError;
use crate::{
    DEFAULT_REORDER_MAX_BYTES, DEFAULT_REORDER_MAX_HOLD_US, DEFAULT_REORDER_MAX_PACKETS,
    DEFAULT_REORDER_TIMEOUT_US, MAX_REORDER_TIMEOUT_US,
};

/// Maximum number of future control sequence numbers remembered for skipping.
///
/// This is well above the packet buffer default and bounds adversarial
/// control traffic that never advances the data stream.
pub const MAX_TRACKED_CONTROL_SEQS: usize = 4096;

/// Arrivals closer together than this share one entry in the record.
const FRONTIER_STEP_US: u64 = 500;
/// An observed lag counts for one to two periods. A period needs both this
/// much time and this many packets, so that a pause does not end it.
const LAG_PERIOD_US: u64 = 5_000_000;
const LAG_PERIOD_PACKETS: u64 = 1_000;
/// Wait at least this long for the first packets after a path was added,
/// because its lag is not known yet.
const NEW_PATH_WAIT_US: u64 = 100_000;
const NEW_PATH_PACKETS: u64 = 200;

/// Reorder buffer limits and gap timeout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReorderConfig {
    /// Shortest time to wait for a missing DATA sequence, at most
    /// [`MAX_REORDER_TIMEOUT_US`]. The wait grows with the lag that is
    /// observed between paths; 0 means never to wait.
    pub timeout_us: u64,
    /// Longest time any packet may wait, whatever lag is observed. Paths
    /// that lag further behind than this lose their packets.
    pub max_hold_us: u64,
    /// Maximum buffered DATA packets (>= 1).
    pub max_packets: usize,
    /// Maximum buffered DATA payload bytes (>= 1). A single packet larger than
    /// this budget cannot be buffered and is dropped when out of order.
    pub max_bytes: usize,
}

impl Default for ReorderConfig {
    fn default() -> Self {
        Self {
            timeout_us: DEFAULT_REORDER_TIMEOUT_US,
            max_hold_us: DEFAULT_REORDER_MAX_HOLD_US,
            max_packets: DEFAULT_REORDER_MAX_PACKETS,
            max_bytes: DEFAULT_REORDER_MAX_BYTES,
        }
    }
}

impl ReorderConfig {
    /// Validate an explicit configuration.
    pub fn new(
        timeout_us: u64,
        max_packets: usize,
        max_bytes: usize,
    ) -> Result<Self, ReorderError> {
        let config = Self {
            timeout_us,
            max_hold_us: DEFAULT_REORDER_MAX_HOLD_US,
            max_packets,
            max_bytes,
        };
        config.validate()?;
        Ok(config)
    }

    /// Validate limits and timeout.
    pub fn validate(&self) -> Result<(), ReorderError> {
        if self.timeout_us > MAX_REORDER_TIMEOUT_US {
            return Err(ReorderError::TimeoutTooLarge {
                timeout_us: self.timeout_us,
                max_us: MAX_REORDER_TIMEOUT_US,
            });
        }
        if self.max_packets == 0 {
            return Err(ReorderError::ZeroMaxPackets);
        }
        if self.max_bytes == 0 {
            return Err(ReorderError::ZeroMaxBytes);
        }
        Ok(())
    }
}

/// Why the buffer skipped a missing expected sequence gap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SkipCause {
    /// The missing packet did not arrive in time.
    Timeout,
    /// A new packet did not fit within the packet/byte budget.
    Overflow,
}

/// A DATA packet released to the upper layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveredData {
    /// Session-global sequence number.
    pub seq: u64,
    /// Inner DATA payload (the complete inner IP packet bytes).
    pub data: Vec<u8>,
}

/// Observable result of an operation on [`ReorderBuffer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReorderStep {
    /// A DATA packet was released in sequence order.
    Delivered(DeliveredData),
    /// An out-of-order DATA packet was stored until a gap closes or expires.
    Buffered {
        /// Buffered sequence number.
        seq: u64,
    },
    /// A DATA sequence already buffered or already consumed as a control slot.
    Duplicate {
        /// Sequence number seen twice.
        seq: u64,
    },
    /// A DATA packet arrived older than `next_expected` and was dropped.
    Late {
        /// Late sequence number.
        seq: u64,
    },
    /// A future DATA packet exceeded the buffer byte budget on its own.
    DroppedOversized {
        /// Dropped sequence number.
        seq: u64,
        /// Payload length in bytes.
        len: usize,
    },
    /// A gap in global sequence numbers was skipped.
    GapSkipped {
        /// First sequence number that was missing (the previous `next_expected`).
        from_seq: u64,
        /// Buffered sequence number that became the new `next_expected`.
        to_seq: u64,
        /// What triggered the skip.
        cause: SkipCause,
    },
}

/// Counters and high-water marks for reorder behavior.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReorderStats {
    /// Total DATA packets offered through `push_data`.
    pub data_received: u64,
    /// DATA packets delivered in order.
    pub data_delivered: u64,
    /// Payload bytes delivered.
    pub bytes_delivered: u64,
    /// DATA packets dropped as duplicates of a buffered/control slot.
    pub duplicate_packets: u64,
    /// DATA packets dropped as late (older than `next_expected`).
    pub late_packets: u64,
    /// Future DATA packets dropped because one exceeded the entire byte cap.
    pub oversized_dropped: u64,
    /// Number of missing gaps skipped.
    pub gaps_skipped: u64,
    /// Number of numeric sequence slots skipped as missing (controls excluded).
    pub sequences_skipped: u64,
    /// Gap skips caused by the reorder timeout.
    pub timeout_skips: u64,
    /// Gap skips caused by buffer overflow.
    pub overflow_skips: u64,
    /// Control sequence slots remembered.
    pub controls_recorded: u64,
    /// Remembered control slots advanced over automatically.
    pub controls_advanced: u64,
    /// Remembered control slots discarded because the bounded set was full.
    pub controls_evicted: u64,
    /// Highest number of DATA packets simultaneously buffered.
    pub peak_buffered_packets: usize,
    /// Highest number of DATA payload bytes simultaneously buffered.
    pub peak_buffered_bytes: usize,
}

/// Bounded, deterministic reorder buffer keyed by global session sequence.
#[derive(Debug, Clone)]
pub struct ReorderBuffer {
    config: ReorderConfig,
    next_expected: Option<u64>,
    exhausted: bool,
    buffer: BTreeMap<u64, Vec<u8>>,
    buffered_bytes: usize,
    /// Arrival time and sequence of buffered packets, oldest first. Entries
    /// of delivered packets are removed when they reach the front.
    arrivals: VecDeque<(u64, u64)>,
    /// When each new highest sequence arrived: time and sequence, both rising.
    frontier: VecDeque<(u64, u64)>,
    /// Largest lag in the current and in the previous period.
    lag_us: [u64; 2],
    /// Time and number of received packets at the start of the period.
    lag_period: (u64, u64),
    /// Number of received packets at which the lag of a new path is known.
    new_path_until: u64,
    control_seqs: BTreeSet<u64>,
    stats: ReorderStats,
}

impl ReorderBuffer {
    /// Create an empty buffer after validating `config`.
    pub fn new(config: ReorderConfig) -> Result<Self, ReorderError> {
        config.validate()?;
        Ok(Self {
            config,
            next_expected: None,
            exhausted: false,
            buffer: BTreeMap::new(),
            buffered_bytes: 0,
            arrivals: VecDeque::new(),
            frontier: VecDeque::new(),
            lag_us: [0; 2],
            lag_period: (0, 0),
            new_path_until: 0,
            control_seqs: BTreeSet::new(),
            stats: ReorderStats::default(),
        })
    }

    /// Active configuration.
    pub const fn config(&self) -> &ReorderConfig {
        &self.config
    }

    /// Counters and high-water marks.
    pub const fn stats(&self) -> &ReorderStats {
        &self.stats
    }

    /// Next sequence number expected for DATA flow, once the first DATA packet
    /// has initialized the stream.
    pub const fn next_expected(&self) -> Option<u64> {
        self.next_expected
    }

    /// When the current missing DATA packet is given up. The oldest waiting
    /// packet is the one that revealed the gap.
    pub fn gap_deadline_us(&self) -> Option<u64> {
        self.arrivals
            .front()
            .map(|(arrived, _)| arrived.saturating_add(self.wait_us()))
    }

    /// A path was added whose lag is not known yet.
    pub fn expect_new_path(&mut self) {
        self.new_path_until = self.stats.data_received.saturating_add(NEW_PATH_PACKETS);
    }

    /// How long a missing packet is currently waited for.
    pub fn wait_us(&self) -> u64 {
        if self.config.timeout_us == 0 {
            return 0;
        }
        let lag = self.lag_us[0].max(self.lag_us[1]);
        let shortest = if self.stats.data_received < self.new_path_until {
            self.config.timeout_us.max(NEW_PATH_WAIT_US)
        } else {
            self.config.timeout_us
        };
        // The next packet may lag a little more.
        lag.saturating_add(lag / 4)
            .max(shortest)
            .min(self.config.max_hold_us)
    }

    /// Learn from an arrival how far the paths lag behind each other.
    fn observe(&mut self, seq: u64, now_us: u64) {
        let expired = |entry: Option<&(u64, u64)>, max_hold_us: u64| {
            entry.is_some_and(|(at, _)| now_us.saturating_sub(*at) > max_hold_us)
        };
        // One expired entry stays: it shows that a lag is beyond the limit.
        while expired(self.frontier.get(1), self.config.max_hold_us) {
            self.frontier.pop_front();
        }
        let (start_us, start_packets) = self.lag_period;
        let packets = self.stats.data_received;
        if now_us.saturating_sub(start_us) >= LAG_PERIOD_US
            && packets.saturating_sub(start_packets) >= LAG_PERIOD_PACKETS
        {
            self.lag_us = [0, self.lag_us[0]];
            self.lag_period = (now_us, packets);
        }
        match self.frontier.back_mut() {
            Some((_, highest)) if seq < *highest => {
                let newer = self
                    .frontier
                    .partition_point(|(_, highest)| *highest <= seq);
                let lag = now_us.saturating_sub(self.frontier[newer].0);
                if lag <= self.config.max_hold_us {
                    self.lag_us[0] = self.lag_us[0].max(lag);
                }
            }
            Some((at, highest)) if now_us.saturating_sub(*at) < FRONTIER_STEP_US => *highest = seq,
            _ => self.frontier.push_back((now_us, seq)),
        }
    }

    /// Number of DATA packets currently buffered.
    pub fn buffered_packets(&self) -> usize {
        self.buffer.len()
    }

    /// Number of DATA payload bytes currently buffered.
    pub const fn buffered_bytes(&self) -> usize {
        self.buffered_bytes
    }

    /// Number of remembered control sequence slots not yet consumed.
    pub fn pending_controls(&self) -> usize {
        self.control_seqs.len()
    }

    /// Offer one DATA packet payload with its global session sequence number.
    pub fn push_data(&mut self, seq: u64, data: Vec<u8>, now_us: u64) -> Vec<ReorderStep> {
        let mut events = Vec::new();
        self.stats.data_received += 1;

        // A sequence consumed by an already processed control message cannot
        // also hold DATA; the transport replay window prevents this in normal
        // operation, but treat it defensively as duplicate.
        if self.control_seqs.contains(&seq) {
            self.stats.duplicate_packets += 1;
            events.push(ReorderStep::Duplicate { seq });
            return events;
        }

        self.observe(seq, now_us);
        if self.exhausted {
            if self.next_expected == Some(seq) {
                self.stats.duplicate_packets += 1;
                events.push(ReorderStep::Duplicate { seq });
            } else {
                self.stats.late_packets += 1;
                events.push(ReorderStep::Late { seq });
            }
            return events;
        }

        match self.next_expected {
            None => {
                // First DATA packet received defines the initial expected
                // sequence; earlier control-only slots are not waited for.
                self.next_expected = Some(seq);
                self.prune_controls_before(seq);
                self.deliver_expected(seq, data, &mut events);
                self.expire(now_us, &mut events);
            }
            Some(expected) if seq < expected => {
                self.stats.late_packets += 1;
                events.push(ReorderStep::Late { seq });
            }
            Some(expected) if seq == expected => {
                self.deliver_expected(seq, data, &mut events);
                self.expire(now_us, &mut events);
            }
            Some(mut expected) => {
                if self.buffer.contains_key(&seq) {
                    self.stats.duplicate_packets += 1;
                    events.push(ReorderStep::Duplicate { seq });
                    return events;
                }
                if data.len() > self.config.max_bytes {
                    self.stats.oversized_dropped += 1;
                    events.push(ReorderStep::DroppedOversized {
                        seq,
                        len: data.len(),
                    });
                    return events;
                }

                // Retry after overflow skips because skipping gaps can change
                // the expected sequence past the incoming packet.
                loop {
                    if seq < expected {
                        self.stats.late_packets += 1;
                        events.push(ReorderStep::Late { seq });
                        return events;
                    }
                    if seq == expected {
                        self.deliver_expected(seq, data, &mut events);
                        self.expire(now_us, &mut events);
                        return events;
                    }
                    if self.fits(data.len()) {
                        let len = data.len();
                        self.buffer.insert(seq, data);
                        self.arrivals.push_back((now_us, seq));
                        self.buffered_bytes += len;
                        self.stats.peak_buffered_packets =
                            self.stats.peak_buffered_packets.max(self.buffer.len());
                        self.stats.peak_buffered_bytes =
                            self.stats.peak_buffered_bytes.max(self.buffered_bytes);
                        events.push(ReorderStep::Buffered { seq });
                        self.expire(now_us, &mut events);
                        return events;
                    }
                    // Buffer is full: skip the oldest missing gap to make room.
                    if !self.skip_oldest_gap(SkipCause::Overflow, &mut events) {
                        // No buffered packet can be skipped; only possible if
                        // the buffer is empty yet the single packet cannot fit.
                        self.stats.oversized_dropped += 1;
                        events.push(ReorderStep::DroppedOversized {
                            seq,
                            len: data.len(),
                        });
                        return events;
                    }
                    expected = match self.next_expected {
                        Some(next) => next,
                        None => return events,
                    };
                }
            }
        }
        events
    }

    /// Report that a control packet with `seq` was processed immediately.
    ///
    /// Its sequence slot is remembered so data delivery can advance over it.
    /// Returns any DATA packets that became deliverable, including packets
    /// released because this control filled the expected sequence gap.
    pub fn note_control(&mut self, seq: u64, now_us: u64) -> Vec<ReorderStep> {
        let mut events = Vec::new();
        if self.exhausted {
            return events;
        }
        if let Some(expected) = self.next_expected
            && seq < expected
        {
            // The buffer already passed this slot; the control itself was
            // still processed immediately by the caller.
            return events;
        }
        if !self.control_seqs.insert(seq) {
            return events;
        }
        self.stats.controls_recorded += 1;
        if self.control_seqs.len() > MAX_TRACKED_CONTROL_SEQS
            && let Some(evicted) = self.control_seqs.pop_last()
        {
            self.stats.controls_evicted += 1;
            debug_assert!(evicted >= seq || evicted == seq);
        }
        if self.next_expected.is_some() {
            self.flush_contiguous(&mut events);
            self.expire(now_us, &mut events);
        }
        events
    }

    /// Advance timers to `now_us` and return any packets released by timeout
    /// gap skipping.
    pub fn poll(&mut self, now_us: u64) -> Vec<ReorderStep> {
        let mut events = Vec::new();
        self.expire(now_us, &mut events);
        events
    }

    fn fits(&self, incoming_bytes: usize) -> bool {
        self.buffer.len() < self.config.max_packets
            && incoming_bytes <= self.config.max_bytes.saturating_sub(self.buffered_bytes)
    }

    /// Deliver a packet whose sequence equals `next_expected` without storing
    /// it, then drain any contiguous buffered packets/control slots.
    fn deliver_expected(&mut self, seq: u64, data: Vec<u8>, events: &mut Vec<ReorderStep>) {
        self.stats.data_delivered += 1;
        self.stats.bytes_delivered += data.len() as u64;
        events.push(ReorderStep::Delivered(DeliveredData { seq, data }));
        self.advance_from(seq, events);
    }

    /// Move `next_expected` past `seq` and flush contiguous ready packets.
    fn advance_from(&mut self, seq: u64, events: &mut Vec<ReorderStep>) {
        if seq == u64::MAX {
            self.exhausted = true;
            self.next_expected = Some(u64::MAX);
            return;
        }
        self.next_expected = Some(seq + 1);
        self.flush_contiguous(events);
    }

    /// Drain buffered DATA and recorded control slots starting at
    /// `next_expected`, stopping at the first missing sequence.
    fn flush_contiguous(&mut self, events: &mut Vec<ReorderStep>) {
        loop {
            if self.exhausted {
                break;
            }
            let Some(expected) = self.next_expected else {
                break;
            };
            if let Some(data) = self.buffer.remove(&expected) {
                self.buffered_bytes -= data.len();
                self.stats.data_delivered += 1;
                self.stats.bytes_delivered += data.len() as u64;
                events.push(ReorderStep::Delivered(DeliveredData {
                    seq: expected,
                    data,
                }));
                if expected == u64::MAX {
                    self.exhausted = true;
                    break;
                }
                self.next_expected = Some(expected + 1);
                continue;
            }
            if let Some(next_seq) = self.control_seqs.iter().next().copied()
                && next_seq == expected
            {
                self.control_seqs.remove(&expected);
                self.stats.controls_advanced += 1;
                if expected == u64::MAX {
                    self.exhausted = true;
                    break;
                }
                self.next_expected = Some(expected + 1);
                continue;
            }
            break;
        }

        if self.buffer.is_empty() {
            self.arrivals.clear();
        }
        while self
            .arrivals
            .front()
            .is_some_and(|(_, seq)| !self.buffer.contains_key(seq))
        {
            self.arrivals.pop_front();
        }
        if let Some(expected) = self.next_expected {
            self.prune_controls_before(expected);
        }
    }

    /// Skip the current missing gap to the smallest buffered sequence.
    fn skip_oldest_gap(&mut self, cause: SkipCause, events: &mut Vec<ReorderStep>) -> bool {
        let Some(expected) = self.next_expected else {
            return false;
        };
        let Some(smallest) = self.buffer.keys().next().copied() else {
            return false;
        };
        if smallest <= expected {
            // Defensive: flush should have delivered it already.
            self.flush_contiguous(events);
            return true;
        }
        let controls_in_range: Vec<u64> = self
            .control_seqs
            .range(expected..smallest)
            .copied()
            .collect();
        let total = smallest - expected;
        let missing = total.saturating_sub(controls_in_range.len() as u64);
        self.stats.sequences_skipped += missing;
        self.stats.gaps_skipped += 1;
        match cause {
            SkipCause::Timeout => self.stats.timeout_skips += 1,
            SkipCause::Overflow => self.stats.overflow_skips += 1,
        }
        for control in controls_in_range {
            self.control_seqs.remove(&control);
            self.stats.controls_advanced += 1;
        }
        events.push(ReorderStep::GapSkipped {
            from_seq: expected,
            to_seq: smallest,
            cause,
        });
        self.next_expected = Some(smallest);
        self.flush_contiguous(events);
        true
    }

    /// Expire timeout-based gaps while the clock is at or past the deadline.
    fn expire(&mut self, now_us: u64, events: &mut Vec<ReorderStep>) {
        loop {
            // Several gaps may be due at once.
            let due = !self.exhausted && self.gap_deadline_us().is_some_and(|at| now_us >= at);
            if !due || !self.skip_oldest_gap(SkipCause::Timeout, events) {
                break;
            }
        }
    }

    fn prune_controls_before(&mut self, watermark: u64) {
        if self
            .control_seqs
            .first()
            .is_some_and(|&seq| seq < watermark)
        {
            let before = self.control_seqs.len();
            let retained = self.control_seqs.split_off(&watermark);
            let removed = before - retained.len();
            self.control_seqs = retained;
            self.stats.controls_advanced += removed as u64;
        }
    }
}

impl fmt::Display for DeliveredData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DATA seq={} ({} bytes)", self.seq, self.data.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MAX_REORDER_TIMEOUT_US;

    fn buffer(config: ReorderConfig) -> ReorderBuffer {
        ReorderBuffer::new(config).expect("valid config")
    }

    fn delivered_events(events: &[ReorderStep]) -> Vec<(u64, Vec<u8>)> {
        events
            .iter()
            .filter_map(|event| match event {
                ReorderStep::Delivered(data) => Some((data.seq, data.data.clone())),
                _ => None,
            })
            .collect()
    }

    fn payload(prefix: u8, len: usize) -> Vec<u8> {
        vec![prefix; len]
    }

    #[test]
    fn config_defaults_and_validation() {
        let config = ReorderConfig::default();
        assert_eq!(config.timeout_us, DEFAULT_REORDER_TIMEOUT_US);
        assert_eq!(config.max_packets, DEFAULT_REORDER_MAX_PACKETS);
        assert_eq!(config.max_bytes, DEFAULT_REORDER_MAX_BYTES);
        assert_eq!(
            ReorderConfig::new(MAX_REORDER_TIMEOUT_US + 1, 1, 1),
            Err(ReorderError::TimeoutTooLarge {
                timeout_us: MAX_REORDER_TIMEOUT_US + 1,
                max_us: MAX_REORDER_TIMEOUT_US
            })
        );
        assert_eq!(
            ReorderConfig::new(0, 0, 1),
            Err(ReorderError::ZeroMaxPackets)
        );
        assert_eq!(ReorderConfig::new(0, 1, 0), Err(ReorderError::ZeroMaxBytes));
        assert!(ReorderConfig::new(0, 1, 1).is_ok());
        assert!(
            ReorderBuffer::new(ReorderConfig {
                timeout_us: MAX_REORDER_TIMEOUT_US + 1,
                ..ReorderConfig::default()
            })
            .is_err()
        );
    }

    #[test]
    fn in_order_stream_initializes_at_first_data_seq() {
        let mut buf = buffer(ReorderConfig::default());
        let events = buf.push_data(10, payload(10, 4), 0);
        assert_eq!(delivered_events(&events), vec![(10, payload(10, 4))]);
        assert_eq!(
            events,
            vec![ReorderStep::Delivered(DeliveredData {
                seq: 10,
                data: payload(10, 4)
            })]
        );
        assert_eq!(buf.next_expected(), Some(11));
        assert_eq!(buf.gap_deadline_us(), None);
        assert_eq!(buf.buffered_packets(), 0);
        assert_eq!(buf.buffered_bytes(), 0);
        assert_eq!(buf.poll(1_000_000), vec![]);
        assert_eq!(
            delivered_events(&buf.push_data(11, payload(11, 4), 2_000)),
            vec![(11, payload(11, 4))]
        );
        let stats = buf.stats();
        assert_eq!(stats.data_received, 2);
        assert_eq!(stats.data_delivered, 2);
        assert_eq!(stats.bytes_delivered, 8);
        assert_eq!(stats.gaps_skipped, 0);
    }

    #[test]
    fn single_gap_buffers_then_times_out_and_drops_late_packet() {
        let config = ReorderConfig::new(5_000, 16, 1024).unwrap();
        let mut buf = buffer(config);
        let now = 1_000;
        buf.push_data(0, payload(0, 8), now);
        let buffered = buf.push_data(2, payload(2, 8), now + 100);
        assert_eq!(buffered, vec![ReorderStep::Buffered { seq: 2 }]);
        assert_eq!(buf.next_expected(), Some(1));
        assert_eq!(buf.gap_deadline_us(), Some(now + 100 + 5_000));
        assert_eq!(buf.buffered_bytes(), 8, "buffered packet size accounted");
        assert!(buf.poll(now + 100 + 4_999).is_empty());
        let events = buf.poll(now + 100 + 5_000);
        assert_eq!(
            events,
            vec![
                ReorderStep::GapSkipped {
                    from_seq: 1,
                    to_seq: 2,
                    cause: SkipCause::Timeout
                },
                ReorderStep::Delivered(DeliveredData {
                    seq: 2,
                    data: payload(2, 8)
                }),
            ]
        );
        assert_eq!(buf.next_expected(), Some(3));
        assert_eq!(buf.gap_deadline_us(), None);
        assert_eq!(buf.buffered_packets(), 0);
        assert_eq!(buf.buffered_bytes(), 0);

        // Late seq 1 after the skip is dropped, counted as late, not buffered.
        let late = buf.push_data(1, payload(1, 8), now + 6_000);
        assert_eq!(late, vec![ReorderStep::Late { seq: 1 }]);
        assert_eq!(buf.next_expected(), Some(3));
        assert_eq!(buf.buffered_packets(), 0);
        // Seq 3 remains deliverable after the late drop.
        assert_eq!(
            delivered_events(&buf.push_data(3, payload(3, 8), now + 6_100)),
            vec![(3, payload(3, 8))]
        );
        let stats = buf.stats();
        assert_eq!(stats.late_packets, 1);
        assert_eq!(stats.gaps_skipped, 1);
        assert_eq!(stats.timeout_skips, 1);
        assert_eq!(stats.sequences_skipped, 1);
        assert_eq!(stats.data_delivered, 3);
        assert_eq!(stats.peak_buffered_packets, 1);
        assert_eq!(stats.peak_buffered_bytes, 8);
    }

    #[test]
    fn multiple_gaps_deliver_in_order_and_time_each_gap() {
        let config = ReorderConfig::new(10_000, 16, 1024).unwrap();
        let mut buf = buffer(config);
        assert_eq!(
            delivered_events(&buf.push_data(0, payload(0, 2), 0)),
            vec![(0, payload(0, 2))]
        );
        assert!(delivered_events(&buf.push_data(2, payload(2, 2), 100)).is_empty());
        assert_eq!(buf.gap_deadline_us(), Some(10_100));
        // Another future packet does not slide an already running timer.
        assert_eq!(
            buf.push_data(3, payload(3, 2), 1_000),
            vec![ReorderStep::Buffered { seq: 3 }]
        );
        assert!(delivered_events(&buf.push_data(5, payload(5, 2), 2_000)).is_empty());
        assert_eq!(buf.gap_deadline_us(), Some(10_100));

        // Seq 1 closes the gap; 2 and 3 flush contiguously; gap 4 remains
        // with the time of seq 5, which revealed it.
        let fill = buf.push_data(1, payload(1, 2), 3_000);
        assert_eq!(
            delivered_events(&fill),
            vec![(1, payload(1, 2)), (2, payload(2, 2)), (3, payload(3, 2))]
        );
        assert_eq!(buf.next_expected(), Some(4));
        assert_eq!(buf.buffered_packets(), 1);
        assert_eq!(buf.gap_deadline_us(), Some(12_000));

        // Original earlier deadline (10_100) must not fire the new gap.
        assert!(buf.poll(10_100).is_empty());
        assert_eq!(buf.next_expected(), Some(4));
        let timeout = buf.poll(12_000);
        assert_eq!(
            timeout,
            vec![
                ReorderStep::GapSkipped {
                    from_seq: 4,
                    to_seq: 5,
                    cause: SkipCause::Timeout
                },
                ReorderStep::Delivered(DeliveredData {
                    seq: 5,
                    data: payload(5, 2)
                }),
            ]
        );
        assert_eq!(buf.next_expected(), Some(6));
        assert_eq!(buf.stats().sequences_skipped, 1);
        assert_eq!(buf.stats().gaps_skipped, 1);
        assert_eq!(buf.stats().timeout_skips, 1);
    }

    #[test]
    fn packet_limit_overflow_skips_oldest_gap_and_retries_incoming() {
        let config = ReorderConfig::new(60_000, 2, 1024).unwrap();
        let mut buf = buffer(config);
        buf.push_data(0, payload(0, 1), 0);
        assert_eq!(
            buf.push_data(2, payload(2, 1), 0),
            vec![ReorderStep::Buffered { seq: 2 }]
        );
        assert_eq!(
            buf.push_data(3, payload(3, 1), 0),
            vec![ReorderStep::Buffered { seq: 3 }]
        );
        assert_eq!(buf.buffered_packets(), 2);
        assert_eq!(buf.stats().peak_buffered_packets, 2);

        // Buffer is full: arriving seq 4 forces skip of gap 1, release 2 and
        // 3, then 4 is now the expected sequence and is delivered directly.
        let events = buf.push_data(4, payload(4, 1), 10);
        assert_eq!(
            events,
            vec![
                ReorderStep::GapSkipped {
                    from_seq: 1,
                    to_seq: 2,
                    cause: SkipCause::Overflow
                },
                ReorderStep::Delivered(DeliveredData {
                    seq: 2,
                    data: payload(2, 1)
                }),
                ReorderStep::Delivered(DeliveredData {
                    seq: 3,
                    data: payload(3, 1)
                }),
                ReorderStep::Delivered(DeliveredData {
                    seq: 4,
                    data: payload(4, 1)
                }),
            ]
        );
        assert_eq!(buf.next_expected(), Some(5));
        assert_eq!(buf.buffered_packets(), 0);
        assert_eq!(buf.buffered_bytes(), 0);
        assert_eq!(buf.gap_deadline_us(), None);
        let stats = buf.stats();
        assert_eq!(stats.overflow_skips, 1);
        assert_eq!(stats.sequences_skipped, 1);
        assert_eq!(stats.gaps_skipped, 1);
        assert_eq!(stats.peak_buffered_packets, 2);
        assert_eq!(stats.data_delivered, 4);
    }

    #[test]
    fn overflow_can_advance_past_incoming_seq_and_drop_it_late() {
        // With capacity 1 and buffer holding 5, incoming 4 overflows by
        // skipping to 5; 5 is delivered and expected becomes 6, so 4 is late.
        let config = ReorderConfig::new(60_000, 1, 1024).unwrap();
        let mut buf = buffer(config);
        buf.push_data(0, payload(0, 1), 0);
        assert_eq!(
            buf.push_data(5, payload(5, 1), 0),
            vec![ReorderStep::Buffered { seq: 5 }]
        );
        let events = buf.push_data(4, payload(4, 1), 1);
        assert_eq!(
            events,
            vec![
                ReorderStep::GapSkipped {
                    from_seq: 1,
                    to_seq: 5,
                    cause: SkipCause::Overflow
                },
                ReorderStep::Delivered(DeliveredData {
                    seq: 5,
                    data: payload(5, 1)
                }),
                ReorderStep::Late { seq: 4 },
            ]
        );
        assert_eq!(buf.next_expected(), Some(6));
        assert_eq!(buf.buffered_packets(), 0);
        assert_eq!(buf.stats().sequences_skipped, 4);
        assert_eq!(buf.stats().late_packets, 1);
        assert_eq!(buf.stats().overflow_skips, 1);
    }

    #[test]
    fn overflow_with_remaining_buffer_keeps_buffered_packet_and_timer() {
        let config = ReorderConfig::new(5_000, 2, 1024).unwrap();
        let mut buf = buffer(config);
        buf.push_data(0, payload(0, 1), 0);
        assert_eq!(
            buf.push_data(2, payload(2, 1), 0),
            vec![ReorderStep::Buffered { seq: 2 }]
        );
        assert_eq!(
            buf.push_data(3, payload(3, 1), 0),
            vec![ReorderStep::Buffered { seq: 3 }]
        );
        // Arriving 5 overflows: skip gap 1, deliver 2 and 3 (both contiguous
        // with 2), then buffer 5 with expected=4 and a fresh deadline at 10.
        let events = buf.push_data(5, payload(5, 1), 10);
        assert_eq!(
            events,
            vec![
                ReorderStep::GapSkipped {
                    from_seq: 1,
                    to_seq: 2,
                    cause: SkipCause::Overflow
                },
                ReorderStep::Delivered(DeliveredData {
                    seq: 2,
                    data: payload(2, 1)
                }),
                ReorderStep::Delivered(DeliveredData {
                    seq: 3,
                    data: payload(3, 1)
                }),
                ReorderStep::Buffered { seq: 5 },
            ]
        );
        assert_eq!(buf.next_expected(), Some(4));
        assert_eq!(buf.buffered_packets(), 1);
        assert_eq!(buf.buffered_bytes(), 1);
        assert_eq!(buf.gap_deadline_us(), Some(5_010));
        assert!(buf.poll(5_009).is_empty());
        let timeout = buf.poll(5_010);
        assert_eq!(
            timeout,
            vec![
                ReorderStep::GapSkipped {
                    from_seq: 4,
                    to_seq: 5,
                    cause: SkipCause::Timeout
                },
                ReorderStep::Delivered(DeliveredData {
                    seq: 5,
                    data: payload(5, 1)
                }),
            ]
        );
        assert_eq!(buf.stats().overflow_skips, 1);
        assert_eq!(buf.stats().timeout_skips, 1);
        assert_eq!(buf.stats().sequences_skipped, 2);
    }

    #[test]
    fn byte_limit_overflow_and_oversized_packet_are_bounded() {
        let config = ReorderConfig::new(60_000, 16, 10).unwrap();
        let mut buf = buffer(config);
        buf.push_data(0, payload(0, 2), 0);
        assert_eq!(
            buf.push_data(2, payload(2, 6), 0),
            vec![ReorderStep::Buffered { seq: 2 }]
        );
        assert_eq!(buf.buffered_bytes(), 6);
        // Adding 6 bytes would exceed the 10-byte cap (6 + 6 > 10), so gap 1
        // is skipped, seq 2 delivered, and incoming seq 3 becomes expected.
        let events = buf.push_data(3, payload(3, 6), 0);
        assert_eq!(
            events,
            vec![
                ReorderStep::GapSkipped {
                    from_seq: 1,
                    to_seq: 2,
                    cause: SkipCause::Overflow
                },
                ReorderStep::Delivered(DeliveredData {
                    seq: 2,
                    data: payload(2, 6)
                }),
                ReorderStep::Delivered(DeliveredData {
                    seq: 3,
                    data: payload(3, 6)
                }),
            ]
        );
        assert_eq!(buf.stats().peak_buffered_bytes, 6);

        // A future packet larger than the whole byte budget is dropped and
        // counted rather than buffered.
        let dropped = buf.push_data(5, payload(5, 11), 10);
        assert_eq!(
            dropped,
            vec![ReorderStep::DroppedOversized { seq: 5, len: 11 }]
        );
        assert_eq!(buf.buffered_packets(), 0);
        assert_eq!(buf.stats().oversized_dropped, 1);
        assert_eq!(buf.next_expected(), Some(4));
    }

    #[test]
    fn duplicate_buffered_data_is_reported_without_growth() {
        let mut buf = buffer(ReorderConfig::default());
        buf.push_data(0, payload(0, 1), 0);
        assert_eq!(
            buf.push_data(3, payload(3, 5), 0),
            vec![ReorderStep::Buffered { seq: 3 }]
        );
        assert_eq!(
            buf.push_data(3, payload(9, 5), 1),
            vec![ReorderStep::Duplicate { seq: 3 }]
        );
        assert_eq!(buf.buffered_packets(), 1);
        assert_eq!(buf.buffered_bytes(), 5);
        assert_eq!(buf.stats().duplicate_packets, 1);
        // Duplicate of already delivered sequence is treated as late.
        assert_eq!(
            buf.push_data(0, payload(0, 1), 2),
            vec![ReorderStep::Late { seq: 0 }]
        );
        assert_eq!(buf.stats().late_packets, 1);
    }

    #[test]
    fn controls_are_never_delayed_and_skip_automatically() {
        let config = ReorderConfig::new(5_000, 16, 1024).unwrap();
        let mut buf = buffer(config);
        // Control slots recorded before the first DATA packet do not block
        // initialization at the first DATA seq, except that slot itself was
        // consumed.
        assert!(buf.note_control(0, 0).is_empty());
        assert!(buf.note_control(1, 0).is_empty());
        assert_eq!(buf.pending_controls(), 2);
        // First DATA at seq 2 skips pruned controls 0 and 1.
        let events = buf.push_data(2, payload(2, 4), 10);
        assert_eq!(delivered_events(&events), vec![(2, payload(2, 4))]);
        assert_eq!(buf.pending_controls(), 0);
        assert_eq!(buf.next_expected(), Some(3));

        // DATA 4 is buffered waiting for slot 3; control 3 arrives later and
        // immediately unblocks DATA 4 without waiting for the timeout.
        assert_eq!(
            buf.push_data(4, payload(4, 4), 20),
            vec![ReorderStep::Buffered { seq: 4 }]
        );
        assert_eq!(buf.gap_deadline_us(), Some(5_020));
        let unblocked = buf.note_control(3, 30);
        assert_eq!(delivered_events(&unblocked), vec![(4, payload(4, 4))]);
        assert!(
            !unblocked
                .iter()
                .any(|e| matches!(e, ReorderStep::GapSkipped { .. }))
        );
        assert_eq!(buf.next_expected(), Some(5));
        assert_eq!(buf.gap_deadline_us(), None);
        assert_eq!(buf.stats().gaps_skipped, 0);
        // Controls 0 and 1 were pruned at stream initialization, and control
        // 3 was advanced when it unblocked DATA 4.
        assert_eq!(buf.stats().controls_advanced, 3);
        // Replaying control 3 later is stale and ignored.
        assert!(buf.note_control(3, 40).is_empty());
        assert_eq!(buf.stats().controls_recorded, 3);

        // A control arriving before an earlier missing DATA is remembered and
        // then auto-advanced once that earlier DATA and its control arrive.
        assert_eq!(
            buf.push_data(6, payload(6, 4), 50),
            vec![ReorderStep::Buffered { seq: 6 }]
        );
        // Control 7 is after DATA 6, still recorded.
        assert!(buf.note_control(7, 55).is_empty());
        let ready = buf.push_data(5, payload(5, 4), 60);
        assert_eq!(
            delivered_events(&ready),
            vec![(5, payload(5, 4)), (6, payload(6, 4))]
        );
        // Flush consumes recorded control 7 automatically after DATA 6, so
        // the next expected DATA sequence is 8.
        assert_eq!(buf.next_expected(), Some(8));
        assert_eq!(buf.stats().controls_advanced, 4);
    }

    #[test]
    fn control_seqs_in_skipped_range_are_not_counted_as_missing_sequences() {
        let config = ReorderConfig::new(5_000, 16, 1024).unwrap();
        let mut buf = buffer(config);
        buf.push_data(0, payload(0, 1), 0);
        buf.push_data(4, payload(4, 1), 0);
        assert!(buf.note_control(2, 1).is_empty());
        assert_eq!(buf.pending_controls(), 1);
        // Gap 1..4 contains control slot 2; only sequences 1 and 3 are missing.
        let events = buf.poll(5_000);
        assert_eq!(
            events,
            vec![
                ReorderStep::GapSkipped {
                    from_seq: 1,
                    to_seq: 4,
                    cause: SkipCause::Timeout
                },
                ReorderStep::Delivered(DeliveredData {
                    seq: 4,
                    data: payload(4, 1)
                }),
            ]
        );
        assert_eq!(buf.stats().sequences_skipped, 2);
        assert_eq!(buf.stats().controls_advanced, 1);
        assert_eq!(buf.next_expected(), Some(5));
        assert_eq!(buf.pending_controls(), 0);
    }

    #[test]
    fn control_set_is_bounded_under_flood() {
        let mut buf = buffer(ReorderConfig::default());
        for seq in 1..=(MAX_TRACKED_CONTROL_SEQS as u64 + 250) {
            assert!(buf.note_control(seq, 0).is_empty());
            assert!(buf.pending_controls() <= MAX_TRACKED_CONTROL_SEQS);
        }
        assert_eq!(buf.pending_controls(), MAX_TRACKED_CONTROL_SEQS);
        assert_eq!(buf.stats().controls_evicted, 250);
        // Smallest slots were retained; largest evicted.
        assert_eq!(buf.control_seqs.first().copied(), Some(1));
        assert_eq!(
            buf.control_seqs.last().copied(),
            Some(MAX_TRACKED_CONTROL_SEQS as u64)
        );
    }

    #[test]
    fn timeout_zero_skips_gaps_immediately() {
        let config = ReorderConfig::new(0, 16, 1024).unwrap();
        let mut buf = buffer(config);
        buf.push_data(0, payload(0, 1), 0);
        let events = buf.push_data(2, payload(2, 1), 0);
        assert_eq!(
            events,
            vec![
                ReorderStep::Buffered { seq: 2 },
                ReorderStep::GapSkipped {
                    from_seq: 1,
                    to_seq: 2,
                    cause: SkipCause::Timeout
                },
                ReorderStep::Delivered(DeliveredData {
                    seq: 2,
                    data: payload(2, 1)
                }),
            ]
        );
        assert_eq!(buf.buffered_packets(), 0);
        assert_eq!(buf.gap_deadline_us(), None);
        assert_eq!(
            buf.push_data(1, payload(1, 1), 1),
            vec![ReorderStep::Late { seq: 1 }]
        );
    }

    #[test]
    fn sequence_max_does_not_overflow_internally() {
        let config = ReorderConfig::new(1_000, 4, 64).unwrap();
        let mut buf = buffer(config);
        let events = buf.push_data(u64::MAX, payload(1, 2), 0);
        assert_eq!(delivered_events(&events), vec![(u64::MAX, payload(1, 2))]);
        assert_eq!(buf.next_expected(), Some(u64::MAX));
        assert_eq!(
            buf.push_data(u64::MAX, payload(1, 2), 1),
            vec![ReorderStep::Duplicate { seq: u64::MAX }]
        );
        assert_eq!(
            buf.push_data(u64::MAX - 1, payload(1, 2), 2),
            vec![ReorderStep::Late { seq: u64::MAX - 1 }]
        );
        assert!(buf.poll(u64::MAX).is_empty());
    }

    fn record_events(
        events: Vec<ReorderStep>,
        total_payload_bytes: &mut usize,
        delivered: &mut Vec<u64>,
    ) {
        for event in events {
            if let ReorderStep::Delivered(packet) = event {
                *total_payload_bytes += packet.data.len();
                if let Some(last) = delivered.last() {
                    assert!(packet.seq > *last, "delivery order must increase");
                }
                delivered.push(packet.seq);
            }
        }
    }

    #[test]
    fn deterministic_seeded_sweep_respects_bounds_and_order() {
        let config = ReorderConfig::new(3_000, 8, 128).unwrap();
        let mut buf = buffer(config);
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        let mut next_seq = 0u64;
        let mut next_control = 1u64;
        let mut delivered = Vec::new();
        let mut now = 0u64;
        let mut total_payload_bytes = 0usize;

        let mut rand = || {
            // xorshift64* deterministic PRNG.
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            state.wrapping_mul(0x2545_F491_4F6C_DD1D)
        };

        for step in 0..4_000u32 {
            now += rand() % 600;
            match rand() % 10 {
                0..=5 => {
                    // Data packet, mostly near the frontier with occasional
                    // duplicates and gaps.
                    let seq = next_seq + (rand() % 5);
                    let len = (rand() % 38) as usize + 1;
                    let data = vec![(seq & 0xff) as u8; len];
                    let events = buf.push_data(seq, data, now);
                    record_events(events, &mut total_payload_bytes, &mut delivered);
                    // Keep generated sequence numbers near the delivered
                    // frontier so the sweep actually advances.
                    while delivered
                        .last()
                        .copied()
                        .is_some_and(|last| last >= next_seq)
                    {
                        next_seq = next_seq.max(delivered.last().unwrap() + 1);
                    }
                    if step % 29 == 0 {
                        next_seq = next_control.max(next_seq);
                    }
                }
                6..=8 => {
                    // Control slot ahead of data; processed immediately, but
                    // any DATA unblocked by the control slot is delivered.
                    let seq = next_control + (rand() % 4);
                    let events = buf.note_control(seq, now);
                    record_events(events, &mut total_payload_bytes, &mut delivered);
                    next_control += 1;
                }
                _ => {
                    let events = buf.poll(now);
                    record_events(events, &mut total_payload_bytes, &mut delivered);
                }
            }
            assert!(buf.buffered_packets() <= config.max_packets);
            assert!(buf.buffered_bytes() <= config.max_bytes);
            assert!(buf.pending_controls() <= MAX_TRACKED_CONTROL_SEQS);
            assert_eq!(
                buf.stats().bytes_delivered as usize,
                total_payload_bytes,
                "delivered byte accounting must match"
            );
            assert_eq!(
                buf.stats()
                    .peak_buffered_packets
                    .max(buf.buffered_packets()),
                buf.stats().peak_buffered_packets
            );
            assert_eq!(
                buf.stats().peak_buffered_bytes.max(buf.buffered_bytes()),
                buf.stats().peak_buffered_bytes
            );
        }
        assert!(!delivered.is_empty());
        assert!(buf.stats().data_delivered as usize == delivered.len());
        assert!(buf.stats().peak_buffered_packets <= config.max_packets);
        assert!(buf.stats().peak_buffered_bytes <= config.max_bytes);
    }

    /// Ten gaps in a row would otherwise wait ten timeouts.
    #[test]
    fn no_packet_waits_longer_than_the_maximum_hold() {
        let config = ReorderConfig {
            timeout_us: 5_000,
            max_hold_us: 12_000,
            ..ReorderConfig::default()
        };
        let mut buffer = ReorderBuffer::new(config).unwrap();
        buffer.push_data(0, payload(0, 1), 0);
        let mut arrived = BTreeMap::new();
        let mut last = Vec::new();
        for now in 0..60_000_u64 {
            let mut steps = Vec::new();
            if now % 100 == 0 && now < 20_000 {
                let seq = 2 + now / 50;
                arrived.insert(seq, now);
                steps.extend(buffer.push_data(seq, payload(1, 1), now));
            }
            if buffer.gap_deadline_us().is_some_and(|at| now >= at) {
                steps.extend(buffer.poll(now));
            }
            for step in steps {
                if let ReorderStep::Delivered(delivered) = step {
                    let held = now - arrived[&delivered.seq];
                    assert!(held <= 12_000, "seq {} held {held} us", delivered.seq);
                    last.push(delivered.seq);
                }
            }
        }
        assert_eq!(last, arrived.into_keys().collect::<Vec<_>>());
        assert_eq!(buffer.arrivals.len(), 0);
    }

    /// A late path may fill old gaps while newer packets are waiting.
    #[test]
    fn hold_limit_follows_the_oldest_waiting_packet() {
        let config = ReorderConfig {
            timeout_us: 5_000,
            max_hold_us: 7_000,
            ..ReorderConfig::default()
        };
        let mut buffer = ReorderBuffer::new(config).unwrap();
        buffer.push_data(0, payload(0, 1), 0);
        buffer.push_data(5, payload(5, 1), 0);
        buffer.push_data(1, payload(1, 1), 4_000);
        buffer.push_data(3, payload(3, 1), 4_500);
        // Seq 3 came 4,500 us after seq 5, so the wait grows to 5,625 us.
        assert_eq!(buffer.gap_deadline_us(), Some(5_625));
        let delivered: Vec<u64> = buffer
            .poll(5_625)
            .into_iter()
            .filter_map(|step| match step {
                ReorderStep::Delivered(delivered) => Some(delivered.seq),
                _ => None,
            })
            .collect();
        assert_eq!(delivered, [3, 5]);
        assert_eq!(buffer.gap_deadline_us(), None);
    }

    /// Feed packets that arrive `lag_us` after their successor and return the
    /// number that came too late.
    fn late_after(buffer: &mut ReorderBuffer, first: u64, count: u64, lag_us: u64) -> u64 {
        let before = buffer.stats().late_packets;
        for step in 0..count {
            let (seq, now) = (first + 2 * step, (first + 2 * step) * 50_000);
            buffer.push_data(seq + 1, payload(1, 1), now);
            if let Some(deadline) = buffer.gap_deadline_us()
                && deadline < now + lag_us
            {
                buffer.poll(deadline);
            }
            buffer.push_data(seq, payload(1, 1), now + lag_us);
        }
        buffer.stats().late_packets - before
    }

    #[test]
    fn the_wait_follows_the_observed_lag() {
        let mut buffer = ReorderBuffer::new(ReorderConfig::default()).unwrap();
        buffer.push_data(0, payload(0, 1), 0);
        assert_eq!(late_after(&mut buffer, 1, 20, 30_000), 1, "learns at once");
        assert_eq!(buffer.wait_us(), 37_500);
        assert_eq!(late_after(&mut buffer, 41, 20, 34_000), 0, "with a margin");
    }

    #[test]
    fn a_new_path_is_given_time_until_its_lag_is_known() {
        let mut buffer = ReorderBuffer::new(ReorderConfig::default()).unwrap();
        buffer.expect_new_path();
        buffer.push_data(0, payload(0, 1), 0);
        assert_eq!(buffer.wait_us(), NEW_PATH_WAIT_US);
        assert_eq!(late_after(&mut buffer, 1, 20, 30_000), 0);
        for seq in 41..NEW_PATH_PACKETS {
            buffer.push_data(seq, payload(1, 1), seq * 50_000);
        }
        assert_eq!(buffer.wait_us(), 37_500);

        let never = ReorderConfig {
            timeout_us: 0,
            ..ReorderConfig::default()
        };
        let mut buffer = ReorderBuffer::new(never).unwrap();
        buffer.expect_new_path();
        assert_eq!(buffer.wait_us(), 0);
    }

    #[test]
    fn a_lag_beyond_the_maximum_hold_is_not_waited_for() {
        let mut buffer = ReorderBuffer::new(ReorderConfig::default()).unwrap();
        buffer.push_data(0, payload(0, 1), 0);
        buffer.push_data(2, payload(2, 1), 1_000);
        buffer.poll(6_000);
        buffer.push_data(1, payload(1, 1), 1_000 + DEFAULT_REORDER_MAX_HOLD_US + 1);
        assert_eq!(buffer.stats().late_packets, 1);
        assert_eq!(buffer.wait_us(), DEFAULT_REORDER_TIMEOUT_US);
        // Even long after the packets that would have shown the lag.
        buffer.push_data(4, payload(4, 1), 9_000_000);
        buffer.poll(9_100_000);
        for seq in 5..400 {
            buffer.push_data(seq, payload(5, 1), 9_100_000 + seq * 1_000);
        }
        buffer.push_data(3, payload(3, 1), 9_600_000);
        assert_eq!(buffer.wait_us(), DEFAULT_REORDER_TIMEOUT_US);
    }

    #[test]
    fn the_margin_does_not_exceed_the_maximum_hold() {
        let mut buffer = ReorderBuffer::new(ReorderConfig::default()).unwrap();
        buffer.push_data(0, payload(0, 1), 0);
        buffer.push_data(2, payload(2, 1), 0);
        buffer.push_data(1, payload(1, 1), 190_000);
        assert_eq!(buffer.wait_us(), DEFAULT_REORDER_MAX_HOLD_US);
    }

    #[test]
    fn an_old_lag_is_forgotten_by_traffic_but_not_by_silence() {
        let mut buffer = ReorderBuffer::new(ReorderConfig::default()).unwrap();
        buffer.push_data(0, payload(0, 1), 0);
        late_after(&mut buffer, 1, 5, 30_000);
        let silence = 60_000_000;
        buffer.push_data(11, payload(1, 1), silence);
        assert_eq!(buffer.wait_us(), 37_500, "after a pause");
        for seq in 12..20_012 {
            buffer.push_data(seq, payload(1, 1), silence + seq * 1_000);
            if seq == 3_000 {
                assert_eq!(buffer.wait_us(), 37_500, "still known in the next period");
            }
        }
        assert_eq!(
            buffer.wait_us(),
            DEFAULT_REORDER_TIMEOUT_US,
            "after 20 s of order"
        );
    }

    #[test]
    fn the_record_of_arrivals_is_bounded() {
        let mut buffer = ReorderBuffer::new(ReorderConfig::default()).unwrap();
        for seq in 0..100_000 {
            buffer.push_data(seq, payload(1, 1), seq * 7);
        }
        assert!(buffer.frontier.len() <= 500, "{}", buffer.frontier.len());
    }

    #[test]
    fn every_gap_is_judged_by_the_packet_that_revealed_it() {
        let mut buffer = ReorderBuffer::new(ReorderConfig::default()).unwrap();
        buffer.push_data(0, payload(0, 1), 0);
        for seq in [2, 4, 6] {
            buffer.push_data(seq, payload(1, 1), seq * 1_000);
        }
        for revealed in [2_000, 4_000, 6_000] {
            let deadline = revealed + DEFAULT_REORDER_TIMEOUT_US;
            assert_eq!(buffer.gap_deadline_us(), Some(deadline));
            buffer.poll(deadline);
        }
        assert_eq!(buffer.gap_deadline_us(), None);
    }
}
