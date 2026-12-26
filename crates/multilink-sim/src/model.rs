//! Simulated path model: outage windows, bandwidth serialization, jitter,
//! loss, reordering, duplication and MTU enforcement without fragmentation.

use crate::rng::Rng;

/// IPv4 + UDP header bytes added around a MultiLink datagram on an IPv4 path.
pub const IPV4_UDP_OVERHEAD: usize = 20 + 8;
/// MultiLink protocol header bytes around a DATA payload:
/// prefix (4) + clear header (16) + inner header (14) + AEAD tag (16).
pub const PROTOCOL_OVERHEAD: usize = 4 + 16 + 14 + 16;
/// Total IPv4 path overhead over inner payload bytes.
pub const IPV4_TUNNEL_OVERHEAD: usize = PROTOCOL_OVERHEAD + IPV4_UDP_OVERHEAD;

/// Half-open virtual-time interval `[start_us, end_us)` where a path is down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutageWindow {
    /// Inclusive start.
    pub start_us: u64,
    /// Exclusive end.
    pub end_us: u64,
}

impl OutageWindow {
    /// Construct an outage window.
    pub const fn new(start_us: u64, end_us: u64) -> Self {
        Self { start_us, end_us }
    }

    /// Whether `now_us` is inside this outage.
    pub const fn contains(&self, now_us: u64) -> bool {
        now_us >= self.start_us && now_us < self.end_us
    }
}

/// Static description of one simulated path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathSpec {
    /// Path id 0..=7.
    pub id: u8,
    /// Capacity used by both the scheduler and the path serialization model,
    /// expressed as inner payload bits per second.
    pub capacity_bps: u64,
    /// Base RTT reported to the scheduler.
    pub rtt_us: u64,
    /// One-way propagation delay (defaults to half of `rtt_us`).
    pub one_way_delay_us: u64,
    /// Additive positive jitter upper bound; 0 disables jitter.
    pub jitter_us: u64,
    /// Random loss probability in ppm.
    pub loss_ppm: u32,
    /// Reordering probability in ppm (adds `reorder_delay_us`).
    pub reorder_ppm: u32,
    /// Extra delay applied to reordered packets.
    pub reorder_delay_us: u64,
    /// Duplicate/replay copy probability in ppm.
    pub duplicate_ppm: u32,
    /// Delay of duplicate copies relative to the original arrival.
    pub duplicate_delay_us: u64,
    /// Outer IPv4 path MTU in bytes.
    pub mtu: u16,
    /// Backup flag passed to the scheduler.
    pub backup: bool,
    /// Outage windows where traffic is dropped.
    pub outages: Vec<OutageWindow>,
}

impl PathSpec {
    /// Simple path with defaults (no jitter/loss/reorder/duplicates, MTU 1500).
    pub fn new(id: u8, capacity_bps: u64, rtt_us: u64) -> Self {
        Self {
            id,
            capacity_bps,
            rtt_us,
            one_way_delay_us: rtt_us / 2,
            jitter_us: 0,
            loss_ppm: 0,
            reorder_ppm: 0,
            reorder_delay_us: 0,
            duplicate_ppm: 0,
            duplicate_delay_us: 500,
            mtu: 1500,
            backup: false,
            outages: Vec::new(),
        }
    }

    /// Set one-way delay directly instead of deriving it from RTT.
    pub const fn with_one_way_delay(mut self, one_way_delay_us: u64) -> Self {
        self.one_way_delay_us = one_way_delay_us;
        self
    }

    /// Set additive jitter.
    pub const fn with_jitter(mut self, jitter_us: u64) -> Self {
        self.jitter_us = jitter_us;
        self
    }

    /// Set random loss.
    pub const fn with_loss_ppm(mut self, loss_ppm: u32) -> Self {
        self.loss_ppm = loss_ppm;
        self
    }

    /// Set reordering probability and extra delay.
    pub const fn with_reorder(mut self, reorder_ppm: u32, reorder_delay_us: u64) -> Self {
        self.reorder_ppm = reorder_ppm;
        self.reorder_delay_us = reorder_delay_us;
        self
    }

    /// Set duplicate/replay copy probability and delay.
    pub const fn with_duplicates(mut self, duplicate_ppm: u32, duplicate_delay_us: u64) -> Self {
        self.duplicate_ppm = duplicate_ppm;
        self.duplicate_delay_us = duplicate_delay_us;
        self
    }

    /// Set outer IPv4 path MTU.
    pub const fn with_mtu(mut self, mtu: u16) -> Self {
        self.mtu = mtu;
        self
    }

    /// Mark the path as a scheduler backup.
    pub const fn with_backup(mut self, backup: bool) -> Self {
        self.backup = backup;
        self
    }

    /// Set outage windows.
    pub fn with_outages(mut self, outages: Vec<OutageWindow>) -> Self {
        self.outages = outages;
        self
    }

    /// Effective inner payload MTU on this path over IPv4+UDP.
    pub const fn effective_inner_mtu(&self) -> usize {
        (self.mtu as usize).saturating_sub(IPV4_TUNNEL_OVERHEAD)
    }

    /// Whether the path is inside an outage at `now_us`.
    pub fn is_down(&self, now_us: u64) -> bool {
        self.outages.iter().any(|window| window.contains(now_us))
    }
}

/// Packet category used for accounting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PacketKind {
    /// Data-plane payload subject to scheduler and overhead accounting.
    Data,
    /// Control packet (PING/PONG/PATH_HELLO/PATH_ACK).
    Control,
    /// Deliberately oversized probe used to prove drop-without-fragmentation.
    Probe,
}

/// Why the path model dropped a packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathDropReason {
    /// Transmitted inside an outage window.
    Outage,
    /// Random loss decision.
    Loss,
    /// Outer IPv4 datagram exceeds the path MTU; never fragmented.
    Oversize,
}

/// One scheduled arrival emitted by the path model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathArrival {
    /// Virtual arrival time.
    pub at_us: u64,
    /// True for an injected duplicate/replay copy.
    pub copy: bool,
}

/// Result of offering one datagram to a path during `now_us`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathEnqueueResult {
    /// Accepted for arrival(s).
    Scheduled(Vec<PathArrival>),
    /// Dropped at the sender side.
    Dropped(PathDropReason),
}

/// Path counters accumulated by the model.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathModelStats {
    /// Original DATA transmissions accepted by the model.
    pub data_tx_packets: u64,
    /// Inner DATA payload bytes of those transmissions.
    pub data_tx_bytes: u64,
    /// Original control transmissions accepted by the model.
    pub control_tx_packets: u64,
    /// Inner control payload bytes.
    pub control_tx_bytes: u64,
    /// Outage drops across all packet kinds.
    pub dropped_outage: u64,
    /// Random-loss drops across all packet kinds.
    pub dropped_loss: u64,
    /// Oversize drops (including probes).
    pub dropped_oversize: u64,
    /// Packets that received extra reorder delay.
    pub reordered_packets: u64,
    /// Extra duplicate/replay copies scheduled.
    pub duplicate_copies: u64,
    /// Highest serialization queue delay observed.
    pub max_queue_delay_us: u64,
}

/// Mutable simulated path state.
#[derive(Debug, Clone)]
pub struct PathModel {
    /// Static path specification.
    pub spec: PathSpec,
    /// Virtual time when the serialization server becomes free.
    next_free_us: u64,
    /// Queue delay of the most recent accepted transmission.
    last_queue_delay_us: u64,
    stats: PathModelStats,
}

impl PathModel {
    /// Create a path model from its specification.
    pub fn new(spec: PathSpec) -> Self {
        Self {
            spec,
            next_free_us: 0,
            last_queue_delay_us: 0,
            stats: PathModelStats::default(),
        }
    }

    /// Counters for this path.
    pub const fn stats(&self) -> &PathModelStats {
        &self.stats
    }

    /// Serialization queue delay of the most recently accepted packet.
    pub const fn last_queue_delay_us(&self) -> u64 {
        self.last_queue_delay_us
    }

    /// Whether the path is down at `now_us`.
    pub fn is_down(&self, now_us: u64) -> bool {
        self.spec.is_down(now_us)
    }

    /// Offer one outer datagram of `datagram_len` bytes carrying `inner_len`
    /// payload bytes at virtual time `now_us`.
    ///
    /// Bandwidth is modeled on inner payload bytes so the path capacity matches
    /// the scheduler capacity; header overhead is accounted and reported
    /// separately. Loss, jitter, reordering and duplication are seeded.
    pub fn enqueue(
        &mut self,
        now_us: u64,
        datagram_len: usize,
        inner_len: usize,
        kind: PacketKind,
        rng: &mut Rng,
    ) -> PathEnqueueResult {
        let wire_len = datagram_len + IPV4_UDP_OVERHEAD;
        if wire_len > self.spec.mtu as usize {
            self.stats.dropped_oversize += 1;
            return PathEnqueueResult::Dropped(PathDropReason::Oversize);
        }
        if self.is_down(now_us) {
            self.stats.dropped_outage += 1;
            return PathEnqueueResult::Dropped(PathDropReason::Outage);
        }
        if rng.chance_ppm(self.spec.loss_ppm) {
            self.stats.dropped_loss += 1;
            return PathEnqueueResult::Dropped(PathDropReason::Loss);
        }

        // FIFO serialization server.
        let start_us = now_us.max(self.next_free_us);
        let queue_delay_us = start_us - now_us;
        // bits / (bits per second) seconds -> microseconds:
        // inner_len * 8 * 1_000_000 / capacity_bps
        let service_us = if self.spec.capacity_bps == 0 {
            0
        } else {
            let numerator = (inner_len as u128) * 8 * 1_000_000;
            let denominator = u128::from(self.spec.capacity_bps);
            numerator.div_ceil(denominator) as u64
        };
        // service_us cannot be negative; guard against zero-length payloads.
        let service_us = service_us.max(1);
        let finish_us = start_us.saturating_add(service_us);
        self.next_free_us = finish_us;
        self.last_queue_delay_us = queue_delay_us;
        self.stats.max_queue_delay_us = self.stats.max_queue_delay_us.max(queue_delay_us);

        match kind {
            PacketKind::Data => {
                self.stats.data_tx_packets += 1;
                self.stats.data_tx_bytes += inner_len as u64;
            }
            PacketKind::Control => {
                self.stats.control_tx_packets += 1;
                self.stats.control_tx_bytes += inner_len as u64;
            }
            PacketKind::Probe => {}
        }

        let jitter_us = if self.spec.jitter_us == 0 {
            0
        } else {
            rng.range_inclusive(0, self.spec.jitter_us)
        };
        let mut delay_us = self.spec.one_way_delay_us.saturating_add(jitter_us);
        if rng.chance_ppm(self.spec.reorder_ppm) {
            delay_us = delay_us.saturating_add(self.spec.reorder_delay_us);
            self.stats.reordered_packets += 1;
        }
        let at_us = finish_us.saturating_add(delay_us);
        let mut arrivals = vec![PathArrival { at_us, copy: false }];
        if rng.chance_ppm(self.spec.duplicate_ppm) {
            self.stats.duplicate_copies += 1;
            arrivals.push(PathArrival {
                at_us: at_us.saturating_add(self.spec.duplicate_delay_us),
                copy: true,
            });
        }
        PathEnqueueResult::Scheduled(arrivals)
    }
}
