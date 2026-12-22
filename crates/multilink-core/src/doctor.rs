use crate::config::DiscoveryOptions;
use crate::discovery::{discover_with_options, utc_now_rfc3339};
use crate::model::{AdapterClass, DoctorCheck, DoctorReport, DoctorStatus, InterfaceStatus};
use anyhow::Result;
use std::process::Command;

fn check_cmd(
    id: &str,
    cmd: &str,
    args: &[&str],
    summary_ok: &str,
    summary_fail: &str,
    rec: &str,
) -> DoctorCheck {
    let out = Command::new(cmd).args(args).output();
    match out {
        Ok(o) if o.status.success() => {
            let ver = String::from_utf8_lossy(&o.stdout).trim().to_string();
            let ver = if ver.is_empty() {
                String::from_utf8_lossy(&o.stderr).trim().to_string()
            } else {
                ver
            };
            DoctorCheck {
                id: id.into(),
                status: DoctorStatus::Ok,
                summary: summary_ok.into(),
                detail: Some(ver.lines().next().unwrap_or("").trim().to_string()),
                recommendation: None,
            }
        }
        _ => DoctorCheck {
            id: id.into(),
            status: DoctorStatus::Fail,
            summary: summary_fail.into(),
            detail: None,
            recommendation: Some(rec.into()),
        },
    }
}

pub fn doctor() -> Result<DoctorReport> {
    doctor_with_options(&DiscoveryOptions::default())
}

/// Run environment and network diagnostics with optional in-memory discovery
/// options (for example manual adapter classification overrides).
pub fn doctor_with_options(options: &DiscoveryOptions) -> Result<DoctorReport> {
    let mut checks = vec![
        check_cmd(
            "rustc",
            "rustc",
            &["-V"],
            "Rust compiler found",
            "Rust compiler missing",
            "Install Rust via rustup (see HANDOVER.md §6.1).",
        ),
        check_cmd(
            "cargo",
            "cargo",
            &["-V"],
            "Cargo found",
            "Cargo missing",
            "Install Rust via rustup (see HANDOVER.md §6.1).",
        ),
        check_cmd(
            "rustfmt",
            "rustfmt",
            &["-V"],
            "rustfmt found",
            "rustfmt missing",
            "Run `rustup component add rustfmt`.",
        ),
        check_cmd(
            "clippy",
            "cargo",
            &["clippy", "-V"],
            "clippy found",
            "clippy missing",
            "Run `rustup component add clippy`.",
        ),
        check_cmd(
            "git",
            "git",
            &["--version"],
            "Git found",
            "Git missing",
            "Install Git for Windows.",
        ),
    ];

    // cl via vswhere/VsDevCmd is environment-dependent; check common vswhere presence.
    let vswhere = std::path::Path::new(
        r"C:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe",
    );
    if vswhere.exists() {
        checks.push(DoctorCheck {
            id: "vswhere".into(),
            status: DoctorStatus::Ok,
            summary: "Visual Studio Installer/vswhere found".into(),
            detail: Some(vswhere.display().to_string()),
            recommendation: None,
        });
    } else {
        checks.push(DoctorCheck {
            id: "vswhere".into(),
            status: DoctorStatus::Warn,
            summary: "vswhere not found".into(),
            detail: None,
            recommendation: Some(
                "Install Visual Studio Build Tools 2022 if you need native builds.".into(),
            ),
        });
    }

    // Discovery-based checks
    match discover_with_options(options) {
        Ok(snap) => {
            let up = snap
                .adapters
                .iter()
                .filter(|a| a.status == InterfaceStatus::Up)
                .count();
            checks.push(DoctorCheck {
                id: "adapters".into(),
                status: if up > 0 {
                    DoctorStatus::Ok
                } else {
                    DoctorStatus::Warn
                },
                summary: format!("{up} adapters up / {} total", snap.adapters.len()),
                detail: None,
                recommendation: if up == 0 {
                    Some("Check network connectivity and adapter state.".into())
                } else {
                    None
                },
            });

            let required_native_fields = snap.adapters.iter().all(|a| {
                a.if_index != 0
                    && a.luid.starts_with("0x")
                    && a.luid.len() == 18
                    && a.luid != "0x0000000000000000"
                    && !a.classification.evidence.is_empty()
            });
            let speed_count = snap
                .adapters
                .iter()
                .filter(|a| a.link_speed_bps.is_some())
                .count();
            let counter_count = snap
                .adapters
                .iter()
                .filter(|a| a.counters.rx_bytes.is_some() && a.counters.tx_bytes.is_some())
                .count();
            checks.push(DoctorCheck {
                id: "native_discovery".into(),
                status: if required_native_fields {
                    DoctorStatus::Ok
                } else {
                    DoctorStatus::Warn
                },
                summary: format!(
                    "Native Win32 discovery populated {} adapters",
                    snap.adapters.len()
                ),
                detail: Some(format!(
                    "{} report link speed; {} report byte counters; {} routes enumerated",
                    speed_count,
                    counter_count,
                    snap.routes.len()
                )),
                recommendation: if required_native_fields {
                    None
                } else {
                    Some(
                        "Run `multilink discover --json` and inspect adapter notes/Win32 errors."
                            .into(),
                    )
                },
            });

            match crate::probe::winsock_ready() {
                Ok(()) => checks.push(DoctorCheck {
                    id: "probe_transport".into(),
                    status: DoctorStatus::Ok,
                    summary: "Winsock ready for interface-bound probes".into(),
                    detail: Some(
                        "IPv4 uses IP_UNICAST_IF; IPv6 uses IPV6_UNICAST_IF (per socket)".into(),
                    ),
                    recommendation: None,
                }),
                Err(error) => checks.push(DoctorCheck {
                    id: "probe_transport".into(),
                    status: DoctorStatus::Fail,
                    summary: "Winsock probe transport unavailable".into(),
                    detail: Some(error),
                    recommendation: Some(
                        "Check Winsock/network stack health before running `multilink probe`."
                            .into(),
                    ),
                }),
            }

            let has_default_v4 = snap
                .default_routes
                .iter()
                .any(|r| r.address_family == "ipv4");
            checks.push(DoctorCheck {
                id: "default_route_v4".into(),
                status: if has_default_v4 {
                    DoctorStatus::Ok
                } else {
                    DoctorStatus::Warn
                },
                summary: if has_default_v4 {
                    "IPv4 default route present".into()
                } else {
                    "No IPv4 default route found".into()
                },
                detail: snap
                    .default_routes
                    .iter()
                    .find(|r| r.address_family == "ipv4")
                    .map(|r| {
                        format!(
                            "{} via {} (ifIndex {})",
                            r.address_family, r.gateway, r.interface_index
                        )
                    }),
                recommendation: if has_default_v4 {
                    None
                } else {
                    Some("Connect to a network before running MultiLink.".into())
                },
            });

            let has_default_v6 = snap
                .default_routes
                .iter()
                .any(|r| r.address_family == "ipv6");
            checks.push(DoctorCheck {
                id: "default_route_v6".into(),
                status: if has_default_v6 {
                    DoctorStatus::Ok
                } else {
                    DoctorStatus::Warn
                },
                summary: if has_default_v6 {
                    "IPv6 default route present".into()
                } else {
                    "No IPv6 default route found (IPv4-first v1 data path)".into()
                },
                detail: snap
                    .default_routes
                    .iter()
                    .find(|r| r.address_family == "ipv6")
                    .map(|r| {
                        format!(
                            "{} via {} (ifIndex {})",
                            r.address_family, r.gateway, r.interface_index
                        )
                    }),
                recommendation: if has_default_v6 {
                    None
                } else {
                    Some(
                        "IPv6 is not required for the v1 data path; confirm the M4 IPv6 leak policy before privileged testing."
                            .into(),
                    )
                },
            });

            let has_tunnel = snap
                .adapters
                .iter()
                .any(|a| matches!(a.classification.class, AdapterClass::Tunnel));
            checks.push(DoctorCheck {
                id: "tunnel_adapters".into(),
                status: if has_tunnel {
                    DoctorStatus::Warn
                } else {
                    DoctorStatus::Ok
                },
                summary: if has_tunnel {
                    "Tunnel/VPN adapter detected".into()
                } else {
                    "No tunnel/VPN adapter detected".into()
                },
                detail: None,
                recommendation: if has_tunnel {
                    Some("Verify no conflicting VPN/tunnel is active before M4+ tests.".into())
                } else {
                    None
                },
            });

            let usb = snap
                .adapters
                .iter()
                .filter(|a| a.classification.class == AdapterClass::UsbTether)
                .count();
            checks.push(DoctorCheck {
                id: "usb_tether".into(),
                status: if usb >= 2 { DoctorStatus::Ok } else { DoctorStatus::Warn },
                summary: format!("{usb} USB tether adapter(s) detected"),
                detail: None,
                recommendation: if usb < 2 { Some("Connect two Android phones with USB tethering enabled for M1 characterization/M5 field tests.".into()) } else { None },
            });

            for w in snap.warnings {
                checks.push(DoctorCheck {
                    id: "discovery_warning".into(),
                    status: DoctorStatus::Warn,
                    summary: w,
                    detail: None,
                    recommendation: None,
                });
            }
        }
        Err(e) => {
            checks.push(DoctorCheck {
                id: "discovery".into(),
                status: DoctorStatus::Fail,
                summary: "Adapter discovery failed".into(),
                detail: Some(e.to_string()),
                recommendation: Some(
                    "Run `multilink discover` directly and inspect the native Win32 error details."
                        .into(),
                ),
            });
        }
    }

    let ok = !checks.iter().any(|c| c.status == DoctorStatus::Fail);
    Ok(DoctorReport {
        timestamp_utc: utc_now_rfc3339(),
        ok,
        checks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DoctorStatus;

    #[test]
    fn doctor_report_serializes() {
        let r = DoctorReport {
            timestamp_utc: "2026-01-01T00:00:00Z".into(),
            ok: true,
            checks: vec![DoctorCheck {
                id: "test".into(),
                status: DoctorStatus::Ok,
                summary: "ok".into(),
                detail: None,
                recommendation: None,
            }],
        };
        let json = serde_json::to_string(&r).unwrap();
        assert!(json.contains("\"ok\":true"));
        assert!(json.contains("\"checks\""));
    }
}
