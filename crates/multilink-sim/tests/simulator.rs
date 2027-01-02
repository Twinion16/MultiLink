//! Determinism, invariant, and config-validation tests for the simulator.
//!
//! These tests run the real `multilink-proto` stack inside the virtual-clock
//! engine. All results are simulated, never internet measurements.

use std::sync::OnceLock;

use multilink_proto::SchedulerConfig;
use multilink_sim::{
    DEFAULT_SEED, IPV4_UDP_OVERHEAD, OutageWindow, PROTOCOL_OVERHEAD, PathSpec, SCENARIOS,
    SimConfig, SimReport, SourceConfig, normalize_id, run_all, run_scenario, simulate,
};

fn default_reports() -> &'static [SimReport] {
    static REPORTS: OnceLock<Vec<SimReport>> = OnceLock::new();
    REPORTS
        .get_or_init(|| run_all(DEFAULT_SEED).expect("default scenario sweep must run"))
        .as_slice()
}

fn base_config() -> SimConfig {
    SimConfig::new("TEST", "valid base config", 1_000_000)
        .with_measurement_window(100_000, 900_000)
        .with_paths(vec![PathSpec::new(0, 10_000_000, 20_000)])
        .with_source(SourceConfig::new(0, 900_000, 5_000_000))
        .with_heartbeats(false)
}

#[test]
fn three_and_four_paths_keep_delivering_after_one_path_fails() {
    // Measure after the missed-heartbeat deadline, while path 0 is still down.
    for count in [3u8, 4] {
        let mut paths = vec![
            PathSpec::new(0, 10_000_000, 20_000)
                .with_outages(vec![OutageWindow::new(3_000_000, 8_000_000)]),
        ];
        for id in 1..count {
            paths.push(PathSpec::new(
                id,
                10_000_000,
                20_000 + u64::from(id) * 2_000,
            ));
        }
        let config = SimConfig::new("M2", "One failed path among three or four", 8_000_000)
            .with_paths(paths)
            .with_source(SourceConfig::new(0, 7_500_000, 8_000_000))
            .with_measurement_window(6_500_000, 7_500_000);
        let report = simulate(&config, DEFAULT_SEED).expect("simulate path outage");
        assert_eq!(report.paths.len(), usize::from(count));
        let failed = &report.paths[0];
        assert!(failed.server_received_data_packets > 0);
        assert_eq!(failed.health, "dead");
        assert_eq!(failed.delivered_bytes_window, 0);
        for survivor in &report.paths[1..] {
            assert_eq!(survivor.health, "ready");
            assert!(
                survivor.delivered_bytes_window > 0,
                "idle path {}",
                survivor.path_id
            );
        }
        assert_eq!(report.ordering_violations, 0);
        assert_eq!(report.invariant_violations, 0);
        assert_eq!(report, simulate(&config, DEFAULT_SEED).unwrap());
    }
}

#[test]
fn validation_uses_four_encrypted_controls_before_the_first_ack() {
    let mut config = base_config();
    config.source = None;
    let report = simulate(&config, DEFAULT_SEED).unwrap();
    assert_eq!(report.paths[0].path_hellos_sent, 1);
    assert_eq!(report.paths[0].path_acks_received, 1);
    assert_eq!(report.controls_processed, 4);
}

fn expect_config_error(config: &SimConfig) -> String {
    simulate(config, 1)
        .expect_err("invalid configuration must be rejected")
        .to_string()
}

#[test]
fn all_scenarios_pass_with_default_seed() {
    let reports = default_reports();
    assert_eq!(reports.len(), SCENARIOS.len());
    assert_eq!(SCENARIOS.len(), 12);
    for (report, info) in reports.iter().zip(SCENARIOS.iter()) {
        assert_eq!(report.scenario, info.id);
        assert_eq!(report.title, info.title);
        assert!(report.simulated);
        assert_eq!(report.label, "simulated");
        assert_eq!(report.seed, DEFAULT_SEED);
        let failed: Vec<&str> = report
            .checks
            .iter()
            .filter(|check| !check.passed)
            .map(|check| check.id.as_str())
            .collect();
        assert!(
            failed.is_empty(),
            "{} failed simulated checks: {failed:?}",
            report.scenario
        );
        assert!(!report.checks.is_empty());
        assert!(report.all_checks_passed());
    }
}

#[test]
fn report_invariants_hold_for_all_scenarios() {
    for report in default_reports() {
        let scenario = &report.scenario;
        assert_eq!(report.ordering_violations, 0, "{scenario}");
        assert_eq!(report.invariant_violations, 0, "{scenario}");
        assert_eq!(report.fragmentation_events, 0, "{scenario}");
        assert_eq!(report.max_control_processing_delay_us, 0, "{scenario}");
        assert!(report.controls_processed > 0, "{scenario}");

        let reorder = &report.reorder;
        assert!(
            reorder.peak_buffered_packets <= reorder.max_packets,
            "{scenario}"
        );
        assert!(
            reorder.peak_buffered_bytes <= reorder.max_bytes,
            "{scenario}"
        );
        assert!(
            reorder.final_buffered_packets <= reorder.max_packets,
            "{scenario}"
        );
        assert!(
            reorder.final_buffered_bytes <= reorder.max_bytes,
            "{scenario}"
        );
        assert_eq!(
            reorder.data_received,
            reorder.data_delivered
                + reorder.duplicate_packets
                + reorder.late_packets
                + reorder.oversized_dropped
                + u64::try_from(reorder.final_buffered_packets)
                    .expect("buffered packet count fits u64"),
            "{scenario}: every received DATA packet is delivered, dropped or still buffered"
        );

        let scheduler = &report.scheduler;
        assert!(scheduler.queue_peak_packets <= 256, "{scenario}");
        assert!(scheduler.queue_peak_bytes <= 512 * 1024, "{scenario}");
        assert!(
            scheduler.packets_sent <= scheduler.packets_submitted,
            "{scenario}"
        );
        assert_eq!(
            scheduler.packets_submitted,
            scheduler.packets_sent + scheduler.packets_queued - scheduler.packets_dequeued,
            "{scenario}: submitted accounting"
        );

        assert_eq!(
            report.protocol_overhead_bytes,
            report.original_data_datagrams * PROTOCOL_OVERHEAD as u64,
            "{scenario}: every DATA datagram carries the 50-byte protocol overhead"
        );
        assert_eq!(
            report
                .paths
                .iter()
                .map(|path| path.scheduled_packets)
                .sum::<u64>(),
            report.original_data_datagrams,
            "{scenario}: scheduled dispatches equal original DATA datagrams"
        );
        assert_eq!(
            report
                .paths
                .iter()
                .map(|path| path.scheduled_bytes)
                .sum::<u64>(),
            report.protocol_payload_bytes,
            "{scenario}: scheduled payload bytes equal dispatched DATA payload"
        );
        assert!(
            report.protocol_payload_bytes >= report.delivered_bytes,
            "{scenario}"
        );
        assert!(
            report.delivered_packets <= report.generated_packets,
            "{scenario}"
        );

        let delivered_bytes_total: u64 = report
            .paths
            .iter()
            .map(|path| path.delivered_bytes_total)
            .sum();
        let delivered_bytes_window: u64 = report
            .paths
            .iter()
            .map(|path| path.delivered_bytes_window)
            .sum();
        let delivered_packets: u64 = report.paths.iter().map(|path| path.delivered_packets).sum();
        assert_eq!(delivered_bytes_total, report.delivered_bytes, "{scenario}");
        assert_eq!(
            delivered_bytes_window, report.delivered_bytes_window,
            "{scenario}"
        );
        assert_eq!(delivered_packets, report.delivered_packets, "{scenario}");

        let window_us = report.measurement_end_us - report.measurement_start_us;
        let expected_bps = (u128::from(report.delivered_bytes_window) * 8 * 1_000_000
            / u128::from(window_us)) as u64;
        assert_eq!(report.throughput_bps_window, expected_bps, "{scenario}");
        let expected_ratio = (u128::from(report.throughput_bps_window) * 1_000_000
            / u128::from(report.sum_path_capacity_bps)) as u64;
        assert_eq!(report.throughput_ratio_ppm, expected_ratio, "{scenario}");

        let protocol_total = report.protocol_overhead_bytes + report.protocol_payload_bytes;
        if protocol_total > 0 {
            let expected = (u128::from(report.protocol_overhead_bytes) * 1_000_000
                / u128::from(protocol_total)) as u64;
            assert_eq!(report.protocol_overhead_ratio_ppm, expected, "{scenario}");
        }
        let wire_overhead = report.protocol_overhead_bytes
            + report.original_data_datagrams * IPV4_UDP_OVERHEAD as u64;
        let wire_total = report.protocol_payload_bytes + wire_overhead;
        if wire_total > 0 {
            let expected = (u128::from(wire_overhead) * 1_000_000 / u128::from(wire_total)) as u64;
            assert_eq!(report.wire_overhead_ratio_ppm, expected, "{scenario}");
        }

        assert!(
            !report.paths.is_empty() && report.paths.len() <= 8,
            "{scenario}"
        );
        assert!(report.events_processed > 0, "{scenario}");
    }
}

#[test]
fn caveat_warnings_are_preserved() {
    let reports = default_reports();
    let sim_003 = reports
        .iter()
        .find(|report| report.scenario == "SIM-003")
        .expect("SIM-003 report");
    assert!(
        sim_003
            .warnings
            .iter()
            .any(|warning| warning.contains("NFR-004") && warning.contains("2000000us")),
        "SIM-003 must keep its heartbeat/NFR-004 caveat: {:?}",
        sim_003.warnings
    );
    let sim_006 = reports
        .iter()
        .find(|report| report.scenario == "SIM-006")
        .expect("SIM-006 report");
    assert!(
        sim_006
            .warnings
            .iter()
            .any(|warning| warning.contains("NFR-003") && warning.contains("wire ratio")),
        "SIM-006 must keep its protocol-vs-wire overhead caveat: {:?}",
        sim_006.warnings
    );
}

#[test]
fn same_seed_produces_identical_reports() {
    for id in ["SIM-002", "SIM-009"] {
        let first = run_scenario(id, 0xABCD_1234).expect("scenario runs");
        let second = run_scenario(id, 0xABCD_1234).expect("scenario runs");
        assert_eq!(first, second, "{id} must be deterministic for a fixed seed");
        assert_eq!(
            serde_json::to_string(&first).unwrap(),
            serde_json::to_string(&second).unwrap(),
            "{id} JSON output must be deterministic"
        );
        assert!(first.all_checks_passed());
    }
}

#[test]
fn different_seeds_change_seeded_outcomes() {
    let first = run_scenario("SIM-005", 1).expect("SIM-005 runs");
    let second = run_scenario("SIM-005", 2).expect("SIM-005 runs");
    assert_eq!(first.seed, 1);
    assert_eq!(second.seed, 2);
    assert!(first.all_checks_passed());
    assert!(second.all_checks_passed());
    assert_ne!(
        first, second,
        "seeded loss/reordering scenarios should vary with the seed"
    );
}

#[test]
fn sim_007_checks_hold_across_loss_patterns() {
    // Seeds chosen so the 30% loss path ends Dead, Suspect, Degraded and
    // recovered Ready respectively; every case must still pass the scenario.
    for seed in [1, 3, 6, 8] {
        let report = run_scenario("SIM-007", seed).expect("SIM-007 runs");
        let failed: Vec<&str> = report
            .checks
            .iter()
            .filter(|check| !check.passed)
            .map(|check| check.id.as_str())
            .collect();
        assert!(
            failed.is_empty(),
            "SIM-007 seed {seed} failed checks: {failed:?}"
        );
    }
}

#[test]
fn scenario_ids_normalize_case_insensitively() {
    let info = normalize_id("  sim-004 ").expect("case-insensitive id");
    assert_eq!(info.id, "SIM-004");
    assert!(normalize_id("SIM-999").is_none());
    assert!(normalize_id("").is_none());
    let err = run_scenario("SIM-999", DEFAULT_SEED).expect_err("unknown scenario");
    assert!(err.to_string().contains("unknown scenario"));
}

#[test]
fn valid_custom_config_runs() {
    let report = simulate(&base_config(), 7).expect("valid config runs");
    assert_eq!(report.scenario, "TEST");
    assert!(report.simulated);
    assert_eq!(report.seed, 7);
    assert!(report.delivered_bytes_window > 0);
    assert_eq!(report.invariant_violations, 0);
    assert_eq!(report.ordering_violations, 0);
}

#[test]
fn config_validation_rejects_invalid_inputs() {
    let base = base_config();
    assert!(simulate(&base, 1).is_ok());

    let err = expect_config_error(&SimConfig::new("T", "zero duration", 0));
    assert!(err.contains("duration"), "{err}");

    let err = expect_config_error(&base.clone().with_measurement_window(900_000, 900_000));
    assert!(err.contains("measurement window"), "{err}");

    let err = expect_config_error(&base.clone().with_measurement_window(100_000, 1_500_000));
    assert!(err.contains("measurement window"), "{err}");

    let err = expect_config_error(&base.clone().with_paths(vec![]));
    assert!(err.contains("at least one path"), "{err}");

    let err = expect_config_error(&base.clone().with_paths(vec![
        PathSpec::new(0, 10_000_000, 20_000),
        PathSpec::new(0, 10_000_000, 20_000),
    ]));
    assert!(err.contains("duplicate path id 0"), "{err}");

    let err = expect_config_error(
        &base
            .clone()
            .with_paths(vec![PathSpec::new(8, 10_000_000, 20_000)]),
    );
    assert!(err.contains("invalid path id 8"), "{err}");

    let nine_paths: Vec<PathSpec> = (0..9)
        .map(|id| PathSpec::new(id, 10_000_000, 20_000))
        .collect();
    let err = expect_config_error(&base.clone().with_paths(nine_paths));
    assert!(err.contains("too many paths"), "{err}");

    let err = expect_config_error(&base.clone().with_paths(vec![PathSpec::new(0, 0, 20_000)]));
    assert!(err.contains("capacity must be non-zero"), "{err}");

    let err = expect_config_error(
        &base
            .clone()
            .with_paths(vec![PathSpec::new(0, 10_000_000, 20_000).with_mtu(78)]),
    );
    assert!(err.contains("too small"), "{err}");

    let err = expect_config_error(&base.clone().with_paths(vec![
        PathSpec::new(0, 10_000_000, 20_000)
            .with_outages(vec![OutageWindow::new(500_000, 500_000)]),
    ]));
    assert!(err.contains("invalid outage window"), "{err}");

    let err = expect_config_error(&base.clone().with_paths(vec![
        PathSpec::new(0, 10_000_000, 20_000)
            .with_outages(vec![OutageWindow::new(500_000, 1_500_000)]),
    ]));
    assert!(err.contains("invalid outage window"), "{err}");

    let err = expect_config_error(
        &base
            .clone()
            .with_source(SourceConfig::new(900_000, 800_000, 5_000_000)),
    );
    assert!(err.contains("invalid source"), "{err}");

    let err = expect_config_error(&base.clone().with_source(SourceConfig::new(0, 900_000, 0)));
    assert!(err.contains("offered rate"), "{err}");

    let err = expect_config_error(
        &base
            .clone()
            .with_source(SourceConfig::new(0, 900_000, 5_000_000).with_payload_len(3)),
    );
    assert!(err.contains("at least 4 bytes"), "{err}");

    let err = expect_config_error(
        &base
            .clone()
            .with_source(SourceConfig::new(0, 900_000, 5_000_000).with_payload_len(70_000)),
    );
    assert!(err.contains("transport limit"), "{err}");

    let mut heartbeat = base.clone();
    heartbeat.heartbeats = true;
    heartbeat.heartbeat_interval_us = 0;
    let err = expect_config_error(&heartbeat);
    assert!(err.contains("heartbeat interval"), "{err}");

    let mut backoff = base.clone();
    backoff.reconnect_enabled = true;
    backoff.reconnect_initial_backoff_us = 0;
    let err = expect_config_error(&backoff);
    assert!(err.contains("reconnect backoff"), "{err}");

    let err = expect_config_error(
        &base
            .clone()
            .with_server_down_windows(vec![OutageWindow::new(0, 100_000)]),
    );
    assert!(err.contains("server-down window"), "{err}");

    let err = expect_config_error(&base.clone().with_server_down_windows(vec![
        OutageWindow::new(100_000, 400_000),
        OutageWindow::new(300_000, 500_000),
    ]));
    assert!(err.contains("server-down window"), "{err}");

    let err = expect_config_error(&base.clone().with_oversize_probe(2_000_000, 0, 1_302));
    assert!(err.contains("beyond the run"), "{err}");

    let err = expect_config_error(&base.clone().with_oversize_probe(500_000, 3, 1_302));
    assert!(err.contains("unknown path"), "{err}");

    let err = expect_config_error(&base.clone().with_oversize_probe(500_000, 0, 100));
    assert!(err.contains("would fit"), "{err}");

    let bad_scheduler = SchedulerConfig {
        queue_max_packets: 0,
        ..SchedulerConfig::default()
    };
    let err = expect_config_error(&base.clone().with_scheduler(bad_scheduler));
    assert!(err.contains("scheduler"), "{err}");
}
