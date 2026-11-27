use crate::model::{
    AdapterClass, AdapterCounters, AdapterInfo, Classification, DefaultRouteInfo,
    DiscoverySnapshot, Evidence, InterfaceStatus, IpAddressInfo, RouteInfo,
};
use anyhow::{Context, Result};
use serde::{Deserialize, Deserializer};
use std::process::Command;

fn de_vec_or_one<'de, D, T>(deserializer: D) -> Result<Option<Vec<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    let v: Option<serde_json::Value> = Option::deserialize(deserializer)?;
    match v {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::Array(arr)) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                out.push(T::deserialize(item).map_err(serde::de::Error::custom)?);
            }
            Ok(Some(out))
        }
        Some(obj @ serde_json::Value::Object(_)) => Ok(Some(vec![
            T::deserialize(obj).map_err(serde::de::Error::custom)?,
        ])),
        Some(other) => Err(serde::de::Error::custom(format!(
            "expected array/object/null, got {other}"
        ))),
    }
}

#[derive(Debug, Deserialize)]
struct PsAdapter {
    #[serde(rename = "Name")]
    name: Option<String>,
    #[serde(rename = "InterfaceDescription")]
    description: Option<String>,
    #[serde(rename = "ifIndex")]
    if_index: Option<u32>,
    #[serde(rename = "Status")]
    status: Option<String>,
    #[serde(rename = "MacAddress")]
    mac: Option<String>,
    #[serde(rename = "LinkSpeed")]
    link_speed: Option<String>,
    #[serde(rename = "MediaType")]
    media_type: Option<String>,
    #[serde(rename = "PhysicalMediaType")]
    physical_media_type: Option<String>,
    #[serde(rename = "Virtual")]
    is_virtual: Option<bool>,
    #[serde(rename = "HardwareInterface")]
    hardware_interface: Option<bool>,
    #[serde(rename = "InterfaceType")]
    interface_type: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct PsIpConfig {
    #[serde(rename = "InterfaceAlias")]
    interface_alias: Option<String>,
    #[serde(rename = "InterfaceIndex")]
    interface_index: Option<u32>,
    #[serde(rename = "IPv4Address", default, deserialize_with = "de_vec_or_one")]
    ipv4_address: Option<Vec<PsIpAddr>>,
    #[serde(rename = "IPv6Address", default, deserialize_with = "de_vec_or_one")]
    ipv6_address: Option<Vec<PsIpAddr>>,
    #[serde(rename = "IPv4DefaultGateway")]
    ipv4_gateway: Option<PsNextHop>,
    #[serde(rename = "IPv6DefaultGateway")]
    ipv6_gateway: Option<PsNextHop>,
    #[serde(rename = "DNSServer", default, deserialize_with = "de_vec_or_one")]
    dns_server: Option<Vec<PsDnsServer>>,
}

#[derive(Debug, Deserialize)]
struct PsIpAddr {
    #[serde(rename = "IPAddress")]
    ip_address: Option<String>,
    #[serde(rename = "PrefixLength")]
    prefix_length: Option<u8>,
}

#[derive(Debug, Deserialize)]
struct PsNextHop {
    #[serde(rename = "NextHop")]
    next_hop: Option<String>,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct PsDnsServer {
    #[serde(rename = "ServerAddresses")]
    server_addresses: Option<Vec<String>>,
    #[serde(rename = "AddressFamily")]
    address_family: Option<u16>,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct PsIpInterface {
    #[serde(rename = "InterfaceAlias")]
    interface_alias: Option<String>,
    #[serde(rename = "InterfaceIndex")]
    interface_index: Option<u32>,
    #[serde(rename = "AddressFamily")]
    address_family: Option<u16>,
    #[serde(rename = "InterfaceMetric")]
    interface_metric: Option<u32>,
    #[serde(rename = "NlMtu")]
    nl_mtu: Option<u32>,
    #[serde(rename = "ConnectionState")]
    connection_state: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct PsRoute {
    #[serde(rename = "AddressFamily")]
    address_family: Option<u16>,
    #[serde(rename = "DestinationPrefix")]
    destination_prefix: Option<String>,
    #[serde(rename = "NextHop")]
    next_hop: Option<String>,
    #[serde(rename = "InterfaceIndex")]
    interface_index: Option<u32>,
    #[serde(rename = "InterfaceAlias")]
    interface_alias: Option<String>,
    #[serde(rename = "RouteMetric")]
    route_metric: Option<u16>,
    #[serde(rename = "InterfaceMetric")]
    interface_metric: Option<u32>,
    #[serde(rename = "Protocol")]
    protocol: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct PsAdapterStat {
    #[serde(rename = "Name")]
    name: Option<String>,
    #[serde(rename = "ReceivedBytes")]
    rx_bytes: Option<u64>,
    #[serde(rename = "SentBytes")]
    tx_bytes: Option<u64>,
    #[serde(rename = "ReceivedUnicastPackets")]
    rx_unicast: Option<u64>,
    #[serde(rename = "SentUnicastPackets")]
    tx_unicast: Option<u64>,
}

fn run_ps_json(script: &str) -> Result<String> {
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
        .with_context(|| format!("failed to run PowerShell for: {script}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        anyhow::bail!("PowerShell command failed: {stderr}");
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn parse_json_array<T: for<'de> Deserialize<'de>>(raw: &str) -> Result<Vec<T>> {
    if raw.is_empty() || raw == "null" {
        return Ok(Vec::new());
    }
    // PowerShell ConvertTo-Json returns object for single item; normalize.
    let val: serde_json::Value =
        serde_json::from_str(raw).context("invalid JSON from PowerShell")?;
    match val {
        serde_json::Value::Array(_) => {
            serde_json::from_value(val).context("failed to deserialize array")
        }
        serde_json::Value::Object(_) => {
            let item: T = serde_json::from_value(val).context("failed to deserialize object")?;
            Ok(vec![item])
        }
        serde_json::Value::Null => Ok(Vec::new()),
        _ => anyhow::bail!("unexpected JSON shape"),
    }
}

fn status_from_str(s: Option<&str>) -> InterfaceStatus {
    match s.unwrap_or("").to_ascii_lowercase().as_str() {
        "up" => InterfaceStatus::Up,
        "down" | "disconnected" => InterfaceStatus::Down,
        "dormant" => InterfaceStatus::Dormant,
        "testing" => InterfaceStatus::Testing,
        _ => InterfaceStatus::Unknown,
    }
}

fn parse_link_speed(s: Option<&str>) -> Option<u64> {
    let s = s?;
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() != 2 {
        return None;
    }
    let n: f64 = parts[0].parse().ok()?;
    let unit = parts[1].to_ascii_lowercase();
    let mult = match unit.as_str() {
        "bps" => 1.0,
        "kbps" => 1_000.0,
        "mbps" => 1_000_000.0,
        "gbps" => 1_000_000_000.0,
        "tbps" => 1_000_000_000_000.0,
        _ => return None,
    };
    Some((n * mult) as u64)
}

fn classify(a: &PsAdapter) -> Classification {
    let name = a.name.clone().unwrap_or_default().to_lowercase();
    let desc = a.description.clone().unwrap_or_default().to_lowercase();
    let media = a
        .physical_media_type
        .clone()
        .unwrap_or_default()
        .to_lowercase();
    let virtual_flag = a.is_virtual.unwrap_or(false);
    let hw = a.hardware_interface.unwrap_or(true);
    let mut evidence = Vec::new();
    evidence.push(Evidence {
        kind: "description".into(),
        detail: a.description.clone().unwrap_or_default(),
    });
    evidence.push(Evidence {
        kind: "media".into(),
        detail: a.physical_media_type.clone().unwrap_or_default(),
    });
    if virtual_flag {
        evidence.push(Evidence {
            kind: "flag".into(),
            detail: "Virtual=true".into(),
        });
    }
    if !hw {
        evidence.push(Evidence {
            kind: "flag".into(),
            detail: "HardwareInterface=false".into(),
        });
    }

    let looks_loopback =
        name.contains("loopback") || desc.contains("loopback") || a.interface_type == Some(24);
    let looks_tunnel = desc.contains("wintun")
        || desc.contains("wireguard")
        || desc.contains("tap-windows")
        || desc.contains("openvpn")
        || name.contains("multilink");
    let looks_usb_tether = desc.contains("rndis")
        || desc.contains("remote ndis")
        || desc.contains("ndis based internet sharing")
        || desc.contains("usb ethernet/rndis")
        || desc.contains("usb") && (desc.contains("tether") || desc.contains("ndis"));
    let looks_bluetooth = desc.contains("bluetooth") || media.contains("bluetooth");
    let looks_wifi = desc.contains("wi-fi")
        || desc.contains("wifi")
        || desc.contains("wireless")
        || desc.contains("802.11")
        || media.contains("native 802.11")
        || media.contains("wireless lan");
    let looks_ethernet =
        desc.contains("ethernet") || media.contains("802.3") || a.interface_type == Some(6);
    let looks_virtual = virtual_flag
        || !hw
        || desc.contains("hyper-v")
        || desc.contains("virtual")
        || desc.contains("vmware")
        || desc.contains("vethernet")
        || desc.contains("wsl")
        || desc.contains("docker")
        || desc.contains("tailscale")
        || desc.contains("zerotier");

    let (class, confidence) = if looks_loopback {
        (AdapterClass::Loopback, "high")
    } else if looks_tunnel {
        (AdapterClass::Tunnel, "high")
    } else if looks_usb_tether {
        (AdapterClass::UsbTether, "high")
    } else if looks_bluetooth {
        (AdapterClass::Bluetooth, "high")
    } else if looks_wifi {
        (AdapterClass::Wifi, "high")
    } else if looks_virtual {
        (AdapterClass::Virtual, "medium")
    } else if looks_ethernet {
        (AdapterClass::Ethernet, "medium")
    } else {
        (AdapterClass::Other, "low")
    };

    Classification {
        class,
        confidence: confidence.into(),
        evidence,
    }
}

pub fn discover() -> Result<DiscoverySnapshot> {
    let adapters_raw = run_ps_json(
        "Get-NetAdapter -IncludeHidden | Select-Object Name,InterfaceDescription,ifIndex,Status,MacAddress,LinkSpeed,MediaType,PhysicalMediaType,Virtual,HardwareInterface,InterfaceType | ConvertTo-Json -Depth 4",
    )?;
    let adapters: Vec<PsAdapter> = parse_json_array(&adapters_raw).context("parsing adapters")?;

    let ip_raw = run_ps_json(
        "Get-NetIPConfiguration | Select-Object InterfaceAlias,InterfaceIndex,@{n='IPv4Address';e={@($_.IPv4Address | Select-Object IPAddress,PrefixLength)}},@{n='IPv6Address';e={@($_.IPv6Address | Select-Object IPAddress,PrefixLength)}},@{n='IPv4DefaultGateway';e={$_.IPv4DefaultGateway | Select-Object -First 1 NextHop}},@{n='IPv6DefaultGateway';e={$_.IPv6DefaultGateway | Select-Object -First 1 NextHop}},@{n='DNSServer';e={@($_.DNSServer | Select-Object ServerAddresses,AddressFamily)}} | ConvertTo-Json -Depth 6",
    )?;
    let ipcfgs: Vec<PsIpConfig> = parse_json_array(&ip_raw).context("parsing ip config")?;

    let if_raw = run_ps_json(
        "Get-NetIPInterface | Select-Object InterfaceAlias,InterfaceIndex,AddressFamily,InterfaceMetric,NlMtu,ConnectionState | ConvertTo-Json -Depth 4",
    )?;
    let ifaces: Vec<PsIpInterface> = parse_json_array(&if_raw).context("parsing ip interfaces")?;

    let stat_raw = run_ps_json(
        "Get-NetAdapterStatistics | Select-Object Name,ReceivedBytes,SentBytes,ReceivedUnicastPackets,SentUnicastPackets | ConvertTo-Json -Depth 3"
    ).unwrap_or_default();
    let stats: Vec<PsAdapterStat> = parse_json_array(&stat_raw).unwrap_or_default();

    let routes = discover_routes().unwrap_or_default();
    let default_routes = routes
        .iter()
        .filter(|r| r.destination_prefix == "0.0.0.0/0" || r.destination_prefix == "::/0")
        .map(|r| DefaultRouteInfo {
            address_family: r.address_family.clone(),
            interface_index: r.interface_index,
            interface_alias: r.interface_alias.clone(),
            gateway: r.next_hop.clone(),
            route_metric: r.route_metric,
            interface_metric: r.interface_metric,
        })
        .collect::<Vec<_>>();

    let mut warnings = Vec::new();
    let mut out = Vec::new();
    for a in adapters {
        let idx = a.if_index.unwrap_or(0);
        let alias = a.name.clone().unwrap_or_default();
        let ipcfg = ipcfgs.iter().find(|c| {
            c.interface_index == Some(idx) || c.interface_alias.as_deref() == Some(alias.as_str())
        });
        let v4if = ifaces
            .iter()
            .find(|i| i.interface_index == Some(idx) && i.address_family == Some(2));
        let v6if = ifaces
            .iter()
            .find(|i| i.interface_index == Some(idx) && i.address_family == Some(23));
        let st = stats
            .iter()
            .find(|s| s.name.as_deref() == Some(alias.as_str()));

        let mut dns_servers = Vec::new();
        if let Some(dnss) = ipcfg.and_then(|c| c.dns_server.as_ref()) {
            for d in dnss {
                if let Some(addrs) = &d.server_addresses {
                    for addr in addrs {
                        if !dns_servers.contains(addr) {
                            dns_servers.push(addr.clone());
                        }
                    }
                }
            }
        }
        let mut gateways = Vec::new();
        if let Some(g) = ipcfg
            .and_then(|c| c.ipv4_gateway.as_ref())
            .and_then(|g| g.next_hop.as_ref())
            && !g.is_empty()
        {
            gateways.push(g.clone());
        }
        if let Some(g) = ipcfg
            .and_then(|c| c.ipv6_gateway.as_ref())
            .and_then(|g| g.next_hop.as_ref())
            && !g.is_empty()
        {
            gateways.push(g.clone());
        }

        let ipv4_addresses = ipcfg
            .and_then(|c| c.ipv4_address.as_ref())
            .map(|v| {
                v.iter()
                    .filter_map(|a| {
                        Some(IpAddressInfo {
                            address: a.ip_address.clone()?,
                            prefix_length: a.prefix_length.unwrap_or(32),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let ipv6_addresses = ipcfg
            .and_then(|c| c.ipv6_address.as_ref())
            .map(|v| {
                v.iter()
                    .filter_map(|a| {
                        Some(IpAddressInfo {
                            address: a.ip_address.clone()?,
                            prefix_length: a.prefix_length.unwrap_or(128),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        let classification = classify(&a);
        let notes = Vec::new();

        out.push(AdapterInfo {
            name: alias,
            description: a.description.unwrap_or_default(),
            if_index: idx,
            ipv6_if_index: Some(idx),
            luid: format!("ifIndex:{idx}"),
            mac: a.mac.filter(|m| !m.is_empty() && m != "00-00-00-00-00-00"),
            status: status_from_str(a.status.as_deref()),
            adapter_type: a.media_type.unwrap_or_else(|| "unknown".into()),
            classification,
            ipv4_addresses,
            ipv6_addresses,
            gateways,
            dns_servers,
            ipv4_metric: v4if.and_then(|i| i.interface_metric),
            ipv6_metric: v6if.and_then(|i| i.interface_metric),
            mtu: v4if
                .and_then(|i| i.nl_mtu)
                .or_else(|| v6if.and_then(|i| i.nl_mtu)),
            link_speed_bps: parse_link_speed(a.link_speed.as_deref()),
            receive_link_speed_bps: None,
            transmit_link_speed_bps: None,
            counters: AdapterCounters {
                rx_bytes: st.and_then(|s| s.rx_bytes),
                tx_bytes: st.and_then(|s| s.tx_bytes),
                rx_unicast_packets: st.and_then(|s| s.rx_unicast),
                tx_unicast_packets: st.and_then(|s| s.tx_unicast),
            },
            notes,
        });
    }

    // Warnings
    let up_usb = out
        .iter()
        .filter(|a| {
            a.classification.class == AdapterClass::UsbTether && a.status == InterfaceStatus::Up
        })
        .count();
    if up_usb >= 2 {
        let subnets: Vec<String> = out
            .iter()
            .filter(|a| a.classification.class == AdapterClass::UsbTether)
            .flat_map(|a| {
                a.ipv4_addresses
                    .iter()
                    .map(|ip| ip.address.split('.').take(3).collect::<Vec<_>>().join("."))
            })
            .collect();
        let mut dedup = subnets.clone();
        dedup.sort();
        dedup.dedup();
        if dedup.len() < subnets.len() {
            warnings.push("Multiple USB tether adapters appear to share an IPv4 /24 prefix; binding/route behavior must be verified.".into());
        }
    }
    if out
        .iter()
        .any(|a| a.classification.class == AdapterClass::Tunnel)
    {
        warnings.push(
            "A tunnel/VPN adapter is present; discovery results may not reflect a clean baseline."
                .into(),
        );
    }

    let hostname = Command::new("hostname")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty());
    let timestamp_utc = chrono_like_now();

    Ok(DiscoverySnapshot {
        timestamp_utc,
        hostname,
        os: std::env::consts::OS.to_string(),
        adapters: out,
        routes,
        default_routes,
        warnings,
    })
}

pub fn discover_routes() -> Result<Vec<RouteInfo>> {
    let raw = run_ps_json(
        "Get-NetRoute | Select-Object AddressFamily,DestinationPrefix,NextHop,InterfaceIndex,InterfaceAlias,RouteMetric,InterfaceMetric,Protocol | ConvertTo-Json -Depth 4",
    )?;
    let routes: Vec<PsRoute> = parse_json_array(&raw).context("parsing routes")?;
    Ok(routes
        .into_iter()
        .map(|r| RouteInfo {
            address_family: match r.address_family.unwrap_or(0) {
                2 => "ipv4".into(),
                23 => "ipv6".into(),
                x => format!("af_{x}"),
            },
            destination_prefix: r.destination_prefix.unwrap_or_default(),
            next_hop: r.next_hop.unwrap_or_default(),
            interface_index: r.interface_index.unwrap_or(0),
            interface_alias: r.interface_alias,
            route_metric: r.route_metric.map(|v| v as u32),
            interface_metric: r.interface_metric,
            protocol: r.protocol.map(|p| p.to_string()),
        })
        .collect())
}

fn chrono_like_now() -> String {
    // Avoid adding chrono dependency; use PowerShell for ISO timestamp.
    run_ps_json("(Get-Date).ToUniversalTime().ToString('o')")
        .unwrap_or_else(|_| "unknown".into())
        .trim_matches('"')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_link_speed_units() {
        assert_eq!(parse_link_speed(Some("780 Mbps")), Some(780_000_000));
        assert_eq!(parse_link_speed(Some("1 Gbps")), Some(1_000_000_000));
        assert_eq!(parse_link_speed(Some("100 Kbps")), Some(100_000));
        assert_eq!(parse_link_speed(None), None);
    }

    #[test]
    fn parse_json_array_handles_single_object() {
        #[derive(Deserialize)]
        struct X {
            #[serde(rename = "A")]
            a: i32,
        }
        let v: Vec<X> = parse_json_array("{\"A\":1}").unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].a, 1);
    }

    #[test]
    fn classify_wifi() {
        let a = PsAdapter {
            name: Some("WiFi".into()),
            description: Some("Intel(R) Dual Band Wireless-AC 8260".into()),
            if_index: Some(1),
            status: Some("Up".into()),
            mac: None,
            link_speed: None,
            media_type: Some("Native 802.11".into()),
            physical_media_type: Some("Native 802.11".into()),
            is_virtual: Some(false),
            hardware_interface: Some(true),
            interface_type: Some(71),
        };
        let c = classify(&a);
        assert_eq!(c.class, AdapterClass::Wifi);
    }

    #[test]
    fn classify_usb_tether() {
        let a = PsAdapter {
            name: Some("Ethernet 3".into()),
            description: Some("Remote NDIS based Internet Sharing Device".into()),
            if_index: Some(5),
            status: Some("Up".into()),
            mac: None,
            link_speed: None,
            media_type: None,
            physical_media_type: Some("Unspecified".into()),
            is_virtual: Some(false),
            hardware_interface: Some(true),
            interface_type: Some(6),
        };
        let c = classify(&a);
        assert_eq!(c.class, AdapterClass::UsbTether);
    }

    #[test]
    fn classify_tunnel() {
        let a = PsAdapter {
            name: Some("MultiLink".into()),
            description: Some("Wintun Userspace Tunnel".into()),
            if_index: Some(20),
            status: Some("Up".into()),
            mac: None,
            link_speed: None,
            media_type: None,
            physical_media_type: Some("Unspecified".into()),
            is_virtual: Some(true),
            hardware_interface: Some(false),
            interface_type: Some(53),
        };
        let c = classify(&a);
        assert_eq!(c.class, AdapterClass::Tunnel);
    }

    #[test]
    fn classify_virtual_ethernet() {
        let a = PsAdapter {
            name: Some("vEthernet (WSL)".into()),
            description: Some("Hyper-V Virtual Ethernet Adapter".into()),
            if_index: Some(30),
            status: Some("Up".into()),
            mac: None,
            link_speed: None,
            media_type: Some("802.3".into()),
            physical_media_type: Some("Unspecified".into()),
            is_virtual: Some(true),
            hardware_interface: Some(false),
            interface_type: Some(6),
        };
        let c = classify(&a);
        assert_eq!(c.class, AdapterClass::Virtual);
    }

    #[test]
    fn discover_smoke_has_required_fields() {
        let snap = discover().expect("discover should succeed on Windows");
        assert!(!snap.os.is_empty());
        // At least one adapter should be present on a normal Windows machine.
        assert!(!snap.adapters.is_empty());
        let a = &snap.adapters[0];
        assert!(!a.name.is_empty());
        // JSON round-trip
        let json = serde_json::to_string(&snap).expect("serialize");
        assert!(json.contains("\"adapters\""));
        assert!(json.contains("\"default_routes\""));
    }
}
