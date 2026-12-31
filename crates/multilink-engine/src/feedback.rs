//! PONG feedback tracking for one path (ADR-0034 semantics).

use std::collections::VecDeque;

use multilink_proto::{PathMetricsUpdate, Pong};

/// A minimum RTT is kept for at least this long, so that a longer route is
/// eventually accepted instead of being reported as queueing forever.
const MIN_RTT_WINDOW_US: u64 = 30_000_000;

/// The slowest answer is remembered for one to two of these windows.
const MAX_RTT_WINDOW_US: u64 = 30_000_000;

/// A PONG is accepted this long after its ping.
const MAX_PONG_AGE_US: u64 = 10_000_000;

/// PONGs that arrive in one burst say nothing about the delivery rate.
const MIN_RATE_INTERVAL_US: u64 = 50_000;

/// Outstanding heartbeat ping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PendingPing {
    pub ping_id: u64,
    pub sent_at_us: u64,
    pub path_id: u8,
}

/// Path feedback state derived from PING/PONG exchanges.
#[derive(Debug, Clone, Default)]
pub(crate) struct PathFeedback {
    /// Unanswered pings, oldest first.
    pending: VecDeque<PendingPing>,
    /// A PONG arrived since the last heartbeat.
    answered: bool,
    last_heartbeat_at_us: u64,
    /// No other path would take the traffic of this one.
    pub(crate) only_path: bool,
    loss_sample: Option<(u64, u64)>,
    rate_sample: Option<(u64, u64)>,
    current_min_rtt_us: Option<u64>,
    previous_min_rtt_us: Option<u64>,
    min_rtt_window_started_us: u64,
    current_max_rtt_us: u64,
    previous_max_rtt_us: u64,
    max_rtt_window_started_us: u64,
}

impl PathFeedback {
    pub(crate) fn on_ping_sent(&mut self, ping_id: u64, sent_at_us: u64, path_id: u8) {
        self.pending
            .retain(|ping| sent_at_us.saturating_sub(ping.sent_at_us) < MAX_PONG_AGE_US);
        self.pending.push_back(PendingPing {
            ping_id,
            sent_at_us,
            path_id,
        });
    }

    /// Start a new heartbeat interval. Returns whether a ping is waiting and
    /// nothing was answered in the interval that ends now.
    pub(crate) fn on_heartbeat(&mut self, now_us: u64) -> bool {
        self.last_heartbeat_at_us = now_us;
        !std::mem::take(&mut self.answered) && !self.pending.is_empty()
    }

    /// When the oldest unanswered ping was sent.
    pub(crate) fn waiting_since_us(&self) -> Option<u64> {
        self.pending.front().map(|ping| ping.sent_at_us)
    }

    /// The slowest answer of the last 30 to 60 s of answers.
    pub(crate) fn slowest_rtt_us(&self) -> u64 {
        self.current_max_rtt_us.max(self.previous_max_rtt_us)
    }

    fn note_slowest(&mut self, rtt_us: u64, now_us: u64) {
        if now_us.saturating_sub(self.max_rtt_window_started_us) >= MAX_RTT_WINDOW_US {
            self.previous_max_rtt_us = std::mem::take(&mut self.current_max_rtt_us);
            self.max_rtt_window_started_us = now_us;
        }
        self.current_max_rtt_us = self.current_max_rtt_us.max(rtt_us);
    }

    /// Forget the pings of a path that is no longer used.
    pub(crate) fn forget_pings(&mut self) {
        self.pending.clear();
        self.answered = false;
    }

    /// Record an RTT sample and return how far it is above the recent minimum.
    fn queue_delay_us(&mut self, rtt_us: u64, now_us: u64) -> u64 {
        if self.current_min_rtt_us.is_none()
            || now_us.saturating_sub(self.min_rtt_window_started_us) >= MIN_RTT_WINDOW_US
        {
            self.previous_min_rtt_us = self.current_min_rtt_us;
            self.current_min_rtt_us = None;
            self.min_rtt_window_started_us = now_us;
        }
        let current = self.current_min_rtt_us.unwrap_or(rtt_us).min(rtt_us);
        self.current_min_rtt_us = Some(current);
        let minimum = self.previous_min_rtt_us.unwrap_or(current).min(current);
        rtt_us - minimum
    }

    /// Process a PONG and return the scheduler metric update.
    ///
    /// A PONG from before the last heartbeat proves that the path answers, only
    /// slowly. It reports its RTT and nothing about speed, loss or queueing:
    /// those would mistake a sudden delay for an overload. The only path uses
    /// them all the same: a slow link may give no other answers (ADR-0058).
    /// RTT uses the client-side monotonic timestamp of the matching PING.
    /// Loss is interval loss from cumulative `(path_seq, rx_lost)` counters
    /// with a cumulative fallback on the first sample or counter reset.
    /// Delivery rate is sampled only when echoed `rx_bytes` increased;
    /// otherwise no rate sample is emitted (ADR-0034). Queue delay is the RTT
    /// above the recent minimum; the value echoed in the PONG is our own.
    pub(crate) fn on_pong(&mut self, pong: &Pong, now_us: u64) -> Option<(u64, PathMetricsUpdate)> {
        let index = self
            .pending
            .iter()
            .position(|ping| ping.ping_id == pong.ping_id)?;
        let pending = self.pending.drain(..=index).next_back()?;
        self.answered = true;
        let rtt_us = now_us.saturating_sub(pending.sent_at_us);
        self.note_slowest(rtt_us, now_us);
        if pending.sent_at_us < self.last_heartbeat_at_us && !self.only_path {
            let update = PathMetricsUpdate {
                path_id: pending.path_id,
                rtt_us: Some(rtt_us),
                loss_ppm: None,
                queue_delay_us: None,
                delivery_rate_bps: None,
            };
            return Some((rtt_us, update));
        }

        let loss_ppm = match self.loss_sample {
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
                if pong.path_seq == 0 {
                    0
                } else {
                    ((u128::from(pong.rx_lost) * 1_000_000) / u128::from(pong.path_seq))
                        .min(1_000_000) as u32
                }
            }
        };
        self.loss_sample = Some((pong.path_seq, pong.rx_lost));

        let delivery_rate_bps = match self.rate_sample {
            Some((previous_bytes, previous_at_us))
                if now_us.saturating_sub(previous_at_us) >= MIN_RATE_INTERVAL_US
                    && pong.rx_bytes > previous_bytes =>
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
        if self
            .rate_sample
            .is_none_or(|(_, at_us)| now_us.saturating_sub(at_us) >= MIN_RATE_INTERVAL_US)
        {
            self.rate_sample = Some((pong.rx_bytes, now_us));
        }

        let update = PathMetricsUpdate {
            path_id: pending.path_id,
            rtt_us: Some(rtt_us),
            loss_ppm: Some(loss_ppm),
            queue_delay_us: Some(self.queue_delay_us(rtt_us, now_us)),
            delivery_rate_bps,
        };
        Some((rtt_us, update))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pong(ping_id: u64, path_seq: u64, rx_bytes: u64, rx_lost: u64) -> Pong {
        Pong {
            ping_id,
            echo_time_us: 0,
            recv_time_us: 0,
            send_time_us: 0,
            path_seq,
            rx_bytes,
            rx_packets: 0,
            rx_lost,
            queue_delay_us: 0,
        }
    }

    #[test]
    fn matching_pong_produces_rtt_and_interval_loss() {
        let mut feedback = PathFeedback::default();
        feedback.on_ping_sent(7, 0, 3);
        let (rtt, update) = feedback
            .on_pong(&pong(7, 10, 1000, 1), 1_000_000)
            .expect("matching pong");
        assert_eq!(rtt, 1_000_000);
        assert_eq!(update.path_id, 3);
        assert_eq!(update.loss_ppm, Some(100_000));
        assert_eq!(update.delivery_rate_bps, None);

        feedback.on_ping_sent(8, 1_000_000, 3);
        let (_, update) = feedback
            .on_pong(&pong(8, 20, 1_001_000, 1), 2_000_000)
            .expect("second pong");
        assert_eq!(update.loss_ppm, Some(0));
        assert_eq!(update.delivery_rate_bps, Some(8_000_000));
    }

    #[test]
    fn idle_pongs_emit_no_rate_sample_and_counter_reset_falls_back() {
        let mut feedback = PathFeedback::default();
        feedback.on_ping_sent(1, 0, 0);
        let (_, update) = feedback.on_pong(&pong(1, 10, 1000, 1), 1_000_000).unwrap();
        assert_eq!(update.delivery_rate_bps, None);
        assert_eq!(update.loss_ppm, Some(100_000));

        feedback.on_ping_sent(2, 1_000_000, 0);
        let (_, update) = feedback.on_pong(&pong(2, 20, 1000, 1), 2_000_000).unwrap();
        assert_eq!(update.delivery_rate_bps, None);
        assert_eq!(update.loss_ppm, Some(0));

        feedback.on_ping_sent(3, 2_000_000, 0);
        let (_, update) = feedback.on_pong(&pong(3, 30, 2000, 2), 2_500_000).unwrap();
        assert_eq!(update.delivery_rate_bps, Some(16_000));
        assert_eq!(update.loss_ppm, Some(100_000));

        // Counter moved backwards (session reset): cumulative fallback applies.
        feedback.on_ping_sent(4, 3_000_000, 0);
        let (_, update) = feedback.on_pong(&pong(4, 4, 3000, 1), 3_000_000).unwrap();
        assert_eq!(update.loss_ppm, Some(250_000));
    }

    #[test]
    fn mismatched_or_unsolicited_pong_is_ignored() {
        let mut feedback = PathFeedback::default();
        assert!(feedback.on_pong(&pong(1, 1, 0, 0), 10).is_none());
        feedback.on_ping_sent(2, 0, 0);
        assert!(feedback.on_pong(&pong(1, 1, 0, 0), 10).is_none());
    }

    #[test]
    fn a_late_pong_counts_once_and_with_its_own_rtt() {
        let mut feedback = PathFeedback::default();
        feedback.on_ping_sent(1, 0, 0);
        feedback.on_ping_sent(2, 1_000_000, 0);
        assert!(feedback.on_heartbeat(1_000_000));
        let (rtt, update) = feedback.on_pong(&pong(1, 1, 0, 1), 1_200_000).unwrap();
        assert_eq!(rtt, 1_200_000);
        assert_eq!((update.loss_ppm, update.queue_delay_us), (None, None));
        assert!(feedback.on_pong(&pong(1, 1, 0, 0), 1_200_001).is_none());
        // Ping 2 is still waiting, but the path answered in this interval.
        assert!(!feedback.on_heartbeat(2_000_000));
        assert!(feedback.on_heartbeat(3_000_000));
        // Far too old to be an answer.
        feedback.on_ping_sent(3, 11_000_000, 0);
        assert!(feedback.on_pong(&pong(2, 2, 0, 0), 11_000_001).is_none());
    }

    #[test]
    fn a_burst_of_pongs_gives_no_delivery_rate() {
        let mut feedback = PathFeedback::default();
        for id in 1..=3 {
            feedback.on_ping_sent(id, id * 100_000, 0);
        }
        feedback.on_pong(&pong(1, 1, 1_000, 0), 1_000_000).unwrap();
        let (_, burst) = feedback.on_pong(&pong(2, 2, 9_000, 0), 1_000_500).unwrap();
        assert_eq!(burst.delivery_rate_bps, None);
        let (_, later) = feedback.on_pong(&pong(3, 3, 26_000, 0), 1_100_000).unwrap();
        assert_eq!(later.delivery_rate_bps, Some(2_000_000));
    }
}
