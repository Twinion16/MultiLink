use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AdapterClass {
    Wifi,
    Ethernet,
    UsbTether,
    Bluetooth,
    Virtual,
    Loopback,
    Tunnel,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum InterfaceStatus {
    Up,
    Down,
    Dormant,
    Testing,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Evidence {
    pub kind: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Classification {
    pub class: AdapterClass,
    pub confidence: String,
    pub evidence: Vec<Evidence>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct IpAddressInfo {
    pub address: String,
    pub prefix_length: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AdapterCounters {
    pub rx_bytes: Option<u64>,
    pub tx_bytes: Option<u64>,
    pub rx_unicast_packets: Option<u64>,
    pub tx_unicast_packets: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AdapterInfo {
    pub name: String,
    pub description: String,
    pub if_index: u32,
    pub ipv6_if_index: Option<u32>,
    pub luid: String,
    pub mac: Option<String>,
    pub status: InterfaceStatus,
    pub adapter_type: String,
    pub classification: Classification,
    pub ipv4_addresses: Vec<IpAddressInfo>,
    pub ipv6_addresses: Vec<IpAddressInfo>,
    pub gateways: Vec<String>,
    pub dns_servers: Vec<String>,
    pub ipv4_metric: Option<u32>,
    pub ipv6_metric: Option<u32>,
    pub mtu: Option<u32>,
    pub link_speed_bps: Option<u64>,
    pub receive_link_speed_bps: Option<u64>,
    pub transmit_link_speed_bps: Option<u64>,
    pub counters: AdapterCounters,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RouteInfo {
    pub address_family: String,
    pub destination_prefix: String,
    pub next_hop: String,
    pub interface_index: u32,
    pub interface_alias: Option<String>,
    pub route_metric: Option<u32>,
    pub interface_metric: Option<u32>,
    pub protocol: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DefaultRouteInfo {
    pub address_family: String,
    pub interface_index: u32,
    pub interface_alias: Option<String>,
    pub gateway: String,
    pub route_metric: Option<u32>,
    pub interface_metric: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DiscoverySnapshot {
    pub timestamp_utc: String,
    pub hostname: Option<String>,
    pub os: String,
    pub adapters: Vec<AdapterInfo>,
    pub routes: Vec<RouteInfo>,
    pub default_routes: Vec<DefaultRouteInfo>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DoctorStatus {
    Ok,
    Warn,
    Fail,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DoctorCheck {
    pub id: String,
    pub status: DoctorStatus,
    pub summary: String,
    pub detail: Option<String>,
    pub recommendation: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DoctorReport {
    pub timestamp_utc: String,
    pub ok: bool,
    pub checks: Vec<DoctorCheck>,
}
