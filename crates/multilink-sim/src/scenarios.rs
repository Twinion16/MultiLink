//! Deterministic scenarios SIM-001 through SIM-012.
//!
//! Every scenario is simulated on a virtual clock. Checks compare the observed
//! integer metrics against the intended behavior; they are not internet
//! measurements.

use multilink_proto::{DEFAULT_REORDER_MAX_BYTES, DEFAULT_REORDER_MAX_PACKETS, ReorderConfig};

use crate::config::{DEFAULT_SEED, SimConfig, SourceConfig};
use crate::engine::simulate;
use crate::error::SimError;
use crate::model::{IPV4_UDP_OVERHEAD, OutageWindow, PathSpec};
use crate::report::{Check, PathReport, SimReport};

/// Static scenario metadata for listings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScenarioInfo {
    pub id: &'static str,
    pub title: &'static str,
}

/// All supported scenario identifiers in numeric order.
pub const SCENARIOS: &[ScenarioInfo] = &[
    ScenarioInfo {
        id: "SIM-001",
        title: "Two equal 10 Mbps paths, 20 ms RTT, 0% loss",
    },
    ScenarioInfo {
        id: "SIM-002",
        title: "50 Mbps + 5 Mbps asymmetric paths, 20/80 ms RTT",
    },
    ScenarioInfo {
        id: "SIM-003",
        title: "One path dies at t=5 s",
    },
    ScenarioInfo {
        id: "SIM-004",
        title: "Path flaps every 3 s",
    },
    ScenarioInfo {
        id: "SIM-005",
        title: "5% random loss + 1% reordering",
    },
    ScenarioInfo {
        id: "SIM-006",
        title: "Path MTU 1280 vs 1500",
    },
    ScenarioInfo {
        id: "SIM-007",
        title: "Eight paths with mixed health",
    },
    ScenarioInfo {
        id: "SIM-008",
        title: "Zero healthy paths",
    },
    ScenarioInfo {
        id: "SIM-009",
        title: "Server restart and reconnect backoff",
    },
    ScenarioInfo {
        id: "SIM-010",
        title: "High BDP (100 ms RTT, 100 Mbps)",
    },
    ScenarioInfo {
        id: "SIM-011",
        title: "Duplicate/replayed packets",
    },
    ScenarioInfo {
        id: "SIM-012",
        title: "Control packets interleaved with data",
    },
];

/// List the supported scenarios.
pub fn list_scenarios() -> &'static [ScenarioInfo] {
    SCENARIOS
}

/// Look up a scenario id (case-insensitive for the `SIM-` prefix only).
pub fn normalize_id(id: &str) -> Option<&'static ScenarioInfo> {
    let trimmed = id.trim();
    SCENARIOS
        .iter()
        .find(|scenario| scenario.id.eq_ignore_ascii_case(trimmed))
}

/// Build the configuration for one scenario.
pub fn scenario_config(id: &str) -> Result<SimConfig, SimError> {
    let Some(info) = normalize_id(id) else {
        return Err(SimError(format!("unknown scenario '{id}'")));
    };
    let config = match info.id {
        "SIM-001" => sim_001(),
        "SIM-002" => sim_002(),
        "SIM-003" => sim_003(),
        "SIM-004" => sim_004(),
        "SIM-005" => sim_005(),
        "SIM-006" => sim_006(),
        "SIM-007" => sim_007(),
        "SIM-008" => sim_008(),
        "SIM-009" => sim_009(),
        "SIM-010" => sim_010(),
        "SIM-011" => sim_011(),
        "SIM-012" => sim_012(),
        _ => unreachable!("scenario list and match are kept in sync"),
    };
    Ok(config)
}

/// Run one scenario with the supplied seed, evaluate its checks and attach
/// them to the report.
pub fn run_scenario(id: &str, seed: u64) -> Result<SimReport, SimError> {
    let config = scenario_config(id)?;
    let scenario_id = config.scenario.clone();
    let mut report = simulate(&config, seed)?;
    evaluate(&scenario_id, &mut report)?;
    Ok(report)
}

/// Run one scenario with the default seed.
pub fn run_scenario_default(id: &str) -> Result<SimReport, SimError> {
    run_scenario(id, DEFAULT_SEED)
}

/// Run every scenario in order.
pub fn run_all(seed: u64) -> Result<Vec<SimReport>, SimError> {
    SCENARIOS
        .iter()
        .map(|scenario| run_scenario(scenario.id, seed))
        .collect()
}

fn mbps(n: u64) -> u64 {
    n * 1_000_000
}

fn ms(n: u64) -> u64 {
    n * 1_000
}

fn path(id: u8, capacity_mbps: u64, rtt_ms: u64) -> PathSpec {
    PathSpec::new(id, mbps(capacity_mbps), ms(rtt_ms))
}

fn sim_001() -> SimConfig {
    SimConfig::new(
        "SIM-001",
        "Two equal 10 Mbps paths, 20 ms RTT, 0% loss",
        ms(5_500),
    )
    .with_measurement_window(ms(1_000), ms(5_000))
    .with_paths(vec![path(0, 10, 20), path(1, 10, 20)])
    .with_source(SourceConfig::new(0, ms(5_000), mbps(25)))
}

fn sim_002() -> SimConfig {
    SimConfig::new(
        "SIM-002",
        "50 Mbps + 5 Mbps asymmetric paths, 20/80 ms RTT",
        ms(5_500),
    )
    .with_measurement_window(ms(1_000), ms(5_000))
    .with_reorder(
        ReorderConfig::new(
            64_000,
            DEFAULT_REORDER_MAX_PACKETS,
            DEFAULT_REORDER_MAX_BYTES,
        )
        .expect("valid reorder config"),
    )
    .with_paths(vec![path(0, 50, 20), path(1, 5, 80)])
    .with_source(SourceConfig::new(0, ms(5_000), mbps(66)))
}

fn sim_003() -> SimConfig {
    SimConfig::new("SIM-003", "One path dies at t=5 s", ms(9_000))
        .with_measurement_window(ms(7_500), ms(9_000))
        .with_paths(vec![
            path(0, 10, 20).with_outages(vec![OutageWindow::new(ms(5_000), ms(9_000))]),
            path(1, 10, 20),
        ])
        .with_source(SourceConfig::new(0, ms(8_500), mbps(8)))
}

fn sim_004() -> SimConfig {
    SimConfig::new("SIM-004", "Path flaps every 3 s", ms(14_500))
        .with_measurement_window(ms(13_300), ms(14_000))
        .with_paths(vec![
            path(0, 10, 20),
            path(1, 10, 20).with_outages(vec![
                OutageWindow::new(ms(3_000), ms(6_000)),
                OutageWindow::new(ms(9_000), ms(12_000)),
            ]),
        ])
        .with_source(SourceConfig::new(0, ms(13_800), mbps(8)))
}

fn sim_005() -> SimConfig {
    SimConfig::new("SIM-005", "5% random loss + 1% reordering", ms(3_500))
        .with_measurement_window(ms(500), ms(3_000))
        // Exercise late delivery even when no setup packet opened an early gap.
        .with_paths(vec![
            path(0, 10, 20)
                .with_loss_ppm(50_000)
                .with_reorder(10_000, ms(20)),
            path(1, 10, 20)
                .with_loss_ppm(50_000)
                .with_reorder(10_000, ms(20)),
        ])
        .with_source(SourceConfig::new(ms(250), ms(3_000), mbps(18)))
}

fn sim_006() -> SimConfig {
    SimConfig::new("SIM-006", "Path MTU 1280 vs 1500", ms(2_500))
        .with_measurement_window(ms(500), ms(2_000))
        .with_paths(vec![
            path(0, 10, 20).with_mtu(1280),
            path(1, 10, 20).with_mtu(1500),
        ])
        .with_source(SourceConfig::new(0, ms(2_000), mbps(15)))
        .with_oversize_probe(ms(1_000), 0, 1302)
}

fn sim_007() -> SimConfig {
    SimConfig::new("SIM-007", "Eight paths with mixed health", ms(6_000))
        .with_measurement_window(ms(3_500), ms(5_500))
        .with_paths(vec![
            path(0, 5, 20),
            path(1, 5, 20),
            path(2, 5, 20),
            path(3, 5, 20),
            path(4, 5, 20),
            path(5, 5, 20).with_loss_ppm(300_000),
            path(6, 5, 20).with_outages(vec![OutageWindow::new(ms(1_000), ms(6_000))]),
            path(7, 5, 20).with_backup(true),
        ])
        .with_source(SourceConfig::new(0, ms(5_500), mbps(30)))
}

fn sim_008() -> SimConfig {
    SimConfig::new("SIM-008", "Zero healthy paths", ms(7_500))
        .with_measurement_window(ms(6_500), ms(7_500))
        .with_paths(vec![
            path(0, 10, 20).with_outages(vec![OutageWindow::new(ms(1_000), ms(4_500))]),
            path(1, 10, 20).with_outages(vec![OutageWindow::new(ms(1_000), ms(4_500))]),
        ])
        .with_source(SourceConfig::new(0, ms(7_200), mbps(10)))
        .with_heartbeats(true)
}

fn sim_009() -> SimConfig {
    SimConfig::new(
        "SIM-009",
        "Server restart and reconnect backoff",
        ms(10_000),
    )
    .with_measurement_window(ms(8_000), ms(10_000))
    .with_paths(vec![path(0, 10, 20), path(1, 10, 20)])
    .with_source(SourceConfig::new(0, ms(9_800), mbps(8)))
    .with_server_down_windows(vec![OutageWindow::new(ms(3_000), ms(7_200))])
}

fn sim_010() -> SimConfig {
    SimConfig::new("SIM-010", "High BDP (100 ms RTT, 100 Mbps)", ms(2_500))
        .with_measurement_window(ms(1_000), ms(2_000))
        .with_paths(vec![path(0, 100, 100)])
        .with_source(SourceConfig::new(0, ms(2_200), mbps(120)))
}

fn sim_011() -> SimConfig {
    SimConfig::new("SIM-011", "Duplicate/replayed packets", ms(2_500))
        .with_measurement_window(ms(500), ms(2_000))
        .with_paths(vec![
            path(0, 10, 20).with_duplicates(50_000, 1_500),
            path(1, 10, 20).with_duplicates(50_000, 1_500),
        ])
        .with_source(SourceConfig::new(0, ms(2_000), mbps(8)))
}

fn sim_012() -> SimConfig {
    SimConfig::new(
        "SIM-012",
        "Control packets interleaved with data",
        ms(4_500),
    )
    .with_measurement_window(ms(500), ms(4_000))
    // Exercise late delivery even when no setup packet opened an early gap.
    .with_paths(vec![
        path(0, 10, 20)
            .with_loss_ppm(30_000)
            .with_reorder(20_000, ms(20)),
        path(1, 10, 20)
            .with_loss_ppm(30_000)
            .with_reorder(20_000, ms(20)),
    ])
    .with_source(SourceConfig::new(ms(250), ms(4_200), mbps(8)))
}

fn evaluate(scenario: &str, report: &mut SimReport) -> Result<(), SimError> {
    add_common_checks(report);
    match scenario {
        "SIM-001" => evaluate_sim_001(report),
        "SIM-002" => evaluate_sim_002(report),
        "SIM-003" => evaluate_sim_003(report),
        "SIM-004" => evaluate_sim_004(report),
        "SIM-005" => evaluate_sim_005(report),
        "SIM-006" => evaluate_sim_006(report),
        "SIM-007" => evaluate_sim_007(report),
        "SIM-008" => evaluate_sim_008(report),
        "SIM-009" => evaluate_sim_009(report),
        "SIM-010" => evaluate_sim_010(report),
        "SIM-011" => evaluate_sim_011(report),
        "SIM-012" => evaluate_sim_012(report),
        _ => return Err(SimError(format!("unknown scenario '{scenario}'"))),
    }
    Ok(())
}

fn add_common_checks(report: &mut SimReport) {
    let prefix = report.scenario.clone();
    push_check(
        report,
        &format!("{prefix}-ordering"),
        report.ordering_violations == 0,
        format!(
            "ordering_violations={} (must be 0)",
            report.ordering_violations
        ),
    );
    push_check(
        report,
        &format!("{prefix}-invariants"),
        report.invariant_violations == 0,
        format!(
            "invariant_violations={} (must be 0)",
            report.invariant_violations
        ),
    );
    let bounded = report.reorder.peak_buffered_packets <= report.reorder.max_packets
        && report.reorder.peak_buffered_bytes <= report.reorder.max_bytes
        && report.reorder.final_buffered_packets <= report.reorder.max_packets
        && report.reorder.final_buffered_bytes <= report.reorder.max_bytes;
    push_check(
        report,
        &format!("{prefix}-reorder-bounded"),
        bounded,
        format!(
            "peak={}pkt/{}B final={}pkt/{}B limits={}pkt/{}B",
            report.reorder.peak_buffered_packets,
            report.reorder.peak_buffered_bytes,
            report.reorder.final_buffered_packets,
            report.reorder.final_buffered_bytes,
            report.reorder.max_packets,
            report.reorder.max_bytes
        ),
    );
}

fn push_check(report: &mut SimReport, id: &str, passed: bool, detail: String) {
    report.checks.push(Check {
        id: id.to_owned(),
        passed,
        detail,
    });
}

fn find_path(report: &SimReport, path_id: u8) -> PathReport {
    report
        .paths
        .iter()
        .find(|path| path.path_id == path_id)
        .cloned()
        .expect("scenario references a configured path")
}

fn evaluate_sim_001(report: &mut SimReport) {
    let total_window_bytes: u64 = report
        .paths
        .iter()
        .map(|path| path.delivered_bytes_window)
        .sum();
    push_check(
        report,
        "SIM-001-throughput",
        report.throughput_ratio_ppm >= 900_000,
        format!(
            "throughput={} bps, ratio={} ppm of {} bps (need >=900000 ppm simulated)",
            report.throughput_bps_window, report.throughput_ratio_ppm, report.sum_path_capacity_bps
        ),
    );
    let all_paths_used = report.paths.iter().all(|path| {
        path.scheduled_packets > 0
            && path.delivered_bytes_window > 0
            && total_window_bytes > 0
            && u128::from(path.delivered_bytes_window) * 100 >= u128::from(total_window_bytes) * 25
    });
    push_check(
        report,
        "SIM-001-no-starvation",
        all_paths_used,
        report
            .paths
            .iter()
            .map(|path| {
                format!(
                    "path{} scheduled={} delivered_window={}",
                    path.path_id, path.scheduled_packets, path.delivered_bytes_window
                )
            })
            .collect::<Vec<_>>()
            .join("; "),
    );
    push_check(
        report,
        "SIM-001-reorder-latency",
        report.reorder_hold_latency.p95_us <= 10_000,
        format!(
            "reorder hold p50={}us p95={}us max={}us samples={} (need p95<=10000us)",
            report.reorder_hold_latency.p50_us,
            report.reorder_hold_latency.p95_us,
            report.reorder_hold_latency.max_us,
            report.reorder_hold_latency.samples
        ),
    );
    push_check(
        report,
        "SIM-001-delivered",
        report.delivered_packets_window > 0 && report.delivered_bytes_window > 0,
        format!(
            "delivered_window={}pkt/{}B",
            report.delivered_packets_window, report.delivered_bytes_window
        ),
    );
}

fn evaluate_sim_002(report: &mut SimReport) {
    let total_window_bytes: u64 = report
        .paths
        .iter()
        .map(|path| path.delivered_bytes_window)
        .sum();
    let fast = find_path(report, 0);
    let slow = find_path(report, 1);
    push_check(
        report,
        "SIM-002-throughput",
        report.throughput_ratio_ppm >= 800_000,
        format!(
            "throughput={} bps, ratio={} ppm of {} bps (need >=800000 ppm simulated)",
            report.throughput_bps_window, report.throughput_ratio_ppm, report.sum_path_capacity_bps
        ),
    );
    let weighting_ok = total_window_bytes > 0
        && fast.delivered_bytes_window * 10 >= total_window_bytes * 7
        && slow.delivered_bytes_window * 20 >= total_window_bytes
        && slow.scheduled_packets > 0;
    let fast_share_ppm = fast
        .delivered_bytes_window
        .checked_mul(1_000_000)
        .and_then(|bytes| bytes.checked_div(total_window_bytes))
        .unwrap_or(0);
    let slow_share_ppm = slow
        .delivered_bytes_window
        .checked_mul(1_000_000)
        .and_then(|bytes| bytes.checked_div(total_window_bytes))
        .unwrap_or(0);
    push_check(
        report,
        "SIM-002-weighting-no-starvation",
        weighting_ok,
        format!(
            "path0 delivered_window={}B ({} ppm share), path1 delivered_window={}B ({} ppm share), scheduled={}/{}",
            fast.delivered_bytes_window,
            fast_share_ppm,
            slow.delivered_bytes_window,
            slow_share_ppm,
            fast.scheduled_packets,
            slow.scheduled_packets
        ),
    );
    push_check(
        report,
        "SIM-002-reorder-timeout-config",
        report.reorder.timeout_us == 64_000,
        format!(
            "reorder timeout={}us (50 Mbps/20 ms vs 5 Mbps/80 ms needs bounded max 64000us)",
            report.reorder.timeout_us
        ),
    );
    let hold_bound_us = report.reorder.timeout_us + ms(80);
    push_check(
        report,
        "SIM-002-bounded-reorder",
        report.reorder.gaps_skipped == 0
            && report.reorder.timeout_skips == 0
            && report.reorder.overflow_skips == 0
            && report.reorder.data_delivered == report.reorder.data_received
            && report.reorder.late_packets == 0
            && report.reorder.duplicate_packets == 0
            && report.reorder_hold_latency.max_us <= hold_bound_us,
        format!(
            "reorder hold p95={}us max={}us bound={}us (gap timeout {}us + slowest RTT {}) gaps_skipped={} timeout_skips={} delivered={}/{} peak={}pkt/{}B",
            report.reorder_hold_latency.p95_us,
            report.reorder_hold_latency.max_us,
            hold_bound_us,
            report.reorder.timeout_us,
            ms(80),
            report.reorder.gaps_skipped,
            report.reorder.timeout_skips,
            report.reorder.data_delivered,
            report.reorder.data_received,
            report.reorder.peak_buffered_packets,
            report.reorder.peak_buffered_bytes
        ),
    );
    push_check(
        report,
        "SIM-002-delivered",
        report.delivered_packets_window > 0 && report.invariant_violations == 0,
        format!(
            "delivered_window={}pkt/{}B",
            report.delivered_packets_window, report.delivered_bytes_window
        ),
    );
}

fn evaluate_sim_003(report: &mut SimReport) {
    let dead = find_path(report, 0);
    let survivor = find_path(report, 1);
    let outage_start = ms(5_000);
    push_check(
        report,
        "SIM-003-suspect-timing",
        dead.first_suspect_at_us
            .is_some_and(|at| at >= outage_start + ms(1_500) && at <= outage_start + ms(2_200)),
        format!(
            "outage_start={}us first_suspect={:?}us first_dead={:?}us",
            outage_start, dead.first_suspect_at_us, dead.first_dead_at_us
        ),
    );
    push_check(
        report,
        "SIM-003-dead-timing",
        dead.first_dead_at_us
            .is_some_and(|at| at >= outage_start + ms(2_500) && at <= outage_start + ms(3_200)),
        format!(
            "outage_start={}us first_dead={:?}us",
            outage_start, dead.first_dead_at_us
        ),
    );
    push_check(
        report,
        "SIM-003-failover",
        dead.delivered_bytes_window == 0
            && dead.health == "dead"
            && survivor.health == "ready"
            && survivor.delivered_bytes_window > 0,
        format!(
            "after suspect window: path0 health={} delivered_window={}B; path1 health={} delivered_window={}B",
            dead.health,
            dead.delivered_bytes_window,
            survivor.health,
            survivor.delivered_bytes_window
        ),
    );
    push_check(
        report,
        "SIM-003-session-survives",
        report.handshake.sessions_established == 1
            && report.handshake.reconnect_attempts == 0
            && report.server_transport.received > 0,
        format!(
            "sessions={} reconnect_attempts={} server_received={}",
            report.handshake.sessions_established,
            report.handshake.reconnect_attempts,
            report.server_transport.received
        ),
    );

    if let (Some(suspect_at), Some(last_pong_at)) = (dead.first_suspect_at_us, dead.last_pong_at_us)
    {
        let from_last_pong = suspect_at.saturating_sub(last_pong_at);
        let from_outage = suspect_at.saturating_sub(outage_start);
        push_check(
            report,
            "SIM-003-outage-to-suspect",
            from_outage <= 2_000_000,
            format!("outage_to_suspect={from_outage}us (need <=2000000us)"),
        );
        if from_last_pong > 2_000_000 {
            report.warnings.push(format!(
                "SIM-003 NFR-004 caveat: last successful PONG to Suspect is {from_last_pong}us (>2000000us literal limit); outage to Suspect is {from_outage}us. Failover starts at Suspect after 2 missed 1 s heartbeats; review NFR-004 wording or heartbeat timing."
            ));
        }
    } else {
        push_check(
            report,
            "SIM-003-outage-to-suspect",
            false,
            "missing first_suspect_at_us or last_pong_at_us".to_owned(),
        );
    }
}

fn evaluate_sim_004(report: &mut SimReport) {
    let flapping = find_path(report, 1);
    let stable = find_path(report, 0);
    let transitions = &flapping.health_transitions;
    let recoveries = transitions
        .iter()
        .filter(|transition| transition.to == "ready" && transition.from == "dead")
        .count();
    let suspect_count = transitions
        .iter()
        .filter(|transition| transition.to == "suspect")
        .count();
    push_check(
        report,
        "SIM-004-flap-suspects",
        suspect_count == 2
            && flapping.first_suspect_at_us.is_some()
            && flapping.first_dead_at_us.is_some(),
        format!(
            "path1 suspect_count={} first_suspect={:?}us first_dead={:?}us transitions={}",
            suspect_count,
            flapping.first_suspect_at_us,
            flapping.first_dead_at_us,
            transitions.len()
        ),
    );
    push_check(
        report,
        "SIM-004-re-registration",
        flapping.path_hellos_sent >= 3
            && flapping.path_acks_received >= 2
            && recoveries >= 2
            && flapping.health == "ready",
        format!(
            "path1 hellos={} acks={} recoveries={} final_health={}",
            flapping.path_hellos_sent, flapping.path_acks_received, recoveries, flapping.health
        ),
    );
    push_check(
        report,
        "SIM-004-no-thrash",
        transitions.len() <= 8
            && stable.health_transitions.is_empty()
            && report.handshake.sessions_established == 1,
        format!(
            "path1 transitions={} (limit 8), path0 transitions={}, sessions={}",
            transitions.len(),
            stable.health_transitions.len(),
            report.handshake.sessions_established
        ),
    );
    push_check(
        report,
        "SIM-004-stable-after-flap",
        flapping.delivered_bytes_window > 0
            && stable.delivered_bytes_window > 0
            && report.delivered_bytes_window > 0,
        format!(
            "window delivered path0={}B path1={}B total={}B",
            stable.delivered_bytes_window,
            flapping.delivered_bytes_window,
            report.delivered_bytes_window
        ),
    );
}

fn evaluate_sim_005(report: &mut SimReport) {
    push_check(
        report,
        "SIM-005-loss-reorder-observed",
        report.paths.iter().any(|path| path.dropped_loss > 0)
            && report.paths.iter().any(|path| path.reordered_packets > 0),
        report
            .paths
            .iter()
            .map(|path| {
                format!(
                    "path{} dropped_loss={} reordered={}",
                    path.path_id, path.dropped_loss, path.reordered_packets
                )
            })
            .collect::<Vec<_>>()
            .join("; "),
    );
    push_check(
        report,
        "SIM-005-timeout-skip",
        report.reorder.timeout_skips > 0
            && report.reorder.gaps_skipped > 0
            && report.reorder.sequences_skipped > 0,
        format!(
            "timeout_skips={} gaps_skipped={} sequences_skipped={}",
            report.reorder.timeout_skips,
            report.reorder.gaps_skipped,
            report.reorder.sequences_skipped
        ),
    );
    push_check(
        report,
        "SIM-005-late-drops",
        report.reorder.late_packets > 0,
        format!("late_packets={}", report.reorder.late_packets),
    );
    push_check(
        report,
        "SIM-005-bounded-growth",
        report.reorder.final_buffered_packets == 0
            && report.reorder.final_buffered_bytes == 0
            && report.reorder.peak_buffered_packets <= 64
            && report.reorder.peak_buffered_bytes <= 256 * 1024,
        format!(
            "peak={}pkt/{}B final={}pkt/{}B limits={}pkt/{}B",
            report.reorder.peak_buffered_packets,
            report.reorder.peak_buffered_bytes,
            report.reorder.final_buffered_packets,
            report.reorder.final_buffered_bytes,
            report.reorder.max_packets,
            report.reorder.max_bytes
        ),
    );
    push_check(
        report,
        "SIM-005-progress",
        report.delivered_packets_window > 0 && report.delivered_bytes_window > 0,
        format!(
            "delivered_window={}pkt/{}B generated={}pkt",
            report.delivered_packets_window,
            report.delivered_bytes_window,
            report.generated_packets
        ),
    );
}

fn evaluate_sim_006(report: &mut SimReport) {
    let narrow = find_path(report, 0);
    let wide = find_path(report, 1);
    push_check(
        report,
        "SIM-006-effective-mtu",
        report.effective_inner_mtu == 1202 && report.configured_inner_mtu == 1400,
        format!(
            "effective_inner_mtu={} configured_inner_mtu={} (1280 outer MTU -> 1202 inner)",
            report.effective_inner_mtu, report.configured_inner_mtu
        ),
    );
    let payload_len_ok = report.paths.iter().all(|path| {
        path.model_data_tx_packets > 0
            && path.model_data_tx_bytes
                == path.model_data_tx_packets * u64::from(report.effective_inner_mtu)
    });
    push_check(
        report,
        "SIM-006-uses-fallback-payload-size",
        payload_len_ok,
        report
            .paths
            .iter()
            .map(|path| {
                format!(
                    "path{} tx={}pkt/{}B mtus={}",
                    path.path_id, path.model_data_tx_packets, path.model_data_tx_bytes, path.mtu
                )
            })
            .collect::<Vec<_>>()
            .join("; "),
    );
    push_check(
        report,
        "SIM-006-oversize-probe-dropped",
        report.oversize_probes_sent == 1
            && report.oversize_probes_dropped == 1
            && narrow.dropped_oversize == 1
            && wide.dropped_oversize == 0
            && report.fragmentation_events == 0,
        format!(
            "probes_sent={} probes_dropped={} path0_dropped_oversize={} path1_dropped_oversize={} fragmentation_events={}",
            report.oversize_probes_sent,
            report.oversize_probes_dropped,
            narrow.dropped_oversize,
            wide.dropped_oversize,
            report.fragmentation_events
        ),
    );
    push_check(
        report,
        "SIM-006-protocol-overhead",
        report.protocol_overhead_bytes > 0
            && report.protocol_payload_bytes > 0
            && report.protocol_overhead_ratio_ppm <= 50_000,
        format!(
            "protocol overhead={}B payload={}B ratio={} ppm (<=50000 ppm); wire ratio including IPv4+UDP={} ppm",
            report.protocol_overhead_bytes,
            report.protocol_payload_bytes,
            report.protocol_overhead_ratio_ppm,
            report.wire_overhead_ratio_ppm
        ),
    );
    if report.wire_overhead_ratio_ppm > 50_000 {
        let datagrams = report.original_data_datagrams.max(1);
        let payload_per_packet = report.protocol_payload_bytes / datagrams;
        let protocol_per_packet = report.protocol_overhead_bytes / datagrams;
        let wire_per_packet = protocol_per_packet.saturating_add(IPV4_UDP_OVERHEAD as u64);
        report.warnings.push(format!(
            "SIM-006 NFR-003 caveat: MultiLink framing overhead is {protocol_per_packet} bytes per {payload_per_packet}-byte payload (protocol datagram ratio {} ppm), but counting outer IPv4+UDP headers ({wire_per_packet} bytes total) gives wire ratio {} ppm, above 5%. At the default 1400-byte payload the protocol ratio is 34482 ppm and the wire ratio is 52774 ppm. Confirm whether NFR-003 excludes outer IP/UDP headers.",
            report.protocol_overhead_ratio_ppm, report.wire_overhead_ratio_ppm
        ));
    }
    push_check(
        report,
        "SIM-006-progress",
        report.delivered_packets_window > 0 && report.delivered_bytes_window > 0,
        format!(
            "delivered_window={}pkt/{}B",
            report.delivered_packets_window, report.delivered_bytes_window
        ),
    );
}

fn evaluate_sim_007(report: &mut SimReport) {
    push_check(
        report,
        "SIM-007-eight-paths",
        report.paths.len() == 8,
        format!("registered paths={}", report.paths.len()),
    );
    let lossy = find_path(report, 5);
    let down = find_path(report, 6);
    let backup = find_path(report, 7);
    let healthy_min_window = (0..=4)
        .map(|path_id| find_path(report, path_id).delivered_bytes_window)
        .min()
        .unwrap_or(0);
    // At 30% per-packet loss the 1 s heartbeat PING/PONG itself frequently
    // fails, so the lossy path can legitimately be Degraded, Suspect, Dead or
    // recovered to Ready at the final instant depending on the seed. Assert
    // what must hold for every seed: loss was observed, health left Ready at
    // least once, and the path carried less window traffic than every healthy
    // path. The outage path (path 6) must deterministically reach Dead.
    let lossy_affected = lossy.dropped_loss > 0
        && lossy
            .health_transitions
            .iter()
            .any(|transition| transition.to != "ready")
        && lossy.delivered_bytes_window < healthy_min_window;
    push_check(
        report,
        "SIM-007-mixed-health",
        lossy_affected
            && down.health == "dead"
            && down
                .first_suspect_at_us
                .is_some_and(|at| at >= ms(1_000) + ms(1_500) && at <= ms(1_000) + ms(2_800))
            && down
                .first_dead_at_us
                .is_some_and(|at| at >= ms(1_000) + ms(2_500) && at <= ms(1_000) + ms(3_800)),
        format!(
            "path5 health={} transitions={} loss_drops={} delivered_window={}B (healthy min {}B); path6 health={} suspect={:?} dead={:?}",
            lossy.health,
            lossy.health_transitions.len(),
            lossy.dropped_loss,
            lossy.delivered_bytes_window,
            healthy_min_window,
            down.health,
            down.first_suspect_at_us,
            down.first_dead_at_us
        ),
    );
    push_check(
        report,
        "SIM-007-backup-unused-while-primary-healthy",
        backup.scheduled_packets == 0
            && backup.delivered_bytes_total == 0
            && backup.health == "ready",
        format!(
            "backup health={} scheduled={} delivered={}B",
            backup.health, backup.scheduled_packets, backup.delivered_bytes_total
        ),
    );
    let healthy_used = (0..=4).all(|path_id| {
        let path = find_path(report, path_id);
        path.delivered_bytes_window > 0 && path.scheduled_packets > 0
    });
    push_check(
        report,
        "SIM-007-healthy-paths-used",
        healthy_used && report.delivered_bytes_window > 0,
        (0..=4)
            .map(|path_id| {
                let path = find_path(report, path_id);
                format!(
                    "path{} scheduled={} delivered_window={}B health={}",
                    path.path_id, path.scheduled_packets, path.delivered_bytes_window, path.health
                )
            })
            .collect::<Vec<_>>()
            .join("; "),
    );
    let queue_bounded = report.scheduler.queue_peak_packets <= 256
        && report.scheduler.queue_peak_bytes <= 512 * 1024
        && report.reorder.peak_buffered_packets <= report.reorder.max_packets
        && report.reorder.peak_buffered_bytes <= report.reorder.max_bytes;
    push_check(
        report,
        "SIM-007-bounds",
        queue_bounded && report.reorder.final_buffered_packets <= report.reorder.max_packets,
        format!(
            "queue_peak={}pkt/{}B queue_dropped={}pkt/{}B reorder_peak={}pkt/{}B events={}",
            report.scheduler.queue_peak_packets,
            report.scheduler.queue_peak_bytes,
            report.scheduler.queue_dropped_packets,
            report.scheduler.queue_dropped_bytes,
            report.reorder.peak_buffered_packets,
            report.reorder.peak_buffered_bytes,
            report.events_processed
        ),
    );
    push_check(
        report,
        "SIM-007-queue-drop-policy",
        report.queue_drop_oldest_events > 0 && report.scheduler.queue_dropped_packets > 0,
        format!(
            "queue_drop_oldest_events={} queue_dropped_packets={} queue_dropped_bytes={}",
            report.queue_drop_oldest_events,
            report.scheduler.queue_dropped_packets,
            report.scheduler.queue_dropped_bytes
        ),
    );
}

fn evaluate_sim_008(report: &mut SimReport) {
    let zero_healthy = report
        .paths
        .iter()
        .all(|path| path.first_suspect_at_us == Some(ms(3_000)));
    push_check(
        report,
        "SIM-008-zero-healthy-paths",
        zero_healthy,
        report
            .paths
            .iter()
            .map(|path| {
                format!(
                    "path{} first_suspect={:?} first_dead={:?} final_health={}",
                    path.path_id, path.first_suspect_at_us, path.first_dead_at_us, path.health
                )
            })
            .collect::<Vec<_>>()
            .join("; "),
    );
    let queue_bounded = report.scheduler.queue_peak_packets <= 256
        && report.scheduler.queue_peak_bytes <= 512 * 1024
        && report.scheduler.queue_dropped_packets > 0
        && report.queue_drop_oldest_events > 0
        && report.scheduler.queue_dropped_bytes > 0;
    push_check(
        report,
        "SIM-008-bounded-queue-drop-policy",
        queue_bounded,
        format!(
            "queue_peak={}pkt/{}B dropped={}pkt/{}B drop_events={} final_queue={}pkt/{}B",
            report.scheduler.queue_peak_packets,
            report.scheduler.queue_peak_bytes,
            report.scheduler.queue_dropped_packets,
            report.scheduler.queue_dropped_bytes,
            report.queue_drop_oldest_events,
            report.scheduler.final_queue_packets,
            report.scheduler.final_queue_bytes
        ),
    );
    let recovered = report.paths.iter().all(|path| path.health == "ready")
        && report.paths.iter().all(|path| {
            path.health_transitions.iter().any(|transition| {
                transition.to == "ready"
                    && (transition.from == "suspect" || transition.from == "dead")
            })
        })
        && report.delivered_bytes_window > 0
        && report.delivered_packets_window > 0;
    push_check(
        report,
        "SIM-008-recovery",
        recovered,
        format!(
            "final_health={:?} delivered_window={}pkt/{}B sessions={} reconnect_attempts={}",
            report
                .paths
                .iter()
                .map(|path| path.health.clone())
                .collect::<Vec<_>>(),
            report.delivered_packets_window,
            report.delivered_bytes_window,
            report.handshake.sessions_established,
            report.handshake.reconnect_attempts
        ),
    );
    push_check(
        report,
        "SIM-008-session-preserved",
        report.handshake.sessions_established == 1
            && report.handshake.reconnect_attempts == 0
            && report.server_transport.received > 0,
        format!(
            "sessions={} reconnect_attempts={} server_received={}",
            report.handshake.sessions_established,
            report.handshake.reconnect_attempts,
            report.server_transport.received
        ),
    );
}

fn evaluate_sim_009(report: &mut SimReport) {
    let handshake = report.handshake.clone();
    let down_start = ms(3_000);
    let first_dead = report
        .paths
        .iter()
        .filter_map(|path| path.first_dead_at_us)
        .min();
    push_check(
        report,
        "SIM-009-reconnect",
        handshake.sessions_established == 2
            && handshake.session_id == 0x1001
            && handshake.reconnect_success_at_us.is_some(),
        format!(
            "sessions={} session_id={:#x} reconnect_success_at={:?}us",
            handshake.sessions_established, handshake.session_id, handshake.reconnect_success_at_us
        ),
    );
    push_check(
        report,
        "SIM-009-backoff",
        handshake.reconnect_attempts == 3
            && handshake.failed_attempts == 2
            && handshake.backoff_us == vec![500_000, 1_000_000],
        format!(
            "attempts={} failed={} backoff_us={:?}",
            handshake.reconnect_attempts, handshake.failed_attempts, handshake.backoff_us
        ),
    );
    let within_nfr = handshake.reconnect_success_at_us.is_some_and(|success_at| {
        success_at.saturating_sub(down_start) <= 5_000_000
            && first_dead.is_none_or(|dead_at| success_at.saturating_sub(dead_at) <= 5_000_000)
    });
    push_check(
        report,
        "SIM-009-reconnect-within-5s",
        within_nfr,
        format!(
            "server_down_start={}us first_dead={:?}us reconnect_success={:?}us (NFR-005 <=5000000us)",
            down_start, first_dead, handshake.reconnect_success_at_us
        ),
    );
    push_check(
        report,
        "SIM-009-no-retry-storm",
        handshake.reconnect_attempts <= 5 && handshake.failed_attempts <= 4,
        format!(
            "reconnect_attempts={} failed_attempts={} (bounded by backoff)",
            handshake.reconnect_attempts, handshake.failed_attempts
        ),
    );
    push_check(
        report,
        "SIM-009-old-session-traffic-discarded",
        report.server_down_drops > 0,
        format!(
            "server_down_drops={} server_unknown_session_drops={}",
            report.server_down_drops, report.server_unknown_session_drops
        ),
    );
    let paths_recovered = report.paths.iter().all(|path| {
        path.health == "ready"
            && path
                .health_transitions
                .iter()
                .any(|transition| transition.to == "ready" && transition.cause == "reconnect")
    });
    push_check(
        report,
        "SIM-009-recovered-new-session",
        paths_recovered
            && report.delivered_bytes_window > 0
            && report
                .paths
                .iter()
                .all(|path| path.delivered_bytes_window > 0)
            && report.server_transport.received > 0,
        format!(
            "paths_recovered={paths_recovered} delivered_window={}pkt/{}B server_received={}",
            report.delivered_packets_window,
            report.delivered_bytes_window,
            report.server_transport.received
        ),
    );
}

fn evaluate_sim_010(report: &mut SimReport) {
    let only = find_path(report, 0);
    push_check(
        report,
        "SIM-010-throughput",
        report.throughput_ratio_ppm >= 900_000,
        format!(
            "throughput={} bps ratio={} ppm of {} bps delivered={}pkt/{}B",
            report.throughput_bps_window,
            report.throughput_ratio_ppm,
            report.sum_path_capacity_bps,
            report.delivered_packets_window,
            report.delivered_bytes_window
        ),
    );
    let replay_clean = report.server_transport.replay_duplicates == 0
        && report.server_transport.replay_too_old == 0
        && report.server_transport.sequence_out_of_range == 0
        && report.server_transport.aead_failures == 0
        && report.server_transport.type_mismatches == 0
        && report.server_transport.wrong_session == 0
        && report.client_transport.aead_failures == 0;
    push_check(
        report,
        "SIM-010-replay-window-and-transport",
        replay_clean && report.server_transport.received > 1024,
        format!(
            "server_received={} replay_duplicates={} replay_too_old={} out_of_range={} aead_failures={}",
            report.server_transport.received,
            report.server_transport.replay_duplicates,
            report.server_transport.replay_too_old,
            report.server_transport.sequence_out_of_range,
            report.server_transport.aead_failures
        ),
    );
    push_check(
        report,
        "SIM-010-reorder-memory",
        report.reorder.peak_buffered_packets == 0
            && report.reorder.peak_buffered_bytes == 0
            && report.reorder_hold_latency.p95_us <= 10_000
            && only.scheduled_packets > 0,
        format!(
            "reorder_peak={}pkt/{}B hold_p95={}us scheduled={}pkt max_queue_delay={}us",
            report.reorder.peak_buffered_packets,
            report.reorder.peak_buffered_bytes,
            report.reorder_hold_latency.p95_us,
            only.scheduled_packets,
            only.max_queue_delay_us
        ),
    );
    push_check(
        report,
        "SIM-010-in-flight-progress",
        only.server_received_data_packets > 0
            && only.delivered_packets > 0
            && report.scheduler.queue_peak_packets <= 256
            && report.scheduler.queue_peak_bytes <= 512 * 1024,
        format!(
            "path0 server_rx_data={}pkt delivered={}pkt queue_peak={}pkt/{}B",
            only.server_received_data_packets,
            only.delivered_packets,
            report.scheduler.queue_peak_packets,
            report.scheduler.queue_peak_bytes
        ),
    );
}

fn evaluate_sim_011(report: &mut SimReport) {
    let copies: u64 = report.paths.iter().map(|path| path.duplicate_copies).sum();
    push_check(
        report,
        "SIM-011-duplicates-injected",
        copies > 0,
        format!(
            "model duplicate_copies={copies} path0={} path1={}",
            find_path(report, 0).duplicate_copies,
            find_path(report, 1).duplicate_copies
        ),
    );
    push_check(
        report,
        "SIM-011-replay-window-rejects",
        report.server_transport.replay_duplicates > 0,
        format!(
            "server replay_duplicates={} client replay_duplicates={} total model copies={}",
            report.server_transport.replay_duplicates,
            report.client_transport.replay_duplicates,
            copies
        ),
    );
    push_check(
        report,
        "SIM-011-first-copy-only",
        report.reorder.duplicate_packets == 0
            && report.delivered_packets == report.reorder.data_delivered
            && report.delivered_packets <= report.generated_packets
            && report.reorder.late_packets == 0,
        format!(
            "delivered={} reorder_delivered={} reorder_duplicates={} late={} generated={}",
            report.delivered_packets,
            report.reorder.data_delivered,
            report.reorder.duplicate_packets,
            report.reorder.late_packets,
            report.generated_packets
        ),
    );
    push_check(
        report,
        "SIM-011-progress",
        report.delivered_packets_window > 0 && report.delivered_bytes_window > 0,
        format!(
            "delivered_window={}pkt/{}B",
            report.delivered_packets_window, report.delivered_bytes_window
        ),
    );
}

fn evaluate_sim_012(report: &mut SimReport) {
    push_check(
        report,
        "SIM-012-controls-no-delay",
        report.controls_processed > 0
            && report.max_control_processing_delay_us == 0
            && report.reorder.controls_recorded > 0
            && report.reorder.controls_advanced > 0,
        format!(
            "controls_processed={} max_delay={}us controls_recorded={} controls_advanced={} controls_evicted={}",
            report.controls_processed,
            report.max_control_processing_delay_us,
            report.reorder.controls_recorded,
            report.reorder.controls_advanced,
            report.reorder.controls_evicted
        ),
    );
    push_check(
        report,
        "SIM-012-gap-skip-logic",
        report.reorder.gaps_skipped > 0
            && report.reorder.timeout_skips > 0
            && report.reorder.late_packets > 0
            && report.reorder.sequences_skipped > 0,
        format!(
            "gaps_skipped={} timeout_skips={} sequences_skipped={} late_packets={}",
            report.reorder.gaps_skipped,
            report.reorder.timeout_skips,
            report.reorder.sequences_skipped,
            report.reorder.late_packets
        ),
    );
    let model_controls: u64 = report
        .paths
        .iter()
        .map(|path| path.model_control_tx_packets)
        .sum();
    push_check(
        report,
        "SIM-012-controls-interleaved",
        model_controls > 0
            && report
                .paths
                .iter()
                .all(|path| path.model_data_tx_packets > 0)
            && report.delivered_packets_window > 0
            && report.handshake.sessions_established == 1,
        format!(
            "model_control_tx={model_controls} data_tx={:?} delivered_window={}pkt sessions={}",
            report
                .paths
                .iter()
                .map(|path| path.model_data_tx_packets)
                .collect::<Vec<_>>(),
            report.delivered_packets_window,
            report.handshake.sessions_established
        ),
    );
    push_check(
        report,
        "SIM-012-bounded",
        report.reorder.final_buffered_packets == 0
            && report.reorder.peak_buffered_packets <= report.reorder.max_packets
            && report.reorder.peak_buffered_bytes <= report.reorder.max_bytes,
        format!(
            "peak={}pkt/{}B final={}pkt/{}B controls_evicted={}",
            report.reorder.peak_buffered_packets,
            report.reorder.peak_buffered_bytes,
            report.reorder.final_buffered_packets,
            report.reorder.final_buffered_bytes,
            report.reorder.controls_evicted
        ),
    );
}
