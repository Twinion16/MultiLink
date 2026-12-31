use super::*;

fn scheduler(policy: SchedulingPolicy) -> PathScheduler {
    PathScheduler::new(SchedulerConfig::with_policy(policy)).expect("valid config")
}

fn add_path(sched: &mut PathScheduler, id: u8, capacity_bps: u64, base_rtt_us: u64) {
    sched
        .register_path(PathConfig::new(id, capacity_bps, base_rtt_us), 0)
        .expect("register path");
}

fn add_backup(sched: &mut PathScheduler, id: u8, capacity_bps: u64, base_rtt_us: u64) {
    sched
        .register_path(PathConfig::backup(id, capacity_bps, base_rtt_us), 0)
        .expect("register backup");
}

fn packet(tag: u8, len: usize) -> Vec<u8> {
    vec![tag; len]
}

fn submitted(sched: &mut PathScheduler, tag: u8, len: usize, now_us: u64) -> ScheduleResult {
    sched.submit(packet(tag, len), now_us)
}

fn expect_sent(result: &ScheduleResult) -> (Vec<u8>, Vec<u8>) {
    match &result.outcome {
        ScheduleOutcome::Sent { packet, path_ids } => (packet.clone(), path_ids.clone()),
        other => panic!("expected Sent, got {other:?}"),
    }
}

fn expect_path(result: &ScheduleResult) -> u8 {
    let (_, paths) = expect_sent(result);
    assert_eq!(paths.len(), 1, "expected exactly one path");
    paths[0]
}

fn expect_queued(result: &ScheduleResult, reason: DeferReason) -> usize {
    match result.outcome {
        ScheduleOutcome::Queued { len, reason: got } => {
            assert_eq!(got, reason);
            len
        }
        ref other => panic!("expected Queued({reason:?}), got {other:?}"),
    }
}

fn xorshift(state: &mut u64) -> u64 {
    *state ^= *state >> 12;
    *state ^= *state << 25;
    *state ^= *state >> 27;
    state.wrapping_mul(0x2545_F491_4F6C_DD1D)
}

#[test]
fn config_registration_and_policy_helpers() {
    let mut config = SchedulerConfig::default();
    config.validate().unwrap();
    for policy in [
        SchedulingPolicy::Balanced,
        SchedulingPolicy::Throughput,
        SchedulingPolicy::Latency,
        SchedulingPolicy::Failover,
        SchedulingPolicy::Redundant,
    ] {
        assert_eq!(SchedulingPolicy::parse(policy.as_str()), Some(policy));
        assert_eq!(format!("{policy}"), policy.as_str());
    }
    assert_eq!(SchedulingPolicy::parse("unknown"), None);

    let mut invalid = config.clone();
    invalid.redundant_copies = 1;
    assert_eq!(
        invalid.validate(),
        Err(SchedulerError::InvalidRedundantCopies(1))
    );
    invalid.redundant_copies = 9;
    assert_eq!(
        invalid.validate(),
        Err(SchedulerError::InvalidRedundantCopies(9))
    );
    let mut invalid = config.clone();
    invalid.queue_max_packets = 0;
    assert_eq!(invalid.validate(), Err(SchedulerError::ZeroQueuePackets));
    let mut invalid = config.clone();
    invalid.queue_max_bytes = 0;
    assert_eq!(invalid.validate(), Err(SchedulerError::ZeroQueueBytes));
    let mut invalid = config.clone();
    invalid.mss_bytes = 0;
    assert_eq!(invalid.validate(), Err(SchedulerError::ZeroMss));
    let mut invalid = config.clone();
    invalid.min_rate_bps = 0;
    assert_eq!(invalid.validate(), Err(SchedulerError::ZeroMinRate));
    assert!(PathScheduler::new(invalid).is_err());

    config.policy = SchedulingPolicy::Balanced;
    let mut sched = PathScheduler::new(config).unwrap();
    assert_eq!(sched.path_count(), 0);
    assert_eq!(
        sched.register_path(PathConfig::new(8, 1_000_000, 1_000), 0),
        Err(SchedulerError::InvalidPathId(8))
    );
    assert_eq!(
        sched.register_path(PathConfig::new(1, 0, 1_000), 0),
        Err(SchedulerError::ZeroBandwidth(1))
    );
    assert_eq!(
        sched.register_path(PathConfig::new(2, 1_000_000, 0), 0),
        Err(SchedulerError::ZeroBaseRtt(2))
    );
    sched
        .register_path(PathConfig::new(1, 1_000_000, 1_000), 0)
        .unwrap();
    assert_eq!(
        sched.register_path(PathConfig::new(1, 2_000_000, 1_000), 0),
        Err(SchedulerError::DuplicatePath(1))
    );
    assert_eq!(sched.path_count(), 1);
    assert_eq!(sched.health(1), Some(HealthState::Ready));
    assert_eq!(sched.health(0), None);
    assert_eq!(
        sched.release_in_flight(0, 10),
        Err(SchedulerError::UnknownPath(0))
    );
    assert_eq!(
        sched.release_in_flight(8, 10),
        Err(SchedulerError::InvalidPathId(8))
    );
    assert_eq!(sched.remove_path(0), Err(SchedulerError::UnknownPath(0)));
    assert_eq!(sched.remove_path(8), Err(SchedulerError::InvalidPathId(8)));
    sched.remove_path(1).unwrap();
    assert_eq!(sched.path_count(), 0);

    // All eight path ids can be registered.
    for id in 0..MAX_PATHS as u8 {
        sched
            .register_path(PathConfig::new(id, 1_000_000, 1_000), 0)
            .unwrap();
    }
    assert_eq!(sched.path_count(), MAX_PATHS);
    assert_eq!(
        sched.register_path(PathConfig::new(0, 1_000_000, 1_000), 0),
        Err(SchedulerError::DuplicatePath(0))
    );
}

#[test]
fn balanced_wdrr_alternates_and_tracks_capacity_ratio() {
    // Equal paths alternate strictly.
    let mut equal = scheduler(SchedulingPolicy::Balanced);
    add_path(&mut equal, 0, 1_000_000_000, 1_000);
    add_path(&mut equal, 1, 1_000_000_000, 1_000);
    let mut equal_paths = Vec::new();
    for tag in 0..60u8 {
        let result = submitted(&mut equal, tag, 1_000, 0);
        equal_paths.push(expect_path(&result));
    }
    assert_eq!(equal_paths.iter().filter(|&&p| p == 0).count(), 30);
    assert_eq!(equal_paths.iter().filter(|&&p| p == 1).count(), 30);
    for pair in equal_paths.windows(2) {
        assert_ne!(pair[0], pair[1], "equal paths should alternate");
    }
    let stats = equal.stats();
    assert_eq!(stats.packets_sent, 60);
    assert_eq!(stats.bytes_sent, 60_000);
    assert_eq!(stats.copies_sent, 60);
    assert_eq!(stats.copy_bytes_sent, 60_000);
    assert_eq!(stats.redundant_dispatches, 0);
    assert_eq!(stats.packets_queued, 0);
    let snaps = equal.snapshots(0);
    assert_eq!(snaps[0].scheduled_packets, 30);
    assert_eq!(snaps[1].scheduled_packets, 30);
    assert_eq!(snaps[0].scheduled_bytes, 30_000);
    assert_eq!(snaps[1].scheduled_bytes, 30_000);
    assert_eq!(snaps[0].inflight_bytes, 30_000);
    assert_eq!(snaps[1].inflight_bytes, 30_000);

    // 2:1 capacities produce roughly 2:1 packet shares.
    let mut weighted = scheduler(SchedulingPolicy::Balanced);
    add_path(&mut weighted, 0, 2_000_000_000, 1_000);
    add_path(&mut weighted, 1, 1_000_000_000, 1_000);
    let mut counts = [0u32; 2];
    for tag in 0..300u16 {
        let result = submitted(&mut weighted, (tag & 0xff) as u8, 1_000, 0);
        let path = expect_path(&result);
        counts[path as usize] += 1;
    }
    assert_eq!(counts[0] + counts[1], 300);
    assert!(
        (195..=205).contains(&counts[0]),
        "high-capacity path share {counts:?}"
    );
    assert!(
        (95..=105).contains(&counts[1]),
        "low-capacity path share {counts:?}"
    );
    let stats = weighted.stats();
    assert_eq!(stats.packets_sent, 300);
    assert_eq!(stats.packets_queued, 0);
    let snaps = weighted.snapshots(0);
    assert_eq!(snaps[0].scheduled_packets, counts[0] as u64);
    assert_eq!(snaps[1].scheduled_packets, counts[1] as u64);
}

#[test]
fn token_bucket_paces_and_refills_without_exceeding_capacity() {
    let mut sched = scheduler(SchedulingPolicy::Balanced);
    // 8 Mbit/s, 10 ms RTT: BDP = 10,000 bytes; bucket = 10,000 bytes.
    add_path(&mut sched, 0, 8_000_000, 10_000);
    let start = 10_000_000u64;
    // An idle path refills only up to its bucket capacity.
    let snap = sched.path_snapshot(0, start).unwrap();
    assert_eq!(snap.token_capacity_bytes, 10_000);
    assert_eq!(snap.tokens_bytes, 10_000);
    assert_eq!(snap.inflight_cap_bytes, 20_000);
    assert_eq!(snap.deficit_bytes, 0);

    for tag in 0..12u8 {
        let result = submitted(&mut sched, tag, 1_000, start);
        match &result.outcome {
            ScheduleOutcome::Sent { path_ids, .. } => {
                assert_eq!(path_ids.as_slice(), &[0]);
                assert_eq!(result.queue_packets, 0);
            }
            ScheduleOutcome::Queued { len, reason } => {
                assert_eq!(*len, 1_000);
                if tag == 10 {
                    assert_eq!(*reason, DeferReason::PacingOrInFlight);
                    assert_eq!(result.queue_packets, 1);
                } else {
                    assert_eq!(*reason, DeferReason::BehindQueuedPacket);
                    assert_eq!(result.queue_packets, 2);
                }
                assert!(!result.dropped_oldest);
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    let snap = sched.path_snapshot(0, start).unwrap();
    assert_eq!(snap.tokens_bytes, 0);
    assert_eq!(snap.inflight_bytes, 10_000);
    assert_eq!(snap.scheduled_packets, 10);

    // Half a millisecond refills only 500 bytes: not enough for 1000.
    assert!(sched.poll(start + 500).is_empty());
    assert_eq!(sched.queue_len(), 2);
    // One millisecond refills the full 1000 bytes.
    let drained = sched.poll(start + 1_000);
    assert_eq!(drained.len(), 1);
    let (payload, paths) = expect_sent(&drained[0]);
    assert_eq!(payload, packet(10, 1_000));
    assert_eq!(paths, vec![0]);
    assert_eq!(drained[0].queue_packets, 1);
    let snap = sched.path_snapshot(0, start + 1_000).unwrap();
    assert_eq!(snap.tokens_bytes, 0);
    assert_eq!(snap.inflight_bytes, 11_000);

    let drained = sched.poll(start + 2_000);
    assert_eq!(drained.len(), 1);
    let (payload, _) = expect_sent(&drained[0]);
    assert_eq!(payload, packet(11, 1_000));
    assert_eq!(sched.queue_len(), 0);
    assert_eq!(sched.queue_bytes(), 0);

    let stats = sched.stats();
    assert_eq!(stats.packets_submitted, 12);
    assert_eq!(stats.packets_sent, 12);
    assert_eq!(stats.bytes_sent, 12_000);
    assert_eq!(stats.packets_queued, 2);
    assert_eq!(stats.packets_dequeued, 2);
    assert_eq!(stats.queue_peak_packets, 2);
    assert_eq!(stats.queue_peak_bytes, 2_000);
    assert_eq!(stats.queue_dropped_packets, 0);
    let snap = sched.path_snapshot(0, start + 2_000).unwrap();
    assert_eq!(snap.scheduled_packets, 12);
    assert_eq!(snap.scheduled_bytes, 12_000);
    assert_eq!(snap.inflight_bytes, 12_000);
}

#[test]
fn inflight_cap_blocks_dispatch_until_bytes_are_released() {
    let mut sched = scheduler(SchedulingPolicy::Balanced);
    // 8 Mbit/s, 10 ms RTT: BDP = 10,000 bytes, in-flight cap = 20,000.
    add_path(&mut sched, 0, 8_000_000, 10_000);
    for tag in 0..10u8 {
        expect_path(&submitted(&mut sched, tag, 1_000, 0));
    }
    // Refill and send another 10: in-flight reaches the 20,000 cap.
    for tag in 10..20u8 {
        expect_path(&submitted(&mut sched, tag, 1_000, 10_000));
    }
    let snap = sched.path_snapshot(0, 10_000).unwrap();
    assert_eq!(snap.inflight_bytes, 20_000);
    assert_eq!(snap.inflight_cap_bytes, 20_000);
    assert_eq!(snap.tokens_bytes, 0);

    // Wait for another bucket refill; the cap still blocks new dispatch.
    let at = 20_000;
    let queued = submitted(&mut sched, 20, 1_000, at);
    expect_queued(&queued, DeferReason::PacingOrInFlight);
    assert_eq!(queued.queue_packets, 1);
    let snap = sched.path_snapshot(0, at).unwrap();
    assert_eq!(snap.tokens_bytes, 10_000);
    assert!(sched.poll(at).is_empty());
    assert_eq!(sched.queue_len(), 1);

    // Releasing 500 bytes is not enough headroom for another 1000 bytes.
    sched.release_in_flight(0, 500).unwrap();
    assert!(sched.poll(at).is_empty());
    let snap = sched.path_snapshot(0, at).unwrap();
    assert_eq!(snap.inflight_bytes, 19_500);
    assert!(snap.inflight_bytes <= snap.inflight_cap_bytes);

    // Releasing another 500 frees exactly one packet slot.
    sched.release_in_flight(0, 500).unwrap();
    let drained = sched.poll(at);
    assert_eq!(drained.len(), 1);
    let (payload, paths) = expect_sent(&drained[0]);
    assert_eq!(payload, packet(20, 1_000));
    assert_eq!(paths, vec![0]);
    let snap = sched.path_snapshot(0, at).unwrap();
    assert_eq!(snap.inflight_bytes, 20_000);
    assert_eq!(snap.tokens_bytes, 9_000);
    assert_eq!(snap.inflight_bytes, snap.inflight_cap_bytes);
    assert_eq!(sched.stats().inflight_released_bytes, 1_000);

    // Saturating release accounting: over-release does not underflow.
    sched.release_in_flight(0, 25_000).unwrap();
    sched.release_in_flight(0, 1_000).unwrap();
    let snap = sched.path_snapshot(0, at).unwrap();
    assert_eq!(snap.inflight_bytes, 0);
    assert_eq!(sched.stats().inflight_released_bytes, 21_000);
    assert_eq!(sched.stats().packets_sent, 21);
    assert_eq!(sched.stats().packets_queued, 1);
    assert_eq!(sched.stats().packets_dequeued, 1);
}

#[test]
fn heartbeat_transitions_backup_usage_and_recovery() {
    let mut sched = scheduler(SchedulingPolicy::Balanced);
    add_path(&mut sched, 0, 1_000_000_000, 1_000);
    add_path(&mut sched, 1, 1_000_000_000, 1_000);
    add_backup(&mut sched, 2, 1_000_000_000, 1_000);
    // Primary 0 is preferred; backup 2 is unused while any primary is active.
    for tag in 0..4u8 {
        assert_ne!(expect_path(&submitted(&mut sched, tag, 1_000, 0)), 2);
    }
    assert_eq!(
        sched.record_heartbeat_miss(0, 0).unwrap(),
        HealthState::Ready
    );
    assert_eq!(
        sched.record_heartbeat_miss(0, 0).unwrap(),
        HealthState::Suspect
    );
    assert_eq!(expect_path(&submitted(&mut sched, 4, 1_000, 0)), 1);
    assert_eq!(
        sched.record_heartbeat_miss(0, 0).unwrap(),
        HealthState::Dead
    );
    assert_eq!(
        sched.record_heartbeat_miss(0, 0).unwrap(),
        HealthState::Dead
    );

    assert_eq!(
        sched.record_heartbeat_miss(1, 0).unwrap(),
        HealthState::Ready
    );
    assert_eq!(
        sched.record_heartbeat_miss(1, 0).unwrap(),
        HealthState::Suspect
    );
    // No primary is schedulable now, so the backup path is used.
    assert_eq!(expect_path(&submitted(&mut sched, 5, 1_000, 0)), 2);
    assert_eq!(
        sched.record_heartbeat_miss(1, 0).unwrap(),
        HealthState::Dead
    );

    // One success on a Dead path is not enough to recover.
    assert_eq!(
        sched.record_heartbeat_success(0, 0).unwrap(),
        HealthState::Dead
    );
    assert_eq!(expect_path(&submitted(&mut sched, 6, 1_000, 0)), 2);
    assert_eq!(
        sched.record_heartbeat_success(0, 0).unwrap(),
        HealthState::Ready
    );
    // Recovery re-enables the primary and disables the backup again.
    assert_eq!(expect_path(&submitted(&mut sched, 7, 1_000, 0)), 0);

    // Suspect recovers after two consecutive successes; a miss between
    // successes resets the success counter.
    add_path(&mut sched, 3, 1_000_000_000, 1_000);
    assert_eq!(
        sched.record_heartbeat_miss(3, 0).unwrap(),
        HealthState::Ready
    );
    assert_eq!(
        sched.record_heartbeat_miss(3, 0).unwrap(),
        HealthState::Suspect
    );
    assert_eq!(
        sched.record_heartbeat_success(3, 0).unwrap(),
        HealthState::Suspect
    );
    assert_eq!(
        sched.record_heartbeat_miss(3, 0).unwrap(),
        HealthState::Suspect
    );
    assert_eq!(
        sched.record_heartbeat_success(3, 0).unwrap(),
        HealthState::Suspect
    );
    assert_eq!(
        sched.record_heartbeat_success(3, 0).unwrap(),
        HealthState::Ready
    );
    let snap3 = sched.path_snapshot(3, 0).unwrap();
    assert_eq!(snap3.heartbeat_misses, 0);
    assert_eq!(snap3.heartbeat_successes, 2);
    assert_eq!(
        sched.record_heartbeat_miss(3, 0).unwrap(),
        HealthState::Ready
    );
    let snap3 = sched.path_snapshot(3, 0).unwrap();
    assert_eq!(snap3.heartbeat_misses, 1);
    assert_eq!(snap3.heartbeat_successes, 0);

    let stats = sched.stats();
    assert_eq!(stats.packets_sent, 8);
    assert_eq!(sched.path_snapshot(2, 0).unwrap().scheduled_packets, 2);
    assert_eq!(
        sched.record_heartbeat_miss(8, 0),
        Err(SchedulerError::InvalidPathId(8))
    );
    assert_eq!(
        sched.record_heartbeat_miss(7, 0),
        Err(SchedulerError::UnknownPath(7))
    );
    assert_eq!(
        sched.record_heartbeat_success(7, 0),
        Err(SchedulerError::UnknownPath(7))
    );
}

#[test]
fn backup_stays_excluded_while_primary_is_active_but_congested() {
    let mut sched = scheduler(SchedulingPolicy::Balanced);
    add_path(&mut sched, 0, 8_000_000, 10_000);
    add_backup(&mut sched, 1, 8_000_000, 10_000);
    for tag in 0..10u8 {
        assert_eq!(expect_path(&submitted(&mut sched, tag, 1_000, 0)), 0);
    }
    // Primary token bucket is empty; backup is healthy but must not be
    // used while the primary is Ready.
    let queued = submitted(&mut sched, 10, 1_000, 0);
    assert_eq!(queued.queue_packets, 1);
    expect_queued(&queued, DeferReason::PacingOrInFlight);
    assert_eq!(sched.path_snapshot(1, 0).unwrap().scheduled_packets, 0);
    assert!(sched.poll(0).is_empty());

    // Once the primary becomes Suspect, the queued packet drains through
    // the backup path.
    sched.record_heartbeat_miss(0, 0).unwrap();
    assert_eq!(
        sched.record_heartbeat_miss(0, 0).unwrap(),
        HealthState::Suspect
    );
    let drained = sched.poll(0);
    assert_eq!(drained.len(), 1);
    let (payload, paths) = expect_sent(&drained[0]);
    assert_eq!(payload, packet(10, 1_000));
    assert_eq!(paths, vec![1]);
    assert_eq!(sched.path_snapshot(1, 0).unwrap().scheduled_packets, 1);
    assert_eq!(
        sched.path_snapshot(0, 0).unwrap().health,
        HealthState::Suspect
    );
}

#[test]
fn degradation_timers_require_sustained_loss_or_queue_delay() {
    let mut sched = scheduler(SchedulingPolicy::Balanced);
    add_path(&mut sched, 0, 8_000_000, 10_000);
    let initial = sched.path_snapshot(0, 0).unwrap();
    assert_eq!(initial.health, HealthState::Ready);
    assert_eq!(initial.effective_rate_bps, 8_000_000);
    assert_eq!(initial.token_capacity_bytes, 10_000);
    assert_eq!(initial.inflight_cap_bytes, 20_000);

    let loss = |ppm| PathMetricsUpdate {
        loss_ppm: Some(ppm),
        ..PathMetricsUpdate::new(0)
    };
    let queue_delay = |us| PathMetricsUpdate {
        queue_delay_us: Some(us),
        ..PathMetricsUpdate::new(0)
    };
    assert_eq!(
        sched.apply_metrics(loss(250_000), 0).unwrap(),
        HealthState::Ready
    );
    // Just before 2 s the path is still Ready.
    let snap = sched.path_snapshot(0, 1_999_999).unwrap();
    assert_eq!(snap.health, HealthState::Ready);
    assert_eq!(snap.effective_rate_bps, 8_000_000);
    // At exactly 2 s sustained loss marks the path Degraded: half weight
    // and half pacing rate, with BDP-derived buckets recomputed.
    let snap = sched.path_snapshot(0, 2_000_000).unwrap();
    assert_eq!(snap.health, HealthState::Degraded);
    assert_eq!(snap.effective_rate_bps, 4_000_000);
    assert_eq!(snap.token_capacity_bytes, 5_000);
    assert_eq!(snap.inflight_cap_bytes, 10_000);
    assert_eq!(snap.tokens_bytes, 5_000);
    assert_eq!(snap.loss_ppm, 250_000);

    // Clearing the condition immediately restores Ready.
    assert_eq!(
        sched.apply_metrics(loss(0), 2_000_000).unwrap(),
        HealthState::Ready
    );
    let snap = sched.path_snapshot(0, 2_000_000).unwrap();
    assert_eq!(snap.health, HealthState::Ready);
    assert_eq!(snap.effective_rate_bps, 8_000_000);
    assert_eq!(snap.token_capacity_bytes, 10_000);

    // Threshold is strict: exactly min_rtt + 100 ms and exactly 20% loss
    // do not trigger degradation.
    assert_eq!(
        sched
            .apply_metrics(queue_delay(110_000), 2_000_000)
            .unwrap(),
        HealthState::Ready
    );
    assert_eq!(
        sched.path_snapshot(0, 4_000_000).unwrap().health,
        HealthState::Ready
    );
    assert_eq!(
        sched.apply_metrics(loss(200_000), 4_000_000).unwrap(),
        HealthState::Ready
    );
    assert_eq!(
        sched.path_snapshot(0, 6_000_000).unwrap().health,
        HealthState::Ready
    );

    assert_eq!(
        sched.apply_metrics(loss(0), 6_000_000).unwrap(),
        HealthState::Ready
    );
    assert_eq!(
        sched
            .apply_metrics(queue_delay(110_001), 6_000_000)
            .unwrap(),
        HealthState::Ready
    );
    assert_eq!(
        sched.path_snapshot(0, 7_999_999).unwrap().health,
        HealthState::Ready
    );
    let snap = sched.path_snapshot(0, 8_000_000).unwrap();
    assert_eq!(snap.health, HealthState::Degraded);
    assert_eq!(snap.queue_delay_us, 110_001);
    assert_eq!(
        sched.apply_metrics(queue_delay(50_000), 8_000_000).unwrap(),
        HealthState::Ready
    );
    assert_eq!(
        sched.path_snapshot(0, 8_000_000).unwrap().health,
        HealthState::Ready
    );
}

#[test]
fn metrics_update_rtts_loss_rates_and_unknown_paths() {
    let mut sched = scheduler(SchedulingPolicy::Balanced);
    add_path(&mut sched, 0, 100_000_000, 20_000);
    let snap = sched.path_snapshot(0, 0).unwrap();
    assert_eq!(snap.srtt_us, 20_000);
    assert_eq!(snap.min_rtt_us, 20_000);
    assert_eq!(snap.token_capacity_bytes, 250_000);
    assert_eq!(snap.inflight_cap_bytes, 500_000);

    assert_eq!(
        sched
            .apply_metrics(
                PathMetricsUpdate {
                    rtt_us: Some(40_000),
                    ..PathMetricsUpdate::new(0)
                },
                0,
            )
            .unwrap(),
        HealthState::Ready
    );
    let snap = sched.path_snapshot(0, 0).unwrap();
    assert_eq!(snap.srtt_us, 22_500);
    assert_eq!(snap.min_rtt_us, 20_000);

    // Lower RTT sample reduces min RTT and shrinks buckets.
    sched
        .apply_metrics(
            PathMetricsUpdate {
                rtt_us: Some(10_000),
                ..PathMetricsUpdate::new(0)
            },
            0,
        )
        .unwrap();
    let snap = sched.path_snapshot(0, 0).unwrap();
    assert_eq!(snap.srtt_us, 20_937);
    assert_eq!(snap.min_rtt_us, 10_000);
    assert_eq!(snap.token_capacity_bytes, 125_000);
    assert_eq!(snap.tokens_bytes, 125_000);
    assert_eq!(snap.inflight_cap_bytes, 250_000);

    // Loss is clamped to 1,000,000 ppm; degradation starts after 2 s.
    sched
        .apply_metrics(
            PathMetricsUpdate {
                loss_ppm: Some(2_000_000),
                ..PathMetricsUpdate::new(0)
            },
            0,
        )
        .unwrap();
    let snap = sched.path_snapshot(0, 0).unwrap();
    assert_eq!(snap.loss_ppm, 1_000_000);
    assert_eq!(snap.health, HealthState::Ready);
    sched.tick(2_000_000);
    let snap = sched.path_snapshot(0, 2_000_000).unwrap();
    assert_eq!(snap.health, HealthState::Degraded);
    assert_eq!(snap.effective_rate_bps, 50_000_000);
    assert_eq!(snap.token_capacity_bytes, 62_500);
    assert_eq!(snap.inflight_cap_bytes, 125_000);
    assert_eq!(snap.tokens_bytes, 62_500);

    // Loss at the threshold clears Degraded immediately.
    sched
        .apply_metrics(
            PathMetricsUpdate {
                loss_ppm: Some(200_000),
                ..PathMetricsUpdate::new(0)
            },
            2_000_000,
        )
        .unwrap();
    let snap = sched.path_snapshot(0, 2_000_000).unwrap();
    assert_eq!(snap.health, HealthState::Ready);
    assert_eq!(snap.effective_rate_bps, 100_000_000);
    assert_eq!(snap.tokens_bytes, 62_500);

    // A path that was not loaded keeps its estimate, whatever it delivered.
    sched
        .apply_metrics(
            PathMetricsUpdate {
                delivery_rate_bps: Some(10_000_000),
                ..PathMetricsUpdate::new(0)
            },
            2_000_000,
        )
        .unwrap();
    let snap = sched.path_snapshot(0, 2_000_000).unwrap();
    assert_eq!(snap.delivery_rate_bps, 10_000_000);
    assert_eq!(snap.effective_rate_bps, 100_000_000);
    assert_eq!(snap.token_capacity_bytes, 125_000);
    assert_eq!(snap.inflight_cap_bytes, 250_000);

    sched
        .apply_metrics(
            PathMetricsUpdate {
                delivery_rate_bps: Some(999_999_999),
                ..PathMetricsUpdate::new(0)
            },
            2_000_000,
        )
        .unwrap();
    assert_eq!(
        sched.path_snapshot(0, 2_000_000).unwrap().delivery_rate_bps,
        100_000_000
    );

    // An overloaded path is paced just below what it delivered.
    let mut overload = |delivery_rate_bps| {
        expect_sent(&submitted(&mut sched, 0, 1_400, 2_000_000));
        sched
            .apply_metrics(
                PathMetricsUpdate {
                    loss_ppm: Some(200_000),
                    delivery_rate_bps: Some(delivery_rate_bps),
                    ..PathMetricsUpdate::new(0)
                },
                2_000_000,
            )
            .unwrap();
        sched.path_snapshot(0, 2_000_000).unwrap()
    };
    let snap = overload(10_000_000);
    assert_eq!(snap.delivery_rate_bps, 10_000_000);
    assert_eq!(snap.effective_rate_bps, 9_500_000);
    assert_eq!(snap.token_capacity_bytes, 11_875);
    assert_eq!(snap.tokens_bytes, 11_875);
    assert_eq!(snap.inflight_cap_bytes, 23_750);

    // Zero delivery rate clamps to the minimum rate and the 2*MSS floor.
    let snap = overload(0);
    assert_eq!(snap.delivery_rate_bps, 0);
    assert_eq!(snap.effective_rate_bps, 1_000);
    assert_eq!(snap.token_capacity_bytes, 2_800);
    assert_eq!(snap.inflight_cap_bytes, 2_800);
    assert_eq!(snap.tokens_bytes, 2_800);

    assert_eq!(
        sched.apply_metrics(PathMetricsUpdate::new(3), 0),
        Err(SchedulerError::UnknownPath(3))
    );
    assert_eq!(
        sched.apply_metrics(PathMetricsUpdate::new(8), 0),
        Err(SchedulerError::InvalidPathId(8))
    );
    assert_eq!(sched.path_snapshot(3, 0), None);
    assert_eq!(sched.path_snapshot(8, 0), None);
}

#[test]
fn throughput_policy_favours_high_capacity_more_than_balanced() {
    let run = |policy: SchedulingPolicy| {
        let mut sched = scheduler(policy);
        add_path(&mut sched, 0, 4_000_000_000, 1_000);
        add_path(&mut sched, 1, 1_000_000_000, 1_000);
        let mut counts = [0u32; 2];
        for tag in 0..340u16 {
            let result = submitted(&mut sched, (tag & 0xff) as u8, 1_000, 0);
            let path = expect_path(&result);
            counts[path as usize] += 1;
        }
        assert_eq!(counts[0] + counts[1], 340);
        assert_eq!(sched.stats().packets_queued, 0);
        counts
    };
    let balanced = run(SchedulingPolicy::Balanced);
    let throughput = run(SchedulingPolicy::Throughput);
    assert!(
        (270..=274).contains(&balanced[0]) && (66..=70).contains(&balanced[1]),
        "balanced counts {balanced:?}"
    );
    assert!(
        (315..=325).contains(&throughput[0]) && (15..=25).contains(&throughput[1]),
        "throughput counts {throughput:?}"
    );
    assert!(
        throughput[1] * 2 < balanced[1],
        "throughput should heavily reduce the low-capacity path share: {throughput:?} vs {balanced:?}"
    );
}

#[test]
fn failover_latency_and_redundant_policies() {
    // Failover: lowest healthy primary, then next primary, then backup.
    let mut failover = scheduler(SchedulingPolicy::Failover);
    add_path(&mut failover, 0, 1_000_000_000, 1_000);
    add_path(&mut failover, 1, 1_000_000_000, 1_000);
    add_backup(&mut failover, 2, 1_000_000_000, 1_000);
    assert_eq!(expect_path(&submitted(&mut failover, 0, 1_000, 0)), 0);
    failover.record_heartbeat_miss(0, 0).unwrap();
    failover.record_heartbeat_miss(0, 0).unwrap();
    assert_eq!(expect_path(&submitted(&mut failover, 1, 1_000, 0)), 1);
    failover.record_heartbeat_miss(1, 0).unwrap();
    failover.record_heartbeat_miss(1, 0).unwrap();
    assert_eq!(expect_path(&submitted(&mut failover, 2, 1_000, 0)), 2);
    failover.record_heartbeat_success(0, 0).unwrap();
    failover.record_heartbeat_success(0, 0).unwrap();
    assert_eq!(expect_path(&submitted(&mut failover, 3, 1_000, 0)), 0);

    // Latency: lowest SRTT, tie broken by lower path id, backups excluded.
    let mut latency = scheduler(SchedulingPolicy::Latency);
    add_path(&mut latency, 2, 1_000_000_000, 20_000);
    add_path(&mut latency, 1, 1_000_000_000, 10_000);
    add_path(&mut latency, 0, 1_000_000_000, 10_000);
    add_backup(&mut latency, 3, 1_000_000_000, 1_000);
    assert_eq!(expect_path(&submitted(&mut latency, 0, 1_000, 0)), 0);
    latency
        .apply_metrics(
            PathMetricsUpdate {
                rtt_us: Some(100_000),
                ..PathMetricsUpdate::new(1)
            },
            0,
        )
        .unwrap();
    // Path 0 now has the lowest SRTT (10,000 vs 1's 21,250).
    assert_eq!(expect_path(&submitted(&mut latency, 1, 1_000, 0)), 0);
    latency
        .apply_metrics(
            PathMetricsUpdate {
                rtt_us: Some(100_000),
                ..PathMetricsUpdate::new(0)
            },
            0,
        )
        .unwrap();
    assert_eq!(expect_path(&submitted(&mut latency, 2, 1_000, 0)), 2);

    // Redundant: duplicate on up to N eligible paths; fewer paths or one
    // path still dispatches best-effort copies.
    let mut redundant = PathScheduler::new({
        let mut config = SchedulerConfig::with_policy(SchedulingPolicy::Redundant);
        config.redundant_copies = 3;
        config
    })
    .unwrap();
    add_path(&mut redundant, 0, 1_000_000_000, 1_000);
    add_path(&mut redundant, 1, 1_000_000_000, 1_000);
    add_path(&mut redundant, 2, 1_000_000_000, 1_000);
    let result = submitted(&mut redundant, 0, 1_000, 0);
    let (payload, paths) = expect_sent(&result);
    assert_eq!(payload, packet(0, 1_000));
    assert_eq!(paths, vec![0, 1, 2]);
    let stats = redundant.stats();
    assert_eq!(stats.packets_sent, 1);
    assert_eq!(stats.bytes_sent, 1_000);
    assert_eq!(stats.copies_sent, 3);
    assert_eq!(stats.copy_bytes_sent, 3_000);
    assert_eq!(stats.redundant_dispatches, 1);
    let snaps = redundant.snapshots(0);
    assert_eq!(snaps[0].inflight_bytes, 1_000);
    assert_eq!(snaps[1].inflight_bytes, 1_000);
    assert_eq!(snaps[2].inflight_bytes, 1_000);

    // One path Suspect -> 2 copies.
    redundant.record_heartbeat_miss(1, 0).unwrap();
    redundant.record_heartbeat_miss(1, 0).unwrap();
    let (_, paths) = expect_sent(&submitted(&mut redundant, 1, 1_000, 0));
    assert_eq!(paths, vec![0, 2]);
    // Two paths unavailable -> 1 copy, no redundant dispatch counted.
    redundant.record_heartbeat_miss(2, 0).unwrap();
    redundant.record_heartbeat_miss(2, 0).unwrap();
    let (_, paths) = expect_sent(&submitted(&mut redundant, 2, 1_000, 0));
    assert_eq!(paths, vec![0]);
    // No paths -> queue.
    redundant.record_heartbeat_miss(0, 0).unwrap();
    redundant.record_heartbeat_miss(0, 0).unwrap();
    let queued = submitted(&mut redundant, 3, 1_000, 0);
    expect_queued(&queued, DeferReason::NoHealthyPath);
    assert_eq!(queued.queue_packets, 1);
    let stats = redundant.stats();
    assert_eq!(stats.packets_sent, 3);
    assert_eq!(stats.bytes_sent, 3_000);
    assert_eq!(stats.copies_sent, 6);
    assert_eq!(stats.copy_bytes_sent, 6_000);
    assert_eq!(stats.redundant_dispatches, 2);
    assert_eq!(stats.packets_queued, 1);
    // Recover path 0 and drain the queued packet.
    redundant.record_heartbeat_success(0, 0).unwrap();
    redundant.record_heartbeat_success(0, 0).unwrap();
    let drained = redundant.poll(0);
    assert_eq!(drained.len(), 1);
    let (payload, paths) = expect_sent(&drained[0]);
    assert_eq!(payload, packet(3, 1_000));
    assert_eq!(paths, vec![0]);
    assert_eq!(redundant.stats().copies_sent, 7);
    assert_eq!(redundant.stats().copy_bytes_sent, 7_000);
}

#[test]
fn queue_drop_oldest_and_oversized_packet_are_bounded() {
    let config = SchedulerConfig {
        queue_max_packets: 3,
        queue_max_bytes: 1_500,
        ..SchedulerConfig::with_policy(SchedulingPolicy::Balanced)
    };
    let mut sched = PathScheduler::new(config).unwrap();
    add_path(&mut sched, 0, 1_000_000_000, 1_000);
    sched.record_heartbeat_miss(0, 0).unwrap();
    sched.record_heartbeat_miss(0, 0).unwrap();

    // First three 500-byte packets fill the queue.
    for tag in 1..=3u8 {
        let result = submitted(&mut sched, tag, 500, 0);
        let expected = if tag == 1 {
            DeferReason::NoHealthyPath
        } else {
            DeferReason::BehindQueuedPacket
        };
        assert_eq!(expect_queued(&result, expected), 500);
        assert_eq!(result.queue_packets, tag as usize);
        assert_eq!(result.queue_bytes, tag as usize * 500);
        assert!(!result.dropped_oldest);
    }
    // Fourth and fifth overflow by packet count and byte count, dropping
    // the oldest queued packets.
    for tag in 4..=5u8 {
        let result = submitted(&mut sched, tag, 500, 0);
        assert_eq!(expect_queued(&result, DeferReason::BehindQueuedPacket), 500);
        assert_eq!(result.queue_packets, 3);
        assert_eq!(result.queue_bytes, 1_500);
        assert!(result.dropped_oldest);
    }
    assert_eq!(sched.queue_len(), 3);
    assert_eq!(sched.queue_bytes(), 1_500);
    let stats = sched.stats();
    assert_eq!(stats.packets_queued, 5);
    assert_eq!(stats.queue_dropped_packets, 2);
    assert_eq!(stats.queue_dropped_bytes, 1_000);
    assert_eq!(stats.queue_peak_packets, 3);
    assert_eq!(stats.queue_peak_bytes, 1_500);

    // A packet larger than the whole byte budget is rejected outright.
    let oversized = submitted(&mut sched, 9, 1_501, 0);
    assert_eq!(
        oversized.outcome,
        ScheduleOutcome::Dropped {
            len: 1_501,
            reason: DropReason::ExceedsQueueBytes
        }
    );
    assert!(!oversized.dropped_oldest);
    assert_eq!(sched.queue_len(), 3);
    assert_eq!(sched.stats().queue_dropped_packets, 3);
    assert_eq!(sched.stats().queue_dropped_bytes, 2_501);

    // Recovery lets the three surviving packets drain in FIFO order.
    sched.record_heartbeat_success(0, 0).unwrap();
    sched.record_heartbeat_success(0, 0).unwrap();
    let drained = sched.poll(0);
    assert_eq!(drained.len(), 3);
    let payloads: Vec<Vec<u8>> = drained.iter().map(|result| expect_sent(result).0).collect();
    assert_eq!(
        payloads,
        vec![packet(3, 500), packet(4, 500), packet(5, 500)]
    );
    assert_eq!(
        drained
            .iter()
            .map(|result| result.queue_packets)
            .collect::<Vec<_>>(),
        vec![2, 1, 0]
    );
    assert!(
        drained
            .iter()
            .all(|result| result.queue_bytes == result.queue_packets * 500)
    );
    let stats = sched.stats();
    assert_eq!(stats.packets_sent, 3);
    assert_eq!(stats.packets_dequeued, 3);
    assert_eq!(stats.packets_submitted, 6);
    // Every submitted packet was sent, still queued, or dropped.
    assert_eq!(
        stats.packets_submitted,
        stats.packets_sent + sched.queue_len() as u64 + stats.queue_dropped_packets
    );
}

#[test]
fn byte_limit_alone_can_drop_oldest_packet() {
    let config = SchedulerConfig {
        queue_max_packets: 10,
        queue_max_bytes: 1_000,
        ..SchedulerConfig::with_policy(SchedulingPolicy::Balanced)
    };
    let mut sched = PathScheduler::new(config).unwrap();
    add_path(&mut sched, 0, 1_000_000_000, 1_000);
    sched.record_heartbeat_miss(0, 0).unwrap();
    sched.record_heartbeat_miss(0, 0).unwrap();
    let first = submitted(&mut sched, 1, 600, 0);
    expect_queued(&first, DeferReason::NoHealthyPath);
    assert_eq!(first.queue_bytes, 600);
    let second = submitted(&mut sched, 2, 600, 0);
    expect_queued(&second, DeferReason::BehindQueuedPacket);
    assert!(second.dropped_oldest);
    assert_eq!(second.queue_packets, 1);
    assert_eq!(second.queue_bytes, 600);
    assert_eq!(sched.stats().queue_dropped_packets, 1);
    assert_eq!(sched.stats().queue_dropped_bytes, 600);
    assert_eq!(sched.stats().queue_peak_bytes, 600);
}

#[test]
fn submit_joins_existing_queue_and_poll_preserves_fifo() {
    let mut sched = scheduler(SchedulingPolicy::Balanced);
    add_path(&mut sched, 0, 1_000_000_000, 1_000);
    sched.record_heartbeat_miss(0, 0).unwrap();
    sched.record_heartbeat_miss(0, 0).unwrap();
    let a = submitted(&mut sched, 10, 700, 0);
    expect_queued(&a, DeferReason::NoHealthyPath);
    let b = submitted(&mut sched, 11, 700, 0);
    expect_queued(&b, DeferReason::BehindQueuedPacket);
    assert_eq!(b.queue_packets, 2);

    // Recover the path, then submit a third packet while the queue is
    // non-empty: it queues behind existing packets to preserve order.
    sched.record_heartbeat_success(0, 0).unwrap();
    sched.record_heartbeat_success(0, 0).unwrap();
    let c = submitted(&mut sched, 12, 700, 0);
    expect_queued(&c, DeferReason::BehindQueuedPacket);
    assert_eq!(c.queue_packets, 3);
    assert_eq!(c.queue_bytes, 2_100);

    let drained = sched.poll(0);
    assert_eq!(drained.len(), 3);
    let payloads: Vec<Vec<u8>> = drained.iter().map(|result| expect_sent(result).0).collect();
    assert_eq!(
        payloads,
        vec![packet(10, 700), packet(11, 700), packet(12, 700)]
    );
    let stats = sched.stats();
    assert_eq!(stats.packets_queued, 3);
    assert_eq!(stats.packets_dequeued, 3);
    assert_eq!(stats.packets_sent, 3);
    assert_eq!(stats.bytes_sent, 2_100);
    assert_eq!(sched.queue_len(), 0);
    assert!(sched.poll(1_000_000).is_empty());
    assert_eq!(sched.stats().packets_sent, 3);
}

fn run_seeded_sweep(seed: u64) -> (SchedulerStats, Vec<PathSnapshot>, u64) {
    let config = SchedulerConfig {
        queue_max_packets: 16,
        queue_max_bytes: 8_000,
        ..SchedulerConfig::with_policy(SchedulingPolicy::Balanced)
    };
    let mut sched = PathScheduler::new(config.clone()).unwrap();
    let paths = [
        (0u8, 50_000_000u64, 5_000u64, false),
        (1, 20_000_000, 20_000, false),
        (2, 100_000_000, 10_000, false),
        (3, 10_000_000, 1_000, true),
    ];
    for (id, capacity, rtt, backup) in paths {
        let cfg = if backup {
            PathConfig::backup(id, capacity, rtt)
        } else {
            PathConfig::new(id, capacity, rtt)
        };
        sched.register_path(cfg, 0).unwrap();
    }
    let mut state = seed;
    let mut now = 0u64;
    let mut digest = 0x1234_5678_9ABC_DEF0u64;
    let mut sent_packets = 0u64;

    for _ in 0..4_000 {
        now = now.saturating_add(1 + (xorshift(&mut state) % 500));
        let action = xorshift(&mut state) % 16;
        let before = sched.snapshots(now);
        match action {
            0..=5 => {
                let len = 1 + (xorshift(&mut state) % 1_400) as usize;
                let tag = (xorshift(&mut state) & 0xff) as u8;
                let result = sched.submit(packet(tag, len), now);
                digest = digest.rotate_left(7) ^ result.outcome.packet_len() as u64;
                match &result.outcome {
                    ScheduleOutcome::Sent { path_ids, .. } => {
                        sent_packets += 1;
                        assert!(!path_ids.is_empty());
                        for id in path_ids {
                            let snap = before.iter().find(|s| s.path_id == *id).unwrap();
                            assert!(snap.health.is_schedulable());
                            assert!(
                                snap.inflight_bytes + len as u64 <= snap.inflight_cap_bytes,
                                "dispatch exceeded in-flight cap on path {id}"
                            );
                            assert!(snap.tokens_bytes >= len as u64);
                        }
                    }
                    ScheduleOutcome::Queued { .. } | ScheduleOutcome::Dropped { .. } => {}
                }
                for result in sched.poll(now) {
                    if let ScheduleOutcome::Sent { path_ids, .. } = &result.outcome {
                        sent_packets += 1;
                        assert!(!path_ids.is_empty());
                    }
                }
            }
            6..=9 => {
                let results = sched.poll(now);
                for result in &results {
                    let (_, path_ids) = expect_sent(result);
                    assert!(!path_ids.is_empty());
                    for pair in path_ids.windows(2) {
                        assert!(pair[0] < pair[1], "path ids must be sorted/unique");
                    }
                    // Balanced policy always uses exactly one path.
                    assert_eq!(path_ids.len(), 1);
                    sent_packets += 1;
                    let id = path_ids[0];
                    let snap = sched
                        .snapshots(now)
                        .into_iter()
                        .find(|s| s.path_id == id)
                        .unwrap();
                    assert!(snap.health.is_schedulable());
                }
                digest = digest.rotate_left(3) ^ results.len() as u64;
            }
            10 => {
                let id = (xorshift(&mut state) % 4) as u8;
                let bytes = xorshift(&mut state) % 3_000;
                sched.release_in_flight(id, bytes).unwrap();
            }
            11 => {
                let id = (xorshift(&mut state) % 4) as u8;
                let _ = sched.record_heartbeat_miss(id, now).unwrap();
            }
            12 => {
                let id = (xorshift(&mut state) % 4) as u8;
                let _ = sched.record_heartbeat_success(id, now).unwrap();
            }
            13 | 14 => {
                let id = (xorshift(&mut state) % 4) as u8;
                let update = PathMetricsUpdate {
                    path_id: id,
                    rtt_us: Some(500 + (xorshift(&mut state) % 80_000)),
                    loss_ppm: Some((xorshift(&mut state) % 400_000) as u32),
                    queue_delay_us: Some(xorshift(&mut state) % 250_000),
                    delivery_rate_bps: Some(xorshift(&mut state) % 2_000_000_000),
                };
                let _ = sched.apply_metrics(update, now).unwrap();
            }
            _ => {
                sched.tick(now);
            }
        }

        let after = sched.snapshots(now);
        let stats = sched.stats();
        assert!(after.len() <= MAX_PATHS);
        let mut scheduled_packets = 0u64;
        let mut scheduled_bytes = 0u64;
        let mut inflight = 0u64;
        for snap in &after {
            assert!(snap.tokens_bytes <= snap.token_capacity_bytes);
            assert!(snap.inflight_cap_bytes >= 2 * config.mss_bytes as u64);
            scheduled_packets += snap.scheduled_packets;
            scheduled_bytes += snap.scheduled_bytes;
            inflight += snap.inflight_bytes;
            digest = digest.rotate_left(5)
                ^ snap.scheduled_packets
                ^ snap.tokens_bytes.rotate_left(17)
                ^ (snap.health as u64);
        }
        assert_eq!(scheduled_packets, stats.packets_sent);
        assert_eq!(scheduled_bytes, stats.bytes_sent);
        assert_eq!(stats.copies_sent, stats.packets_sent);
        assert_eq!(stats.copy_bytes_sent, stats.bytes_sent);
        assert_eq!(stats.redundant_dispatches, 0);
        assert_eq!(inflight + stats.inflight_released_bytes, stats.bytes_sent);
        assert_eq!(
            stats.packets_submitted,
            stats.packets_sent + sched.queue_len() as u64 + stats.queue_dropped_packets
        );
        assert_eq!(
            stats.bytes_submitted,
            stats.bytes_sent + sched.queue_bytes() as u64 + stats.queue_dropped_bytes
        );
        assert!(stats.packets_dequeued <= stats.packets_queued);
        assert!(sched.queue_len() <= config.queue_max_packets);
        assert!(sched.queue_bytes() <= config.queue_max_bytes);
        assert!(stats.queue_peak_packets <= config.queue_max_packets);
        assert!(stats.queue_peak_bytes <= config.queue_max_bytes);
        assert_eq!(stats.packets_sent, sent_packets);
        digest = digest.rotate_left(11) ^ stats.packets_sent ^ sched.queue_bytes() as u64;
    }

    let stats = sched.stats().clone();
    assert!(stats.packets_submitted > 500);
    assert!(stats.packets_sent > 100);
    assert!(stats.packets_queued > 0);
    assert!(stats.queue_dropped_packets > 0);
    let snapshots = sched.snapshots(now);
    (stats, snapshots, digest)
}

#[test]
fn seeded_random_sweep_respects_bounds_accounting_and_is_reproducible() {
    let (stats_a, snaps_a, digest_a) = run_seeded_sweep(0xDEAD_BEEF_CAFE_1234);
    let (stats_b, snaps_b, digest_b) = run_seeded_sweep(0xDEAD_BEEF_CAFE_1234);
    assert_eq!(digest_a, digest_b);
    assert_eq!(stats_a, stats_b);
    assert_eq!(snaps_a, snaps_b);
    assert_eq!(snaps_a.len(), 4);
    // Different seed produces a different schedule trace.
    let (_, _, digest_c) = run_seeded_sweep(0x0BAD_5EED_0BAD_5EED);
    assert_ne!(digest_a, digest_c);
}

#[test]
fn token_refill_keeps_the_fraction_lost_to_rounding() {
    let mut sched = scheduler(SchedulingPolicy::Balanced);
    add_path(&mut sched, 0, 1_000_000, 1_000_000);
    let full = sched.path_snapshot(0, 0).unwrap().tokens_bytes;
    for tag in 0..(full / 1_000) as u8 {
        expect_sent(&submitted(&mut sched, tag, 1_000, 0));
    }
    let start = sched.path_snapshot(0, 0).unwrap().tokens_bytes;
    // 1 Mbps earns 0.875 bytes in 7 us, so whole-byte refills lose everything.
    for step in 1..=1_000 {
        sched.tick(step * 7);
    }
    let earned = sched.path_snapshot(0, 7_000).unwrap().tokens_bytes - start;
    assert_eq!(earned, 875);
}

#[test]
fn missed_heartbeat_halves_the_estimate_only_on_a_saturated_path() {
    let mut sched = scheduler(SchedulingPolicy::Balanced);
    add_path(&mut sched, 0, 1_000_000, 10_000);
    sched.record_heartbeat_miss(0, 1_000_000).unwrap();
    let rate =
        |sched: &mut PathScheduler, now| sched.path_snapshot(0, now).unwrap().effective_rate_bps;
    assert_eq!(rate(&mut sched, 1_000_000), 1_000_000, "idle path");

    sched.record_heartbeat_success(0, 1_500_000).unwrap();
    for tag in 0..4 {
        submitted(&mut sched, tag, 1_400, 1_500_000);
    }
    assert!(sched.queue_len() > 0, "path is held back by pacing");
    sched.record_heartbeat_miss(0, 2_000_000).unwrap();
    assert_eq!(rate(&mut sched, 2_000_000), 500_000, "saturated path");
}

#[test]
fn missed_heartbeat_under_load_halves_an_estimate_that_never_paced() {
    let mut sched = scheduler(SchedulingPolicy::Balanced);
    add_path(&mut sched, 0, 8_000_000, 20_000);
    let idle_pong = PathMetricsUpdate {
        path_id: 0,
        rtt_us: Some(20_000),
        loss_ppm: Some(0),
        queue_delay_us: Some(0),
        delivery_rate_bps: None,
    };
    let idle_until = 60_000_000;
    sched.apply_metrics(idle_pong, idle_until).unwrap();
    // 4 Mbps for one second: half the estimate, never held back by pacing.
    for index in 0..500_u64 {
        let now = idle_until + index * 2_000;
        submitted(&mut sched, 0, 1_000, now);
        sched.release_in_flight(0, 1_000).unwrap();
    }
    assert_eq!(sched.queue_len(), 0);
    let missed_at = idle_until + 1_000_000;
    sched.record_heartbeat_miss(0, missed_at).unwrap();
    let rate = sched
        .path_snapshot(0, missed_at)
        .unwrap()
        .effective_rate_bps;
    assert_eq!(rate, 4_000_000);
}

#[test]
fn estimate_returns_after_a_random_miss_but_not_after_an_overload() {
    let rate_after = |loss_ppm, queue_delay_us| {
        let mut sched = scheduler(SchedulingPolicy::Balanced);
        add_path(&mut sched, 0, 1_000_000, 10_000);
        for tag in 0..4 {
            submitted(&mut sched, tag, 1_400, 0);
        }
        sched.record_heartbeat_miss(0, 1_000_000).unwrap();
        assert_eq!(
            sched
                .path_snapshot(0, 1_000_000)
                .unwrap()
                .effective_rate_bps,
            500_000
        );
        let pong = PathMetricsUpdate {
            path_id: 0,
            rtt_us: Some(10_000),
            loss_ppm: Some(loss_ppm),
            queue_delay_us: Some(queue_delay_us),
            delivery_rate_bps: Some(400_000),
        };
        sched.apply_metrics(pong, 1_500_000).unwrap();
        sched.record_heartbeat_success(0, 1_500_000).unwrap();
        sched
            .path_snapshot(0, 1_500_000)
            .unwrap()
            .effective_rate_bps
    };
    assert_eq!(rate_after(50_000, 0), 1_000_000, "random loss");
    assert_eq!(rate_after(300_000, 0), 500_000, "heavy loss");
    assert_eq!(rate_after(0, 50_000), 500_000, "standing queue");
}

#[test]
fn a_queue_lowers_the_estimate_of_a_well_used_path_when_it_stays() {
    let update = |delivered| PathMetricsUpdate {
        queue_delay_us: Some(30_000),
        delivery_rate_bps: Some(delivered),
        ..PathMetricsUpdate::new(0)
    };
    // 8 Mbps estimated: 5 Mbps is well used, 2 Mbps is not.
    for (delivered, once, twice) in [
        (5_000_000, 8_000_000, 4_750_000),
        (2_000_000, 8_000_000, 8_000_000),
    ] {
        let mut sched = scheduler(SchedulingPolicy::Balanced);
        add_path(&mut sched, 0, 8_000_000, 20_000);
        for (now, expected) in [(1_000_000, once), (2_000_000, twice)] {
            sched.apply_metrics(update(delivered), now).unwrap();
            let snapshot = sched.path_snapshot(0, now).unwrap();
            assert_eq!(snapshot.effective_rate_bps, expected, "{delivered} bps");
        }
    }
}

/// Offers 3 Mbps to path 0 for 20 s, with one metric update per second.
/// Returns the rate sent in the last second and the queue left in the link.
fn saturate(sched: &mut PathScheduler, link_bps: u64, longer_route_us: u64) -> (u64, u64) {
    let mut link_queue_us = 0;
    let mut sent_bps = 0;
    for second in 1..=20 {
        let end = second * 1_000_000;
        let before = sched.path_snapshot(0, end - 1_000_000).unwrap();
        for step in 1..=250 {
            let now = end - 1_000_000 + step * 4_000;
            submitted(sched, 0, 1_400, now);
            sched.poll(now);
            let in_flight = sched.path_snapshot(0, now).unwrap().inflight_bytes;
            sched.release_in_flight(0, in_flight).unwrap();
        }
        let after = sched.path_snapshot(0, end).unwrap();
        sent_bps = (after.scheduled_bytes - before.scheduled_bytes) * 8;
        let waiting = link_queue_us + sent_bps * 1_000_000 / link_bps;
        link_queue_us = waiting.saturating_sub(1_000_000).min(1_000_000);
        let update = PathMetricsUpdate {
            queue_delay_us: Some(longer_route_us + link_queue_us),
            delivery_rate_bps: Some(waiting.min(1_000_000) * link_bps / 1_000_000),
            ..PathMetricsUpdate::new(0)
        };
        sched.apply_metrics(update, end).unwrap();
    }
    (sent_bps, link_queue_us)
}

#[test]
fn a_longer_route_does_not_slow_down_the_only_path() {
    let mut sched = scheduler(SchedulingPolicy::Balanced);
    add_path(&mut sched, 0, 4_000_000, 50_000);
    let (sent, _) = saturate(&mut sched, 4_000_000, 600_000);
    assert!(sent > 2_700_000, "{sent} bps");
    // Bytes stay in flight for the longer round trip.
    let cap = sched.path_snapshot(0, 20_000_000).unwrap();
    let round_trip = cap.effective_rate_bps / 8 * 650 / 1_000;
    assert!(cap.inflight_cap_bytes > round_trip, "{cap:?}");
}

#[test]
fn a_longer_route_does_not_hide_that_the_only_path_became_slow() {
    for longer_route_us in [0, 200_000, 600_000] {
        let mut sched = scheduler(SchedulingPolicy::Balanced);
        add_path(&mut sched, 0, 4_000_000, 50_000);
        let (sent, link_queue_us) = saturate(&mut sched, 1_000_000, longer_route_us);
        let result = format!("{longer_route_us} us: {sent} bps, queue {link_queue_us} us");
        assert!((500_000..1_250_000).contains(&sent), "{result}");
        assert!(link_queue_us < 300_000, "{result}");
    }
}

#[test]
fn a_path_with_a_much_longer_route_still_yields_to_the_other_path() {
    let mut sched = scheduler(SchedulingPolicy::Balanced);
    add_path(&mut sched, 0, 4_000_000, 50_000);
    add_path(&mut sched, 1, 4_000_000, 50_000);
    let (sent, _) = saturate(&mut sched, 4_000_000, 600_000);
    assert!(sent < 1_000_000, "{sent} bps");
}

#[test]
fn a_backup_does_not_take_the_traffic_of_a_working_primary() {
    let mut sched = scheduler(SchedulingPolicy::Balanced);
    add_path(&mut sched, 0, 4_000_000, 50_000);
    add_backup(&mut sched, 1, 4_000_000, 50_000);
    assert!(sched.is_only_path(0));
    assert!(!sched.is_only_path(1));
    add_path(&mut sched, 2, 4_000_000, 50_000);
    assert!(!sched.is_only_path(0));
    // A path that is delayed itself is no way out.
    let delayed = PathMetricsUpdate {
        queue_delay_us: Some(300_000),
        ..PathMetricsUpdate::new(2)
    };
    sched.apply_metrics(delayed, 1_000_000).unwrap();
    assert!(sched.is_only_path(0));
    sched.remove_path(2).unwrap();
    assert!(sched.is_only_path(0));
}
