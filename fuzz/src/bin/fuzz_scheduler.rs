#![no_main]
use libfuzzer_sys::fuzz_target;
use multilink_proto::scheduler::{PathScheduler, PathConfig, SchedulerConfig, SchedulingPolicy};
use multilink_proto::DEFAULT_INNER_MTU;

fuzz_target!(|data: &[u8]| {
    let config = SchedulerConfig {
        policy: SchedulingPolicy::Balanced,
        redundant_copies: 2,
        queue_max_packets: 64,
        queue_max_bytes: 1024,
        min_rate_bps: 1_000,
        mss_bytes: DEFAULT_INNER_MTU as u32,
    };
    let mut sched = PathScheduler::new(config).unwrap();

    let path_count = (data.get(0).unwrap_or(&1) % 4) + 1;
    for i in 0..path_count {
        let path_id = i as u8;
        let capacity = 1_000_000 + (data.get(i + 1).unwrap_or(&1) as u64) * 1_000_000;
        let rtt = 1_000 + (data.get(i + 2).unwrap_or(&10) as u64) * 10_000;
        let path_config = PathConfig::new(path_id, capacity, rtt);
        let _ = sched.scheduler_mut().register_path(path_config, 0);
    }

    let mut now = 0u64;
    for (i, &byte) in data.iter().enumerate().skip(3) {
        let payload = vec![byte; (byte % 50) as usize + 1];
        let _ = sched.scheduler_mut().submit(payload, now);
        now = now.saturating_add(1_000);
        let _ = sched.scheduler_mut().poll(now);
        if i % 11 == 0 {
            let path_id = (byte % path_count) as u8;
            let _ = sched.scheduler_mut().apply_metrics(
                multilink_proto::PathMetricsUpdate {
                    path_id,
                    rtt_us: Some(1_000 + (byte as u64) * 100),
                    loss_ppm: Some((byte % 20) as u32 * 10_000),
                    queue_delay_us: Some((byte % 10) as u64 * 1_000),
                    delivery_rate_bps: Some(1_000_000 + (byte as u64) * 100_000),
                },
                now,
            );
        }
    }

    let _ = sched.scheduler_mut().poll(now + 100_000);
});