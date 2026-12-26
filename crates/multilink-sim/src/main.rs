//! `multilink-sim` command-line interface.
//!
//! Every result printed by this binary is a deterministic, virtual-clock
//! simulation. It must never be presented as a real network measurement.

use std::process::ExitCode;

use clap::{Parser, Subcommand};
use multilink_sim::{
    DEFAULT_SEED, SCENARIOS, SimReport, list_scenarios, normalize_id, run_all, run_scenario,
};

#[derive(Debug, Parser)]
#[command(
    name = "multilink-sim",
    version,
    about = "Deterministic virtual-clock simulator for MultiLink (SIMULATED results only)"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// List available simulated scenarios
    List {
        /// Emit machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Run one scenario and print its simulated report
    Run {
        /// Scenario identifier (for example SIM-001)
        scenario: String,
        /// RNG seed (decimal or 0x-prefixed hex)
        #[arg(long, value_parser = parse_seed, default_value_t = DEFAULT_SEED)]
        seed: u64,
        /// Emit machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Run every scenario in order
    RunAll {
        /// RNG seed (decimal or 0x-prefixed hex)
        #[arg(long, value_parser = parse_seed, default_value_t = DEFAULT_SEED)]
        seed: u64,
        /// Emit machine-readable JSON
        #[arg(long)]
        json: bool,
    },
}

fn parse_seed(raw: &str) -> Result<u64, String> {
    let trimmed = raw.trim();
    if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        u64::from_str_radix(hex, 16).map_err(|err| format!("invalid hex seed '{raw}': {err}"))
    } else {
        trimmed
            .parse::<u64>()
            .map_err(|err| format!("invalid decimal seed '{raw}': {err}"))
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(passed) => {
            if passed {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(2)
        }
    }
}

fn run(cli: Cli) -> Result<bool, String> {
    match cli.command {
        Command::List { json } => {
            if json {
                let rows: Vec<_> = list_scenarios()
                    .iter()
                    .map(|scenario| {
                        serde_json::json!({
                            "id": scenario.id,
                            "title": scenario.title,
                        })
                    })
                    .collect();
                println!(
                    "{}",
                    serde_json::to_string_pretty(&rows).map_err(|err| err.to_string())?
                );
            } else {
                println!(
                    "Simulated scenarios (deterministic virtual clock, not live network tests):"
                );
                for scenario in SCENARIOS {
                    println!("  {}  {}", scenario.id, scenario.title);
                }
            }
            Ok(true)
        }
        Command::Run {
            scenario,
            seed,
            json,
        } => {
            let info = normalize_id(&scenario)
                .ok_or_else(|| format!("unknown scenario '{scenario}' (try `list`)"))?;
            let report = run_scenario(info.id, seed)
                .map_err(|err| format!("scenario {} failed to run: {err}", info.id))?;
            emit_report(&report, json)?;
            Ok(report.all_checks_passed())
        }
        Command::RunAll { seed, json } => {
            let reports = run_all(seed).map_err(|err| format!("run-all failed: {err}"))?;
            let all_passed = reports.iter().all(SimReport::all_checks_passed);
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&reports).map_err(|err| err.to_string())?
                );
            } else {
                for (index, report) in reports.iter().enumerate() {
                    if index > 0 {
                        println!();
                    }
                    print_report(report);
                }
                let passed_checks: usize = reports
                    .iter()
                    .flat_map(|report| report.checks.iter())
                    .filter(|check| check.passed)
                    .count();
                let total_checks: usize = reports.iter().map(|report| report.checks.len()).sum();
                println!();
                println!(
                    "SUMMARY (simulated): {}/{} scenarios passed, {}/{} checks passed",
                    reports
                        .iter()
                        .filter(|report| report.all_checks_passed())
                        .count(),
                    reports.len(),
                    passed_checks,
                    total_checks
                );
                if !all_passed {
                    let failed: Vec<&str> = reports
                        .iter()
                        .filter(|report| !report.all_checks_passed())
                        .map(|report| report.scenario.as_str())
                        .collect();
                    println!("Failing scenarios: {}", failed.join(", "));
                    println!(
                        "Reproduce: cargo run -p multilink-sim -- run-all --seed {} (0x{:X})",
                        seed, seed
                    );
                }
            }
            Ok(all_passed)
        }
    }
}

fn emit_report(report: &SimReport, json: bool) -> Result<(), String> {
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(report).map_err(|err| err.to_string())?
        );
    } else {
        print_report(report);
    }
    if !report.all_checks_passed() {
        eprintln!(
            "scenario {} FAILED checks. Seed: {} (0x{:X}). Reproduce: cargo run -p multilink-sim -- run {} --seed 0x{:X}",
            report.scenario, report.seed, report.seed, report.scenario, report.seed
        );
    }
    Ok(())
}

fn print_report(report: &SimReport) {
    println!("SIMULATED RESULT — deterministic virtual clock, not an internet measurement");
    println!("Scenario {}: {}", report.scenario, report.title);
    println!(
        "Seed: {} (0x{:X})   Reproduce: cargo run -p multilink-sim -- run {} --seed 0x{:X}",
        report.seed, report.seed, report.scenario, report.seed
    );
    println!(
        "Measurement window: {}..{} us   Run duration: {} us",
        report.measurement_start_us, report.measurement_end_us, report.duration_us
    );
    println!(
        "Simulated throughput: {} bps ({} ppm of {} bps path capacity)   Delivered in window: {} pkt / {} B",
        report.throughput_bps_window,
        report.throughput_ratio_ppm,
        report.sum_path_capacity_bps,
        report.delivered_packets_window,
        report.delivered_bytes_window
    );
    println!(
        "Effective inner MTU: {} (configured {})   Protocol overhead: {} ppm   Wire overhead (IPv4+UDP): {} ppm   Fragmentation events: {}",
        report.effective_inner_mtu,
        report.configured_inner_mtu,
        report.protocol_overhead_ratio_ppm,
        report.wire_overhead_ratio_ppm,
        report.fragmentation_events
    );
    println!(
        "Reorder hold latency: p50={} us p95={} us max={} us (samples={})   Scheduler queue peak: {} pkt / {} B   Queue drops: {} pkt / {} B",
        report.reorder_hold_latency.p50_us,
        report.reorder_hold_latency.p95_us,
        report.reorder_hold_latency.max_us,
        report.reorder_hold_latency.samples,
        report.scheduler.queue_peak_packets,
        report.scheduler.queue_peak_bytes,
        report.scheduler.queue_dropped_packets,
        report.scheduler.queue_dropped_bytes
    );
    println!(
        "Sessions: {}   Reconnect attempts: {} (failed {})   Session id: {:#x}   Backoff us: {:?}",
        report.handshake.sessions_established,
        report.handshake.reconnect_attempts,
        report.handshake.failed_attempts,
        report.handshake.session_id,
        report.handshake.backoff_us
    );
    println!("Paths:");
    for path in &report.paths {
        let transitions = path
            .health_transitions
            .iter()
            .map(|transition| {
                format!(
                    "{}->{}@{}us({})",
                    transition.from, transition.to, transition.at_us, transition.cause
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        println!(
            "  path {}: mtu={} cap={}bps backup={} health={} scheduled={}pkt delivered_window={}B dropped[outage={},loss={},oversize={}] reordered={} duplicates={} tx={}pkt server_rx_data={}pkt hellos={} acks={}",
            path.path_id,
            path.mtu,
            path.capacity_bps,
            path.backup,
            path.health,
            path.scheduled_packets,
            path.delivered_bytes_window,
            path.dropped_outage,
            path.dropped_loss,
            path.dropped_oversize,
            path.reordered_packets,
            path.duplicate_copies,
            path.model_data_tx_packets,
            path.server_received_data_packets,
            path.path_hellos_sent,
            path.path_acks_received
        );
        if !transitions.is_empty() {
            println!("    transitions: {transitions}");
        }
    }
    let passed = report.checks.iter().filter(|check| check.passed).count();
    println!(
        "Checks (simulated): {}/{} passed",
        passed,
        report.checks.len()
    );
    for check in &report.checks {
        println!(
            "  [{}] {}: {}",
            if check.passed { "PASS" } else { "FAIL" },
            check.id,
            check.detail
        );
    }
    if !report.warnings.is_empty() {
        println!("Warnings / caveats:");
        for warning in &report.warnings {
            println!("  - {warning}");
        }
    }
}
