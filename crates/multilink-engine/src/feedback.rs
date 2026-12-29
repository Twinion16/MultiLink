//! PONG feedback tracking for one path (ADR-0034 semantics).

use multilink_proto::{PathMetricsUpdate, Pong};

/// A minimum RTT is kept for at least this long, so that a longer route is
/// eventually accepted instead of being reported as queueing forever.
const MIN_RTT_WINDOW_US: u64 = 30_000_000;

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
    pending_ping: Option<PendingPing>,
    loss_sample: Option<(u64, u64)>,
    rate_sample: Option<(u64, u64)>,
    current_min_rtt_us: Option<u64>,
    previous_min_rtt_us: Option<u64>,
    min_rtt_window_started_us: u64,
}

impl PathFeedback {
    pub(crate) fn on_ping_sent(&mut self, ping_id: u64, sent_at_us: u64, path_id: u8) {
        self.pending_ping = Some(PendingPing {
            ping_id,
            sent_at_us,
            path_id,
        });
    }

    /// Clear a pending ping after a missed heartbeat.
    pub(crate) fn on_heartbeat_miss(&mut self) {
        self.pending_ping = None;
    }

    pub(crate) fn pending_ping(&self) -> Option<PendingPing> {
        self.pending_ping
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

    /// Process a matching PONG and return the scheduler metric update.
    ///
    /// RTT uses the client-side monotonic timestamp of the matching PING.
    /// Loss is interval loss from cumulative `(path_seq, rx_lost)` counters
    /// with a cumulative fallback on the first sample or counter reset.
    /// Delivery rate is sampled only when echoed `rx_bytes` increased;
    /// otherwise no rate sample is emitted (ADR-0034). Queue delay is the RTT
    /// above the recent minimum; the value echoed in the PONG is our own.
    pub(crate) fn on_pong(&mut self, pong: &Pong, now_us: u64) -> Option<(u64, PathMetricsUpdate)> {
        let pending = self.pending_ping?;
        if pending.ping_id != pong.ping_id {
            return None;
        }
        self.pending_ping = None;
        let rtt_us = now_us.saturating_sub(pending.sent_at_us);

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
        self.rate_sample = Some((pong.rx_bytes, now_us));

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
}
