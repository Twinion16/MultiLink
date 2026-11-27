use anyhow::Result;
use clap::{Parser, Subcommand};
use multilink_core::{discover, doctor};
use std::process::ExitCode;

#[derive(Parser, Debug)]
#[command(
    name = "multilink",
    version,
    about = "MultiLink - Windows network discovery and bonding CLI (M1)"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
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

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result: Result<()> = (|| {
        match cli.command {
            Commands::Discover { json } => {
                let snap = discover()?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&snap)?);
                } else {
                    print_discover_human(&snap);
                }
            }
            Commands::Doctor { json } => {
                let report = doctor()?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&report)?);
                } else {
                    print_doctor_human(&report);
                }
                if !report.ok {
                    std::process::exit(2);
                }
            }
        }
        Ok(())
    })();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {:#}", e);
            ExitCode::from(1)
        }
    }
}
