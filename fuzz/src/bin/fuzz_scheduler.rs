#![no_main]
use libfuzzer_sys::fuzz_target;
use multilink_proto::scheduler::{PathConfig, PathScheduler, SchedulerConfig, SchedulingPolicy};

fuzz_target!(|data: &[u8]| {
    let config = SchedulerConfig {
        queue_max_packets: 64,
        queue_max_bytes: 1024,
        ..SchedulerConfig::with_policy(SchedulingPolicy::Balanced)
    };
    let mut sched = PathScheduler::new(config).unwrap();
    let path_count = (data.first().copied().unwrap_or(1) % 4) + 1;
    for path_id in 0..path_count {
        let i = usize::from(path_id);
        let capacity_bps = (1 + u64::from(data.get(i + 1).copied().unwrap_or(1))) * 1_000_000;
        let base_rtt_us = 1_000 + u64::from(data.get(i + 2).copied().unwrap_or(10)) * 10_000;
        sched
            .register_path(
                PathConfig {
                    path_id,
                    capacity_bps,
                    initial_rate_bps: capacity_bps,
                    base_rtt_us,
                    backup: false,
                },
                0,
            )
            .unwrap();
    }

    let mut now = 0u64;
    for (i, &byte) in data.iter().enumerate().skip(3) {
        let payload = vec![byte; (byte % 50) as usize + 1];
        let _ = sched.submit(payload, now);
        now = now.saturating_add(1_000);
        let _ = sched.poll(now);
        if i % 11 == 0 {
            let path_id = byte % path_count;
            let _ = sched.apply_metrics(
                multilink_proto::PathMetricsUpdate {
                    path_id,
                    rtt_us: Some(1_000 + (byte as u64) * 100),
                    loss_ppm: Some(u32::from(byte % 20) * 10_000),
                    queue_delay_us: Some((byte % 10) as u64 * 1_000),
                    delivery_rate_bps: Some(1_000_000 + (byte as u64) * 100_000),
                },
                now,
            );
        }
    }

    let _ = sched.poll(now + 100_000);
});
