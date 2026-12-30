use crate::config::{DiscoveryOptions, selector_matches};
use crate::model::{
    AdapterClass, AdapterCounters, AdapterInfo, Classification, DefaultRouteInfo,
    DiscoverySnapshot, Evidence, InterfaceStatus, IpAddressInfo, RouteInfo,
};
use anyhow::{Context, Result, bail};
use std::ffi::c_void;
use std::mem::size_of;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ptr;
use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_DRP_ENUMERATOR_NAME, CM_DRP_SERVICE, CM_Get_DevNode_Registry_PropertyW,
    CM_Get_Device_ID_Size, CM_Get_Device_IDW, CM_Get_Parent, CM_LOCATE_DEVNODE_NORMAL,
    CM_Locate_DevNodeW,
};
use windows_sys::Win32::Foundation::{
    ERROR_BUFFER_OVERFLOW, ERROR_INSUFFICIENT_BUFFER, ERROR_NO_DATA, ERROR_NOT_FOUND,
    ERROR_SUCCESS, NO_ERROR,
};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    ConvertInterfaceLuidToAlias, ConvertInterfaceLuidToGuid, FreeMibTable,
    GAA_FLAG_INCLUDE_ALL_INTERFACES, GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_INCLUDE_PREFIX,
    GetAdaptersAddresses, GetIfEntry2, GetIpForwardTable2, IF_TYPE_ETHERNET_CSMACD,
    IF_TYPE_IEEE80211, IF_TYPE_PPP, IF_TYPE_PROP_VIRTUAL, IF_TYPE_SOFTWARE_LOOPBACK,
    IF_TYPE_TUNNEL, IF_TYPE_USB, IF_TYPE_WWANPP, IF_TYPE_WWANPP2, IP_ADAPTER_ADDRESSES_LH,
    MIB_IF_ROW2, MIB_IPFORWARD_TABLE2,
};
use windows_sys::Win32::NetworkManagement::Ndis::{
    IfOperStatusDormant, IfOperStatusDown, IfOperStatusLowerLayerDown, IfOperStatusNotPresent,
    IfOperStatusTesting, IfOperStatusUnknown, IfOperStatusUp, NET_LUID_LH, NdisMedium802_3,
    NdisMedium802_5, NdisMediumCoWan, NdisMediumIP, NdisMediumInfiniBand, NdisMediumIrda,
    NdisMediumLocalTalk, NdisMediumLoopback, NdisMediumNative802_11, NdisMediumTunnel,
    NdisMediumWan, NdisMediumWiMAX, NdisMediumWirelessWan, NdisPhysicalMedium802_3,
    NdisPhysicalMedium802_5, NdisPhysicalMediumBluetooth, NdisPhysicalMediumCableModem,
    NdisPhysicalMediumDSL, NdisPhysicalMediumFibreChannel, NdisPhysicalMediumInfiniband,
    NdisPhysicalMediumIrda, NdisPhysicalMediumNative802_11, NdisPhysicalMediumNative802_15_4,
    NdisPhysicalMediumOther, NdisPhysicalMediumPhoneLine, NdisPhysicalMediumPowerLine,
    NdisPhysicalMediumUWB, NdisPhysicalMediumUnspecified, NdisPhysicalMediumWiMax,
    NdisPhysicalMediumWiredCoWan, NdisPhysicalMediumWiredWAN, NdisPhysicalMediumWirelessLan,
    NdisPhysicalMediumWirelessWan,
};
use windows_sys::Win32::Networking::WinSock::{
    ADDRESS_FAMILY, AF_INET, AF_INET6, AF_UNSPEC, MIB_IPPROTO_BGP, MIB_IPPROTO_DHCP,
    MIB_IPPROTO_ICMP, MIB_IPPROTO_LOCAL, MIB_IPPROTO_NETMGMT, MIB_IPPROTO_NT_AUTOSTATIC,
    MIB_IPPROTO_NT_STATIC, MIB_IPPROTO_NT_STATIC_NON_DOD, MIB_IPPROTO_OSPF, MIB_IPPROTO_OTHER,
    MIB_IPPROTO_RIP, SOCKADDR_IN, SOCKADDR_IN6, SOCKADDR_INET, SOCKET_ADDRESS,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY, REG_SZ, RegCloseKey, RegOpenKeyExW,
    RegQueryValueExW,
};
use windows_sys::Win32::System::SystemInformation::{ComputerNameDnsHostname, GetComputerNameExW};

const HARDWARE_INTERFACE_FLAG: u8 = 0x01;
const FILTER_INTERFACE_FLAG: u8 = 0x02;

struct NativeAdapter {
    name: String,
    description: String,
    if_index: u32,
    ipv6_if_index: Option<u32>,
    luid: NET_LUID_LH,
    mac: Option<String>,
    oper_status: i32,
    if_type: u32,
    mtu: u32,
    ipv4_metric: u32,
    ipv6_metric: u32,
    ipv4_addresses: Vec<IpAddressInfo>,
    ipv6_addresses: Vec<IpAddressInfo>,
    gateways: Vec<String>,
    dns_servers: Vec<String>,
    receive_link_speed: u64,
    transmit_link_speed: u64,
}

struct ClassifyInput<'a> {
    name: &'a str,
    description: &'a str,
    if_type: u32,
    media_type: Option<&'a str>,
    physical_medium_type: Option<&'a str>,
    hardware_interface: Option<bool>,
    pnp_bus: Option<&'a str>,
    pnp_service: Option<&'a str>,
    pnp_parent_chain: Option<&'a str>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct PnpIdentity {
    bus: Option<String>,
    service: Option<String>,
    parent_chain: Vec<String>,
}

type Guid = windows_sys::core::GUID;

pub fn discover() -> Result<DiscoverySnapshot> {
    discover_with_options(&DiscoveryOptions::default())
}

/// What a program needs to use one adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterAddress {
    pub name: String,
    pub luid: String,
    pub if_index: u32,
    pub up: bool,
    pub mtu: u32,
    pub ipv4: Vec<Ipv4Addr>,
}

/// A short form of [`discover`] without routes, counters and device details,
/// fast enough to be repeated every few seconds. Read only.
pub fn adapter_addresses() -> Result<Vec<AdapterAddress>> {
    let adapters = collect_adapters().context("native Windows adapter discovery failed")?;
    let short = adapters.into_iter().map(|adapter| AdapterAddress {
        name: adapter.name,
        luid: format_luid(adapter.luid),
        if_index: adapter.if_index,
        up: adapter.oper_status == IfOperStatusUp,
        mtu: adapter.mtu,
        ipv4: adapter
            .ipv4_addresses
            .iter()
            .filter_map(|info| info.address.parse().ok())
            .collect(),
    });
    Ok(short.collect())
}

/// Discover adapters, apply in-memory manual classification overrides, and
/// return routes/default routes using the same read-only Win32 API surface.
pub fn discover_with_options(options: &DiscoveryOptions) -> Result<DiscoverySnapshot> {
    let native = collect_adapters().context("native Windows adapter discovery failed")?;

    let mut warnings = Vec::new();
    let mut out = Vec::with_capacity(native.len());
    let mut matched_overrides = vec![false; options.class_overrides.len()];

    for a in native {
        let (row, row_error) = match get_if_row(a.luid, a.if_index, a.ipv6_if_index) {
            Ok(row) => (Some(row), None),
            Err(code) => (None, Some(code)),
        };

        let if_type = row.as_ref().map(|r| r.Type).unwrap_or(a.if_type);
        // GAA_FLAG_INCLUDE_ALL_INTERFACES also exposes NDIS filter-layer
        // pseudo-interfaces (QoS/WFP filters); skip those, keep real adapters.
        if row
            .as_ref()
            .is_some_and(|r| (r.InterfaceAndOperStatusFlags._bitfield & FILTER_INTERFACE_FLAG) != 0)
        {
            continue;
        }
        let status = row
            .as_ref()
            .map(|r| status_from_oper(r.OperStatus))
            .unwrap_or_else(|| status_from_oper(a.oper_status));
        let hardware_interface = row
            .as_ref()
            .map(|r| (r.InterfaceAndOperStatusFlags._bitfield & HARDWARE_INTERFACE_FLAG) != 0);
        let media_type = row.as_ref().map(|r| media_type_name(r.MediaType));
        let physical_medium_type = row
            .as_ref()
            .map(|r| physical_medium_type_name(r.PhysicalMediumType));

        let mac = row
            .as_ref()
            .and_then(|r| format_mac(&r.PhysicalAddress, r.PhysicalAddressLength as usize))
            .or(a.mac);

        let mtu = row
            .as_ref()
            .map(|r| r.Mtu)
            .filter(|v| *v > 0)
            .or_else(|| (a.mtu > 0).then_some(a.mtu));

        let receive = row
            .as_ref()
            .map(|r| r.ReceiveLinkSpeed)
            .unwrap_or(a.receive_link_speed);
        let transmit = row
            .as_ref()
            .map(|r| r.TransmitLinkSpeed)
            .unwrap_or(a.transmit_link_speed);
        let receive_link_speed_bps = (receive > 0).then_some(receive);
        let transmit_link_speed_bps = (transmit > 0).then_some(transmit);
        let link_speed_bps = match (receive_link_speed_bps, transmit_link_speed_bps) {
            (Some(rx), Some(tx)) => Some(rx.max(tx)),
            (Some(rx), None) => Some(rx),
            (None, Some(tx)) => Some(tx),
            (None, None) => None,
        };

        let counters = match row.as_ref() {
            Some(r) => AdapterCounters {
                rx_bytes: Some(r.InOctets),
                tx_bytes: Some(r.OutOctets),
                rx_unicast_packets: Some(r.InUcastPkts),
                tx_unicast_packets: Some(r.OutUcastPkts),
            },
            None => AdapterCounters {
                rx_bytes: None,
                tx_bytes: None,
                rx_unicast_packets: None,
                tx_unicast_packets: None,
            },
        };

        let pnp = lookup_pnp_identity(a.luid);
        let parent_chain = pnp.parent_chain.join(" > ");
        let classification = classify(&ClassifyInput {
            name: &a.name,
            description: &a.description,
            if_type,
            media_type: media_type.as_deref(),
            physical_medium_type: physical_medium_type.as_deref(),
            hardware_interface,
            pnp_bus: pnp.bus.as_deref(),
            pnp_service: pnp.service.as_deref(),
            pnp_parent_chain: (!parent_chain.is_empty()).then_some(parent_chain.as_str()),
        });

        let mut notes = Vec::new();
        if let Some(code) = row_error {
            notes.push(format!(
                "GetIfEntry2 failed for ifIndex {} (Win32 error {code}); link speed/statistics may be incomplete",
                a.if_index
            ));
        }

        let mut adapter = AdapterInfo {
            name: a.name,
            description: a.description,
            if_index: a.if_index,
            ipv6_if_index: a.ipv6_if_index,
            luid: format_luid(a.luid),
            mac,
            status,
            adapter_type: if_type_name(if_type).to_string(),
            classification,
            ipv4_addresses: a.ipv4_addresses,
            ipv6_addresses: a.ipv6_addresses,
            gateways: a.gateways,
            dns_servers: a.dns_servers,
            ipv4_metric: normalize_metric(a.ipv4_metric),
            ipv6_metric: normalize_metric(a.ipv6_metric),
            mtu,
            link_speed_bps,
            receive_link_speed_bps,
            transmit_link_speed_bps,
            counters,
            notes,
        };
        apply_overrides(&mut adapter, options, &mut matched_overrides);
        out.push(adapter);
    }

    for (index, matched) in matched_overrides.iter().enumerate() {
        if !*matched {
            warnings.push(format!(
                "manual override selector '{}' matched no adapter",
                options.class_overrides[index].selector
            ));
        }
    }

    let active_usb: Vec<&AdapterInfo> = out
        .iter()
        .filter(|a| {
            a.classification.class == AdapterClass::UsbTether && a.status == InterfaceStatus::Up
        })
        .collect();
    if active_usb.len() >= 2 {
        let prefixes: Vec<String> = active_usb
            .iter()
            .flat_map(|a| a.ipv4_addresses.iter().map(|ip| ipv4_prefix24(&ip.address)))
            .collect();
        let mut unique_prefixes = prefixes.clone();
        unique_prefixes.sort();
        unique_prefixes.dedup();
        if unique_prefixes.len() < prefixes.len() {
            warnings.push(
                "Multiple active USB tether adapters share an IPv4 /24 prefix; per-interface binding and routing must be verified in the two-phone field test."
                    .into(),
            );
        }

        let gateways: Vec<String> = active_usb
            .iter()
            .flat_map(|a| a.gateways.iter().filter(|g| !g.is_empty()).cloned())
            .collect();
        let mut unique_gateways = gateways.clone();
        unique_gateways.sort();
        unique_gateways.dedup();
        if unique_gateways.len() < gateways.len() {
            warnings.push(
                "Multiple active USB tether adapters report the same gateway; verify IP_UNICAST_IF isolation with both phones connected."
                    .into(),
            );
        }
    }
    if out
        .iter()
        .any(|a| a.classification.class == AdapterClass::Tunnel && a.status == InterfaceStatus::Up)
    {
        warnings.push(
            "An active tunnel/VPN adapter is present; discovery results may not reflect a clean baseline."
                .into(),
        );
    }

    let mut routes = discover_routes().unwrap_or_else(|e| {
        warnings.push(format!("Route table enumeration failed: {e:#}"));
        Vec::new()
    });
    for route in &mut routes {
        if let Some(adapter) = out.iter().find(|a| a.if_index == route.interface_index) {
            route.interface_metric = match route.address_family.as_str() {
                "ipv4" => adapter.ipv4_metric,
                "ipv6" => adapter.ipv6_metric,
                _ => None,
            };
        }
    }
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

    Ok(DiscoverySnapshot {
        timestamp_utc: utc_now_rfc3339(),
        hostname: hostname(),
        os: std::env::consts::OS.to_string(),
        adapters: out,
        routes,
        default_routes,
        warnings,
    })
}

fn collect_adapters() -> Result<Vec<NativeAdapter>> {
    let flags =
        GAA_FLAG_INCLUDE_PREFIX | GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_INCLUDE_ALL_INTERFACES;
    let mut buffer: Vec<u64> = Vec::new();
    let mut buffer_size: u32 = 0;
    let mut succeeded = false;

    for _ in 0..6 {
        let buffer_ptr = if buffer.is_empty() {
            ptr::null_mut()
        } else {
            buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>()
        };
        let result = unsafe {
            GetAdaptersAddresses(
                AF_UNSPEC as u32,
                flags,
                ptr::null(),
                buffer_ptr,
                &mut buffer_size,
            )
        };
        if result == ERROR_SUCCESS {
            succeeded = true;
            break;
        }
        if result == ERROR_NO_DATA {
            return Ok(Vec::new());
        }
        if result == ERROR_BUFFER_OVERFLOW || result == ERROR_INSUFFICIENT_BUFFER {
            if buffer_size == 0 {
                bail!("GetAdaptersAddresses requested a buffer but reported size 0");
            }
            let words = (buffer_size as usize).div_ceil(size_of::<u64>());
            buffer = vec![0u64; words];
            buffer_size = (words * size_of::<u64>()) as u32;
            continue;
        }
        bail!("GetAdaptersAddresses failed with Win32 error {result}");
    }

    if !succeeded {
        bail!("GetAdaptersAddresses did not return a complete buffer");
    }

    let mut adapters = Vec::new();
    let mut current = buffer.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
    while !current.is_null() {
        let a = unsafe { &*current };
        let mut ipv4_addresses = Vec::new();
        let mut ipv6_addresses = Vec::new();
        let mut unicast = a.FirstUnicastAddress;
        while !unicast.is_null() {
            let entry = unsafe { &*unicast };
            if let Some((ip, _scope)) = sockaddr_from_socket_address(&entry.Address) {
                let info = IpAddressInfo {
                    address: ip.to_string(),
                    prefix_length: entry.OnLinkPrefixLength,
                };
                match ip {
                    IpAddr::V4(_) => ipv4_addresses.push(info),
                    IpAddr::V6(_) => ipv6_addresses.push(info),
                }
            }
            unicast = entry.Next;
        }

        let mut dns_servers = Vec::new();
        let mut dns = a.FirstDnsServerAddress;
        while !dns.is_null() {
            let entry = unsafe { &*dns };
            if let Some((ip, scope)) = sockaddr_from_socket_address(&entry.Address) {
                push_unique(&mut dns_servers, format_ip_with_scope(ip, scope));
            }
            dns = entry.Next;
        }

        let mut gateways = Vec::new();
        let mut gateway = a.FirstGatewayAddress;
        while !gateway.is_null() {
            let entry = unsafe { &*gateway };
            if let Some((ip, scope)) = sockaddr_from_socket_address(&entry.Address) {
                push_unique(&mut gateways, format_ip_with_scope(ip, scope));
            }
            gateway = entry.Next;
        }

        let ipv6_if_index = (a.Ipv6IfIndex != 0).then_some(a.Ipv6IfIndex);
        adapters.push(NativeAdapter {
            name: wide_string(a.FriendlyName),
            description: wide_string(a.Description),
            if_index: unsafe { a.Anonymous1.Anonymous.IfIndex },
            ipv6_if_index,
            luid: a.Luid,
            mac: format_mac(&a.PhysicalAddress, a.PhysicalAddressLength as usize),
            oper_status: a.OperStatus,
            if_type: a.IfType,
            mtu: a.Mtu,
            ipv4_metric: a.Ipv4Metric,
            ipv6_metric: a.Ipv6Metric,
            ipv4_addresses,
            ipv6_addresses,
            gateways,
            dns_servers,
            receive_link_speed: a.ReceiveLinkSpeed,
            transmit_link_speed: a.TransmitLinkSpeed,
        });
        current = a.Next;
    }

    Ok(adapters)
}

fn get_if_row(
    luid: NET_LUID_LH,
    if_index: u32,
    ipv6_if_index: Option<u32>,
) -> std::result::Result<MIB_IF_ROW2, u32> {
    let mut row = MIB_IF_ROW2::default();
    if unsafe { luid.Value } != 0 {
        row.InterfaceLuid = luid;
    } else if let Some(index) = (if_index != 0).then_some(if_index).or(ipv6_if_index) {
        row.InterfaceIndex = index;
    }
    let result = unsafe { GetIfEntry2(&mut row) };
    if result == NO_ERROR {
        Ok(row)
    } else {
        Err(result)
    }
}

fn sockaddr_from_socket_address(address: &SOCKET_ADDRESS) -> Option<(IpAddr, Option<u32>)> {
    if address.lpSockaddr.is_null() || address.iSockaddrLength < size_of::<u16>() as i32 {
        return None;
    }
    let family = unsafe { (*address.lpSockaddr).sa_family };
    match family {
        AF_INET if address.iSockaddrLength as usize >= size_of::<SOCKADDR_IN>() => {
            let sin = unsafe { &*(address.lpSockaddr.cast::<SOCKADDR_IN>()) };
            let octets = unsafe { sin.sin_addr.S_un.S_addr }.to_ne_bytes();
            Some((IpAddr::V4(Ipv4Addr::from(octets)), None))
        }
        AF_INET6 if address.iSockaddrLength as usize >= size_of::<SOCKADDR_IN6>() => {
            let sin6 = unsafe { &*(address.lpSockaddr.cast::<SOCKADDR_IN6>()) };
            let octets = unsafe { sin6.sin6_addr.u.Byte };
            let scope = unsafe { sin6.Anonymous.sin6_scope_id };
            Some((
                IpAddr::V6(Ipv6Addr::from(octets)),
                (scope != 0).then_some(scope),
            ))
        }
        _ => None,
    }
}

fn format_ip_with_scope(ip: IpAddr, scope: Option<u32>) -> String {
    match (ip, scope) {
        (IpAddr::V6(_), Some(scope)) => format!("{ip}%{scope}"),
        _ => ip.to_string(),
    }
}

fn push_unique(list: &mut Vec<String>, value: String) {
    if !value.is_empty() && !list.contains(&value) {
        list.push(value);
    }
}

fn wide_string(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    unsafe {
        while *ptr.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
    }
}

fn format_mac(bytes: &[u8], len: usize) -> Option<String> {
    let len = len.min(bytes.len());
    if len == 0 || bytes[..len].iter().all(|b| *b == 0) {
        return None;
    }
    Some(
        bytes[..len]
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join("-"),
    )
}

fn format_luid(luid: NET_LUID_LH) -> String {
    format!("0x{:016X}", unsafe { luid.Value })
}

fn normalize_metric(metric: u32) -> Option<u32> {
    if metric == 0 || metric == u32::MAX {
        None
    } else {
        Some(metric)
    }
}

fn ipv4_prefix24(address: &str) -> String {
    address.split('.').take(3).collect::<Vec<_>>().join(".")
}

#[allow(non_upper_case_globals)]
fn status_from_oper(status: i32) -> InterfaceStatus {
    match status {
        IfOperStatusUp => InterfaceStatus::Up,
        IfOperStatusDown | IfOperStatusNotPresent | IfOperStatusLowerLayerDown => {
            InterfaceStatus::Down
        }
        IfOperStatusTesting => InterfaceStatus::Testing,
        IfOperStatusUnknown => InterfaceStatus::Unknown,
        IfOperStatusDormant => InterfaceStatus::Dormant,
        _ => InterfaceStatus::Unknown,
    }
}

fn if_type_name(if_type: u32) -> &'static str {
    match if_type {
        IF_TYPE_ETHERNET_CSMACD => "ethernet_csmacd",
        IF_TYPE_IEEE80211 => "ieee80211",
        IF_TYPE_SOFTWARE_LOOPBACK => "software_loopback",
        IF_TYPE_TUNNEL => "tunnel",
        IF_TYPE_PROP_VIRTUAL => "prop_virtual",
        IF_TYPE_PPP => "ppp",
        IF_TYPE_USB => "usb",
        IF_TYPE_WWANPP => "wwanpp",
        IF_TYPE_WWANPP2 => "wwanpp2",
        _ => "other",
    }
}

#[allow(non_upper_case_globals)]
fn media_type_name(media: i32) -> String {
    match media {
        NdisMedium802_3 => "802.3".into(),
        NdisMedium802_5 => "802.5".into(),
        NdisMediumWan => "wan".into(),
        NdisMediumLocalTalk => "local_talk".into(),
        NdisMediumIrda => "irda".into(),
        NdisMediumWirelessWan => "wireless_wan".into(),
        NdisMediumCoWan => "co_wan".into(),
        NdisMediumInfiniBand => "infiniband".into(),
        NdisMediumTunnel => "tunnel".into(),
        NdisMediumNative802_11 => "native_802_11".into(),
        NdisMediumLoopback => "loopback".into(),
        NdisMediumWiMAX => "wimax".into(),
        NdisMediumIP => "ip".into(),
        other => format!("medium_{other}"),
    }
}

#[allow(non_upper_case_globals)]
fn physical_medium_type_name(medium: i32) -> String {
    match medium {
        NdisPhysicalMediumUnspecified => "unspecified".into(),
        NdisPhysicalMediumWirelessLan => "wireless_lan".into(),
        NdisPhysicalMediumWirelessWan => "wireless_wan".into(),
        NdisPhysicalMediumCableModem => "cable_modem".into(),
        NdisPhysicalMediumPhoneLine => "phone_line".into(),
        NdisPhysicalMediumPowerLine => "power_line".into(),
        NdisPhysicalMediumDSL => "dsl".into(),
        NdisPhysicalMediumFibreChannel => "fibre_channel".into(),
        NdisPhysicalMediumBluetooth => "bluetooth".into(),
        NdisPhysicalMediumInfiniband => "infiniband".into(),
        NdisPhysicalMediumWiMax => "wimax".into(),
        NdisPhysicalMediumUWB => "uwb".into(),
        NdisPhysicalMedium802_3 => "802.3".into(),
        NdisPhysicalMedium802_5 => "802.5".into(),
        NdisPhysicalMediumIrda => "irda".into(),
        NdisPhysicalMediumWiredWAN => "wired_wan".into(),
        NdisPhysicalMediumWiredCoWan => "wired_co_wan".into(),
        NdisPhysicalMediumOther => "other".into(),
        NdisPhysicalMediumNative802_11 => "native_802_11".into(),
        NdisPhysicalMediumNative802_15_4 => "native_802_15_4".into(),
        other => format!("physical_medium_{other}"),
    }
}

fn apply_overrides(adapter: &mut AdapterInfo, options: &DiscoveryOptions, matched: &mut [bool]) {
    for (index, class_override) in options.class_overrides.iter().enumerate() {
        if selector_matches(
            &class_override.selector,
            &adapter.name,
            adapter.if_index,
            &adapter.luid,
        ) {
            matched[index] = true;
            adapter.classification.class = class_override.class;
            adapter.classification.confidence = "manual".into();
            adapter.classification.evidence.push(Evidence {
                kind: "manual_override".into(),
                detail: format!(
                    "selector '{}' -> {}",
                    class_override.selector, class_override.class
                ),
            });
            adapter.notes.push(format!(
                "classification overridden manually by selector '{}' to {}",
                class_override.selector, class_override.class
            ));
        }
    }
}

fn lookup_pnp_identity(luid: NET_LUID_LH) -> PnpIdentity {
    let mut identity = PnpIdentity::default();
    let mut guid = Guid {
        data1: 0,
        data2: 0,
        data3: 0,
        data4: [0; 8],
    };
    if unsafe { ConvertInterfaceLuidToGuid(&luid, &mut guid) } != ERROR_SUCCESS {
        return identity;
    }
    let Some(instance_id) = pnp_instance_id(guid) else {
        return identity;
    };
    let instance_wide = to_wide(&instance_id);
    let mut devinst = 0u32;
    if unsafe {
        CM_Locate_DevNodeW(
            &mut devinst,
            instance_wide.as_ptr(),
            CM_LOCATE_DEVNODE_NORMAL,
        )
    } != 0
    {
        return identity;
    }

    identity.bus = cm_enumerator(devinst);
    identity.service = cm_registry_string(devinst, CM_DRP_SERVICE);

    let mut current = devinst;
    for _ in 0..8 {
        let mut parent = 0u32;
        if unsafe { CM_Get_Parent(&mut parent, current, 0) } != 0 {
            break;
        }
        if parent == 0 || parent == current {
            break;
        }
        if let Some(enumerator) = cm_enumerator(parent)
            && identity.parent_chain.last() != Some(&enumerator)
        {
            identity.parent_chain.push(enumerator);
        }
        current = parent;
    }
    identity
}

fn pnp_instance_id(guid: Guid) -> Option<String> {
    let guid_text = format_guid(guid);
    let path = format!(
        "SYSTEM\\CurrentControlSet\\Control\\Network\\{{4d36e972-e325-11ce-bfc1-08002be10318}}\\{guid_text}\\Connection"
    );
    let path_wide = to_wide(&path);
    let mut key: HKEY = ptr::null_mut();
    let result = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            path_wide.as_ptr(),
            0,
            KEY_READ | KEY_WOW64_64KEY,
            &mut key,
        )
    };
    if result != ERROR_SUCCESS {
        return None;
    }
    let _key = RegKeyGuard(key);

    let value_name = to_wide("PnpInstanceID");
    let mut value_type = 0u32;
    let mut size = 0u32;
    let size_result = unsafe {
        RegQueryValueExW(
            key,
            value_name.as_ptr(),
            ptr::null(),
            &mut value_type,
            ptr::null_mut(),
            &mut size,
        )
    };
    if size_result != ERROR_SUCCESS || value_type != REG_SZ || size == 0 || size > 4096 {
        return None;
    }
    let mut buffer = vec![0u8; size as usize + 2];
    let mut buffer_size = buffer.len() as u32;
    let value_result = unsafe {
        RegQueryValueExW(
            key,
            value_name.as_ptr(),
            ptr::null(),
            &mut value_type,
            buffer.as_mut_ptr(),
            &mut buffer_size,
        )
    };
    if value_result != ERROR_SUCCESS || value_type != REG_SZ {
        return None;
    }
    let usable = (buffer_size as usize).min(buffer.len());
    bytes_to_utf16_string(&buffer[..usable])
}

struct RegKeyGuard(HKEY);

impl Drop for RegKeyGuard {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

fn cm_enumerator(devinst: u32) -> Option<String> {
    cm_registry_string(devinst, CM_DRP_ENUMERATOR_NAME)
        .or_else(|| cm_device_id(devinst).and_then(|id| id.split('\\').next().map(str::to_string)))
        .map(|value| value.to_ascii_uppercase())
        .filter(|value| !value.is_empty())
}

fn cm_registry_string(devinst: u32, property: u32) -> Option<String> {
    let mut reg_type = 0u32;
    let mut needed = 0u32;
    let probe = unsafe {
        CM_Get_DevNode_Registry_PropertyW(
            devinst,
            property,
            &mut reg_type,
            ptr::null_mut(),
            &mut needed,
            0,
        )
    };
    // CR_BUFFER_SMALL (26) is expected when the buffer is null; some
    // properties can also report success with the required length.
    if !matches!(probe, 0 | 26) || needed == 0 || needed > 4096 {
        return None;
    }
    let mut buffer = vec![0u8; needed as usize + 2];
    let mut actual = buffer.len() as u32;
    let result = unsafe {
        CM_Get_DevNode_Registry_PropertyW(
            devinst,
            property,
            &mut reg_type,
            buffer.as_mut_ptr().cast::<c_void>(),
            &mut actual,
            0,
        )
    };
    if result != 0 || reg_type != REG_SZ {
        return None;
    }
    let usable = (actual as usize).min(buffer.len());
    bytes_to_utf16_string(&buffer[..usable])
}

fn cm_device_id(devinst: u32) -> Option<String> {
    let mut length = 0u32;
    if unsafe { CM_Get_Device_ID_Size(&mut length, devinst, 0) } != 0 || length == 0 || length > 512
    {
        return None;
    }
    let mut buffer = vec![0u16; length as usize + 1];
    if unsafe { CM_Get_Device_IDW(devinst, buffer.as_mut_ptr(), buffer.len() as u32, 0) } != 0 {
        return None;
    }
    let end = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    let value = String::from_utf16_lossy(&buffer[..end]);
    (!value.is_empty()).then_some(value)
}

fn bytes_to_utf16_string(bytes: &[u8]) -> Option<String> {
    let mut units = Vec::with_capacity(bytes.len() / 2);
    for chunk in bytes.as_chunks::<2>().0 {
        let unit = u16::from_ne_bytes(*chunk);
        if unit == 0 {
            break;
        }
        units.push(unit);
    }
    let value = String::from_utf16_lossy(&units).trim().to_string();
    (!value.is_empty()).then_some(value)
}

fn to_wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn format_guid(guid: Guid) -> String {
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        guid.data1,
        guid.data2,
        guid.data3,
        guid.data4[0],
        guid.data4[1],
        guid.data4[2],
        guid.data4[3],
        guid.data4[4],
        guid.data4[5],
        guid.data4[6],
        guid.data4[7]
    )
}

fn classify(input: &ClassifyInput<'_>) -> Classification {
    let name = input.name.to_lowercase();
    let desc = input.description.to_lowercase();
    let media = input.media_type.unwrap_or_default().to_lowercase();
    let physical = input
        .physical_medium_type
        .unwrap_or_default()
        .to_lowercase();
    let pnp_bus = input.pnp_bus.unwrap_or_default().to_lowercase();
    let pnp_service = input.pnp_service.unwrap_or_default().to_lowercase();

    let mut evidence = vec![
        Evidence {
            kind: "description".into(),
            detail: input.description.to_string(),
        },
        Evidence {
            kind: "if_type".into(),
            detail: format!("{} ({})", if_type_name(input.if_type), input.if_type),
        },
    ];
    if !media.is_empty() {
        evidence.push(Evidence {
            kind: "media".into(),
            detail: media.clone(),
        });
    }
    if !physical.is_empty() {
        evidence.push(Evidence {
            kind: "physical_medium".into(),
            detail: physical.clone(),
        });
    }
    if let Some(hardware) = input.hardware_interface {
        evidence.push(Evidence {
            kind: "hardware_interface".into(),
            detail: hardware.to_string(),
        });
    }
    if let Some(bus) = input.pnp_bus.filter(|value| !value.is_empty()) {
        evidence.push(Evidence {
            kind: "pnp_bus".into(),
            detail: bus.to_string(),
        });
    }
    if let Some(service) = input.pnp_service.filter(|value| !value.is_empty()) {
        evidence.push(Evidence {
            kind: "pnp_service".into(),
            detail: service.to_string(),
        });
    }
    if let Some(chain) = input.pnp_parent_chain.filter(|value| !value.is_empty()) {
        evidence.push(Evidence {
            kind: "pnp_parent_chain".into(),
            detail: chain.to_string(),
        });
    }

    let looks_loopback = input.if_type == IF_TYPE_SOFTWARE_LOOPBACK
        || name.contains("loopback")
        || desc.contains("loopback");
    let looks_tunnel = input.if_type == IF_TYPE_TUNNEL
        || desc.contains("wintun")
        || desc.contains("wireguard")
        || desc.contains("tap-windows")
        || desc.contains("openvpn")
        || name.contains("multilink")
        || desc.contains("teredo")
        || desc.contains("ip-https")
        || desc.contains("6to4")
        || desc.contains("isatap");
    let tether_service = pnp_service.contains("rndis")
        || pnp_service.contains("usbncm")
        || pnp_service.contains("tether");
    let looks_usb_tether = tether_service
        || desc.contains("rndis")
        || desc.contains("remote ndis")
        || desc.contains("ndis based internet sharing")
        || desc.contains("usb ethernet/rndis")
        || (desc.contains("usb")
            && (desc.contains("tether") || desc.contains("ndis") || desc.contains("android")))
        || (desc.contains("android")
            && (desc.contains("usb") || desc.contains("tether") || desc.contains("sharing")));
    let looks_bluetooth = pnp_bus.starts_with("bth")
        || pnp_service.contains("bthpan")
        || desc.contains("bluetooth")
        || media.contains("bluetooth")
        || physical.contains("bluetooth");
    let looks_virtual = input.hardware_interface == Some(false)
        || desc.contains("virtual")
        || desc.contains("hyper-v")
        || desc.contains("vmware")
        || desc.contains("vethernet")
        || desc.contains("wsl")
        || desc.contains("docker")
        || desc.contains("wan miniport")
        || desc.contains("wi-fi direct")
        || desc.contains("wifi direct")
        || desc.contains("kernel debug")
        || desc.contains("tailscale")
        || desc.contains("zerotier");
    let looks_wifi = input.if_type == IF_TYPE_IEEE80211
        || desc.contains("wi-fi")
        || desc.contains("wifi")
        || desc.contains("wireless")
        || desc.contains("802.11")
        || media.contains("802_11")
        || physical.contains("802_11")
        || physical.contains("wireless_lan");
    let looks_ethernet = input.if_type == IF_TYPE_ETHERNET_CSMACD
        || desc.contains("ethernet")
        || media.contains("802.3")
        || physical.contains("802.3");

    let (class, confidence) = if looks_loopback {
        (AdapterClass::Loopback, "high")
    } else if looks_tunnel {
        (AdapterClass::Tunnel, "high")
    } else if looks_usb_tether {
        (AdapterClass::UsbTether, "high")
    } else if looks_bluetooth {
        (AdapterClass::Bluetooth, "high")
    } else if looks_virtual {
        (AdapterClass::Virtual, "medium")
    } else if looks_wifi {
        (AdapterClass::Wifi, "high")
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

pub fn discover_routes() -> Result<Vec<RouteInfo>> {
    let mut routes = Vec::new();
    collect_forward_table(AF_INET, "ipv4", &mut routes)?;
    collect_forward_table(AF_INET6, "ipv6", &mut routes)?;
    Ok(routes)
}

struct MibTableGuard(*const MIB_IPFORWARD_TABLE2);

impl Drop for MibTableGuard {
    fn drop(&mut self) {
        unsafe { FreeMibTable(self.0 as *const c_void) };
    }
}

fn collect_forward_table(
    family: ADDRESS_FAMILY,
    family_name: &str,
    out: &mut Vec<RouteInfo>,
) -> Result<()> {
    let mut table: *mut MIB_IPFORWARD_TABLE2 = ptr::null_mut();
    let result = unsafe { GetIpForwardTable2(family, &mut table) };
    if result != NO_ERROR {
        if result == ERROR_NOT_FOUND || result == ERROR_NO_DATA {
            return Ok(());
        }
        bail!("GetIpForwardTable2({family_name}) failed with Win32 error {result}");
    }
    if table.is_null() {
        return Ok(());
    }
    let _guard = MibTableGuard(table);
    let count = unsafe { (*table).NumEntries as usize };
    let is_ipv4 = family == AF_INET;
    let table_ptr = unsafe { (*table).Table.as_ptr() };
    for index in 0..count {
        // MIB_IPFORWARD_TABLE2 uses the Windows flexible-array idiom.
        let row = unsafe { ptr::read(table_ptr.add(index)) };
        let destination = sockaddr_inet_ip(&row.DestinationPrefix.Prefix, is_ipv4);
        let next_hop = sockaddr_inet_ip(&row.NextHop, is_ipv4);
        let alias = interface_alias_for_luid(row.InterfaceLuid);
        out.push(RouteInfo {
            address_family: family_name.into(),
            destination_prefix: format!("{destination}/{}", row.DestinationPrefix.PrefixLength),
            next_hop: next_hop.to_string(),
            interface_index: row.InterfaceIndex,
            interface_alias: alias,
            route_metric: Some(row.Metric),
            interface_metric: None,
            protocol: Some(route_protocol_name(row.Protocol)),
        });
    }
    Ok(())
}

fn sockaddr_inet_ip(address: &SOCKADDR_INET, is_ipv4: bool) -> IpAddr {
    if is_ipv4 {
        let sin = unsafe { &address.Ipv4 };
        let addr = unsafe { sin.sin_addr.S_un.S_addr };
        IpAddr::V4(Ipv4Addr::from(addr.to_ne_bytes()))
    } else {
        let sin6 = unsafe { &address.Ipv6 };
        IpAddr::V6(Ipv6Addr::from(unsafe { sin6.sin6_addr.u.Byte }))
    }
}

fn interface_alias_for_luid(luid: NET_LUID_LH) -> Option<String> {
    let mut buffer = [0u16; 257];
    let result = unsafe { ConvertInterfaceLuidToAlias(&luid, buffer.as_mut_ptr(), buffer.len()) };
    if result != NO_ERROR {
        return None;
    }
    let len = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
    let alias = String::from_utf16_lossy(&buffer[..len]);
    (!alias.is_empty()).then_some(alias)
}

fn route_protocol_name(protocol: i32) -> String {
    match protocol {
        MIB_IPPROTO_OTHER => "other".into(),
        MIB_IPPROTO_LOCAL => "local".into(),
        MIB_IPPROTO_NETMGMT => "netmgmt".into(),
        MIB_IPPROTO_ICMP => "icmp".into(),
        MIB_IPPROTO_RIP => "rip".into(),
        MIB_IPPROTO_OSPF => "ospf".into(),
        MIB_IPPROTO_BGP => "bgp".into(),
        MIB_IPPROTO_DHCP => "dhcp".into(),
        MIB_IPPROTO_NT_AUTOSTATIC => "autostatic".into(),
        MIB_IPPROTO_NT_STATIC => "static".into(),
        MIB_IPPROTO_NT_STATIC_NON_DOD => "static_non_dod".into(),
        other => format!("protocol_{other}"),
    }
}

fn hostname() -> Option<String> {
    let mut buffer = [0u16; 256];
    let mut size = buffer.len() as u32;
    let ok = unsafe { GetComputerNameExW(ComputerNameDnsHostname, buffer.as_mut_ptr(), &mut size) };
    if ok == 0 || size == 0 {
        return None;
    }
    let name = String::from_utf16_lossy(&buffer[..size as usize]);
    (!name.is_empty()).then_some(name)
}

pub(crate) fn utc_now_rfc3339() -> String {
    let duration = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = duration.as_secs();
    let millis = duration.subsec_millis();
    let days = (secs / 86_400) as i64;
    let seconds_of_day = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    let hour = seconds_of_day / 3_600;
    let minute = (seconds_of_day % 3_600) / 60;
    let second = seconds_of_day % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

fn civil_from_days(days_since_unix_epoch: i64) -> (i64, u32, u32) {
    // Howard Hinnant's civil-from-days algorithm.
    let z = days_since_unix_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input<'a>(name: &'a str, description: &'a str) -> ClassifyInput<'a> {
        ClassifyInput {
            name,
            description,
            if_type: IF_TYPE_ETHERNET_CSMACD,
            media_type: Some("802.3"),
            physical_medium_type: Some("802.3"),
            hardware_interface: Some(true),
            pnp_bus: None,
            pnp_service: None,
            pnp_parent_chain: None,
        }
    }

    #[test]
    fn classify_wifi() {
        let mut a = input("WiFi", "Intel(R) Dual Band Wireless-AC 8260");
        a.if_type = IF_TYPE_IEEE80211;
        a.media_type = Some("native_802_11");
        a.physical_medium_type = Some("native_802_11");
        let c = classify(&a);
        assert_eq!(c.class, AdapterClass::Wifi);
        assert_eq!(c.confidence, "high");
        assert!(c.evidence.iter().any(|e| e.kind == "if_type"));
    }

    #[test]
    fn classify_usb_tether() {
        let a = input("Ethernet 3", "Remote NDIS based Internet Sharing Device");
        let c = classify(&a);
        assert_eq!(c.class, AdapterClass::UsbTether);
    }

    #[test]
    fn classify_android_usb_tether() {
        let a = input("Ethernet 4", "Android USB Tethering");
        let c = classify(&a);
        assert_eq!(c.class, AdapterClass::UsbTether);
    }

    #[test]
    fn classify_usb_tether_from_pnp_rndis_service() {
        let mut a = input("Ethernet 5", "USB Ethernet Device");
        a.pnp_bus = Some("USB");
        a.pnp_service = Some("RNDISMP6");
        a.pnp_parent_chain = Some("USB > PCI");
        let c = classify(&a);
        assert_eq!(c.class, AdapterClass::UsbTether);
        assert_eq!(c.confidence, "high");
        assert!(
            c.evidence
                .iter()
                .any(|e| e.kind == "pnp_bus" && e.detail == "USB")
        );
        assert!(
            c.evidence
                .iter()
                .any(|e| e.kind == "pnp_service" && e.detail == "RNDISMP6")
        );
        assert!(
            c.evidence
                .iter()
                .any(|e| e.kind == "pnp_parent_chain" && e.detail == "USB > PCI")
        );
    }

    #[test]
    fn classify_generic_usb_ethernet_is_not_tether() {
        let mut a = input("Ethernet 6", "Realtek USB GbE Family Controller");
        a.pnp_bus = Some("USB");
        a.pnp_service = Some("rtux64w10");
        let c = classify(&a);
        assert_eq!(c.class, AdapterClass::Ethernet);
        assert_ne!(c.class, AdapterClass::UsbTether);
        assert!(c.evidence.iter().any(|e| e.kind == "pnp_bus"));
        assert!(c.evidence.iter().any(|e| e.kind == "pnp_service"));
    }

    #[test]
    fn classify_bluetooth_from_pnp_bus() {
        let mut a = input(
            "Bluetooth Network Connection",
            "Personal Area Network Device",
        );
        a.pnp_bus = Some("BTHENUM");
        let c = classify(&a);
        assert_eq!(c.class, AdapterClass::Bluetooth);
    }

    #[test]
    fn apply_manual_overrides_sets_class_evidence_and_matches() {
        let mut adapter = AdapterInfo {
            name: "Wi-Fi".into(),
            description: "Synthetic test adapter".into(),
            if_index: 10,
            ipv6_if_index: Some(10),
            luid: "0x000000000000000A".into(),
            mac: None,
            status: InterfaceStatus::Up,
            adapter_type: "ethernet_csmacd".into(),
            classification: Classification {
                class: AdapterClass::Ethernet,
                confidence: "medium".into(),
                evidence: vec![Evidence {
                    kind: "description".into(),
                    detail: "Synthetic test adapter".into(),
                }],
            },
            ipv4_addresses: Vec::new(),
            ipv6_addresses: Vec::new(),
            gateways: Vec::new(),
            dns_servers: Vec::new(),
            ipv4_metric: None,
            ipv6_metric: None,
            mtu: Some(1500),
            link_speed_bps: None,
            receive_link_speed_bps: None,
            transmit_link_speed_bps: None,
            counters: AdapterCounters {
                rx_bytes: None,
                tx_bytes: None,
                rx_unicast_packets: None,
                tx_unicast_packets: None,
            },
            notes: Vec::new(),
        };
        let options = DiscoveryOptions {
            class_overrides: vec![
                crate::config::ClassOverride {
                    selector: "wi-fi".into(),
                    class: AdapterClass::Tunnel,
                },
                crate::config::ClassOverride {
                    selector: "0x000000000000000a".into(),
                    class: AdapterClass::Wifi,
                },
                crate::config::ClassOverride {
                    selector: "missing".into(),
                    class: AdapterClass::Virtual,
                },
            ],
        };
        let mut matched = vec![false; options.class_overrides.len()];
        apply_overrides(&mut adapter, &options, &mut matched);
        assert_eq!(
            matched,
            vec![true, true, false],
            "selector matches should be tracked per override"
        );
        assert_eq!(adapter.classification.class, AdapterClass::Wifi);
        assert_eq!(adapter.classification.confidence, "manual");
        assert_eq!(
            adapter
                .classification
                .evidence
                .iter()
                .filter(|e| e.kind == "manual_override")
                .count(),
            2
        );
        assert_eq!(adapter.notes.len(), 2);
        assert!(adapter.notes[1].contains("0x000000000000000a"));
    }

    #[test]
    fn classify_tunnel() {
        let mut a = input("MultiLink", "Wintun Userspace Tunnel");
        a.if_type = IF_TYPE_TUNNEL;
        a.media_type = None;
        a.physical_medium_type = None;
        a.hardware_interface = Some(false);
        let c = classify(&a);
        assert_eq!(c.class, AdapterClass::Tunnel);
    }

    #[test]
    fn classify_virtual_ethernet() {
        let mut a = input("vEthernet (WSL)", "Hyper-V Virtual Ethernet Adapter");
        a.hardware_interface = Some(false);
        let c = classify(&a);
        assert_eq!(c.class, AdapterClass::Virtual);
    }

    #[test]
    fn classify_wifi_direct_virtual_adapter_as_virtual() {
        let mut a = input(
            "Local Area Connection* 1",
            "Microsoft Wi-Fi Direct Virtual Adapter",
        );
        a.if_type = IF_TYPE_IEEE80211;
        a.hardware_interface = Some(false);
        let c = classify(&a);
        assert_eq!(c.class, AdapterClass::Virtual);
    }

    #[test]
    fn classify_wan_miniport_as_virtual() {
        let mut a = input("Local Area Connection* 9", "WAN Miniport (IPv6)");
        a.hardware_interface = Some(false);
        let c = classify(&a);
        assert_eq!(c.class, AdapterClass::Virtual);
    }

    #[test]
    fn classify_loopback() {
        let mut a = input(
            "Loopback Pseudo-Interface 1",
            "Software Loopback Interface 1",
        );
        a.if_type = IF_TYPE_SOFTWARE_LOOPBACK;
        a.hardware_interface = Some(false);
        let c = classify(&a);
        assert_eq!(c.class, AdapterClass::Loopback);
    }

    #[test]
    fn luid_format_is_fixed_width_hex() {
        let luid = NET_LUID_LH {
            Value: 0x0000_0000_000A_0000,
        };
        assert_eq!(format_luid(luid), "0x00000000000A0000");
    }

    #[test]
    fn metric_normalization_handles_disabled_values() {
        assert_eq!(normalize_metric(35), Some(35));
        assert_eq!(normalize_metric(0), None);
        assert_eq!(normalize_metric(u32::MAX), None);
    }

    #[test]
    fn timestamp_conversion_handles_epoch_and_leap_day() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
        assert_eq!(civil_from_days(20_454), (2026, 1, 1));
    }

    #[test]
    fn mac_formatting_skips_empty_and_zero() {
        assert_eq!(format_mac(&[], 0), None);
        assert_eq!(format_mac(&[0; 6], 6), None);
        assert_eq!(
            format_mac(&[0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF], 6),
            Some("AA-BB-CC-DD-EE-FF".into())
        );
    }
}
