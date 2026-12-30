mod service;

use anyhow::Result;
use clap::{Parser, Subcommand};
use multilink_core::{
    AddressFamily, Config, DiscoveryOptions, ProbeReport, default_targets, discover_with_options,
    doctor_with_options, parse_override, parse_target, probe_adapters_with_options,
};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser, Debug)]
#[command(
    name = "multilink",
    version,
    about = "MultiLink - control the MultiLink service and examine the networks of Windows"
)]
struct Cli {
    /// Read-only JSON configuration file (default: %APPDATA%\MultiLink\config.json if present)
    #[arg(long, global = true, value_name = "PATH")]
    config: Option<PathBuf>,
    /// Override adapter classification (repeatable; SELECTOR=CLASS)
    #[arg(long = "override", global = true, value_name = "SELECTOR=CLASS")]
    class_overrides: Vec<String>,
    /// Control `multilinkd simulate` instead of the installed service
    #[arg(long, global = true)]
    simulation: bool,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    #[command(flatten)]
    Service(service::Command),
    /// Discover adapters, routes, DNS, and default routes (read-only)
    Discover {
        /// Emit machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Check environment and configuration prerequisites
    Doctor {
        /// Emit machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Run interface-bound TCP reachability probes (no system changes)
    Probe {
        /// Emit machine-readable JSON
        #[arg(long)]
        json: bool,
        /// Interface selector: alias (case-insensitive), ifIndex, or LUID
        #[arg(long)]
        interface: Option<String>,
        /// Per-target TCP connect timeout in milliseconds (1..=60000)
        #[arg(long, default_value_t = 1000, value_parser = clap::value_parser!(u64).range(1..=60000))]
        timeout_ms: u64,
        /// Override IPv4 target as ADDRESS:PORT (default 1.1.1.1:443)
        #[arg(long)]
        ipv4_target: Option<String>,
        /// Override IPv6 target as [ADDRESS]:PORT (default [2606:4700:4700::1111]:443)
        #[arg(long)]
        ipv6_target: Option<String>,
    },
}

fn print_discover_human(s: &multilink_core::DiscoverySnapshot) {
    println!("MultiLink discovery — {}", s.timestamp_utc);
    println!("Host: {}", s.hostname.as_deref().unwrap_or("unknown"));
    println!("Adapters: {}", s.adapters.len());
    println!();
    for a in &s.adapters {
        println!(
            "- [{}] {} (ifIndex {}, {:?}, {:?})",
            match a.status {
                multilink_core::InterfaceStatus::Up => "UP",
                multilink_core::InterfaceStatus::Down => "DOWN",
                multilink_core::InterfaceStatus::Dormant => "DORMANT",
                multilink_core::InterfaceStatus::Testing => "TESTING",
                multilink_core::InterfaceStatus::Unknown => "UNKNOWN",
            },
            a.name,
            a.if_index,
            a.classification.class,
            a.status
        );
        println!("  desc: {}", a.description);
        if let Some(mac) = &a.mac {
            println!("  mac: {mac}");
        }
        if !a.ipv4_addresses.is_empty() {
            let v: Vec<String> = a
                .ipv4_addresses
                .iter()
                .map(|i| format!("{}/{}", i.address, i.prefix_length))
                .collect();
            println!("  ipv4: {}", v.join(", "));
        }
        if !a.ipv6_addresses.is_empty() {
            let v: Vec<String> = a
                .ipv6_addresses
                .iter()
                .map(|i| format!("{}/{}", i.address, i.prefix_length))
                .collect();
            println!("  ipv6: {}", v.join(", "));
        }
        if !a.gateways.is_empty() {
            println!("  gateways: {}", a.gateways.join(", "));
        }
        if !a.dns_servers.is_empty() {
            println!("  dns: {}", a.dns_servers.join(", "));
        }
        if let Some(m) = a.ipv4_metric {
            println!("  ipv4_metric: {m}");
        }
        if let Some(m) = a.mtu {
            println!("  mtu: {m}");
        }
        if let Some(s) = a.link_speed_bps {
            println!("  link_speed_bps: {s}");
        }
        println!(
            "  class: {:?} (confidence {}, evidence: {})",
            a.classification.class,
            a.classification.confidence,
            a.classification
                .evidence
                .iter()
                .map(|e| format!("{}={}", e.kind, e.detail))
                .collect::<Vec<_>>()
                .join("; ")
        );
    }
    if !s.default_routes.is_empty() {
        println!("\nDefault routes:");
        for r in &s.default_routes {
            println!(
                "  - {} via {} dev {} ({}) metric={:?} if_metric={:?}",
                r.address_family,
                r.gateway,
                r.interface_index,
                r.interface_alias.as_deref().unwrap_or("?"),
                r.route_metric,
                r.interface_metric
            );
        }
    }
    if !s.warnings.is_empty() {
        println!("\nWarnings:");
        for w in &s.warnings {
            println!("  - {w}");
        }
    }
}

fn print_doctor_human(r: &multilink_core::DoctorReport) {
    println!("MultiLink doctor — {}", r.timestamp_utc);
    println!("Overall: {}", if r.ok { "OK" } else { "ISSUES FOUND" });
    println!();
    for c in &r.checks {
        let status = match c.status {
            multilink_core::DoctorStatus::Ok => "OK",
            multilink_core::DoctorStatus::Warn => "WARN",
            multilink_core::DoctorStatus::Fail => "FAIL",
        };
        println!("[{status}] {}: {}", c.id, c.summary);
        if let Some(d) = &c.detail {
            println!("  detail: {d}");
        }
        if let Some(rec) = &c.recommendation {
            println!("  recommendation: {rec}");
        }
    }
}

fn print_probe_human(r: &ProbeReport) {
    println!("MultiLink probe — {}", r.timestamp_utc);
    println!("Timeout: {} ms", r.timeout_ms);
    println!(
        "Targets: {}",
        r.targets
            .iter()
            .map(|target| target.label())
            .collect::<Vec<_>>()
            .join(", ")
    );
    println!();
    for res in &r.results {
        let status = if res.success { "OK" } else { "FAIL" };
        let outcome = match (res.latency_us, &res.error) {
            (Some(us), _) => format!("{us} us"),
            (None, Some(error)) => error.clone(),
            (None, None) => "no result".into(),
        };
        println!(
            "[{status}] {} (ifIndex {}, {:?}) {} -> {} via {}: {}",
            res.interface_alias,
            res.interface_index,
            res.interface_class,
            match res.family {
                AddressFamily::Ipv4 => "ipv4",
                AddressFamily::Ipv6 => "ipv6",
            },
            res.target,
            res.socket_option,
            outcome
        );
    }
    println!(
        "\nSummary: {} succeeded, {} failed, {} total",
        r.summary.succeeded, r.summary.failed, r.summary.total
    );
}

fn build_probe_targets(
    ipv4_target: Option<String>,
    ipv6_target: Option<String>,
) -> Result<Vec<multilink_core::ProbeTarget>> {
    let mut targets = default_targets();
    if let Some(value) = ipv4_target {
        let parsed = parse_target(AddressFamily::Ipv4, &value)?;
        if let Some(slot) = targets
            .iter_mut()
            .find(|target| target.family == AddressFamily::Ipv4)
        {
            *slot = parsed;
        }
    }
    if let Some(value) = ipv6_target {
        let parsed = parse_target(AddressFamily::Ipv6, &value)?;
        if let Some(slot) = targets
            .iter_mut()
            .find(|target| target.family == AddressFamily::Ipv6)
        {
            *slot = parsed;
        }
    }
    Ok(targets)
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result: Result<ExitCode> = (|| {
        if let Commands::Service(command) = cli.command {
            let mut service = service::Service {
                simulation: cli.simulation,
            };
            let (mut input, mut out) = (std::io::stdin().lock(), std::io::stdout());
            let done = service::run(command, &mut service, &mut input, &mut out)?;
            return Ok(ExitCode::from(if done { 0 } else { 2 }));
        }
        let config = Config::load_effective(cli.config.as_deref())?;
        let mut class_overrides = config.into_overrides();
        for raw in &cli.class_overrides {
            class_overrides.push(parse_override(raw)?);
        }
        let options = DiscoveryOptions { class_overrides };

        let code = match cli.command {
            Commands::Service(_) => unreachable!("handled above"),
            Commands::Discover { json } => {
                let snap = discover_with_options(&options)?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&snap)?);
                } else {
                    print_discover_human(&snap);
                }
                ExitCode::SUCCESS
            }
            Commands::Doctor { json } => {
                let report = doctor_with_options(&options)?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&report)?);
                } else {
                    print_doctor_human(&report);
                }
                if report.ok {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::from(2)
                }
            }
            Commands::Probe {
                json,
                interface,
                timeout_ms,
                ipv4_target,
                ipv6_target,
            } => {
                let targets = build_probe_targets(ipv4_target, ipv6_target)?;
                let report = probe_adapters_with_options(
                    interface.as_deref(),
                    &targets,
                    timeout_ms,
                    &options,
                )?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&report)?);
                } else {
                    print_probe_human(&report);
                }
                if report.summary.failed == 0 {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::from(2)
                }
            }
        };
        Ok(code)
    })();
    match result {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {:#}", e);
            ExitCode::from(1)
        }
    }
}
