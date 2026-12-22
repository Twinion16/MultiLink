//! Interface-bound TCP reachability probes.
//!
//! Each probe opens a fresh Winsock TCP socket, selects the adapter with
//! `IP_UNICAST_IF` (IPv4, network byte order) or `IPV6_UNICAST_IF` (IPv6, host
//! byte order), and performs a nonblocking connect with a bounded timeout.
//! Nothing in the Windows network configuration is modified.

use crate::config::{DiscoveryOptions, adapter_matches_selector};
use crate::discovery::{discover_with_options, utc_now_rfc3339};
use crate::model::{
    AdapterClass, AdapterInfo, AddressFamily, InterfaceStatus, ProbeReport, ProbeResult,
    ProbeSummary, ProbeTarget,
};
use anyhow::{Context, Result, anyhow, bail};
use std::mem::size_of;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ptr;
use std::str::FromStr;
use std::time::Instant;
use windows_sys::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, FD_SET, FIONBIO, IN_ADDR, IN_ADDR_0, IN6_ADDR, IN6_ADDR_0, INVALID_SOCKET,
    IP_UNICAST_IF, IPPROTO_IP, IPPROTO_IPV6, IPPROTO_TCP, IPV6_UNICAST_IF, SO_ERROR, SOCK_STREAM,
    SOCKADDR, SOCKADDR_IN, SOCKADDR_IN6, SOCKET, SOCKET_ERROR, SOL_SOCKET, TIMEVAL, WSACleanup,
    WSADATA, WSAEACCES, WSAEADDRNOTAVAIL, WSAEALREADY, WSAECONNREFUSED, WSAEFAULT, WSAEHOSTUNREACH,
    WSAEINPROGRESS, WSAEINVAL, WSAENETDOWN, WSAENETUNREACH, WSAENOTSOCK, WSAETIMEDOUT,
    WSAEWOULDBLOCK, WSAGetLastError, WSAStartup, closesocket, connect, getsockopt, ioctlsocket,
    select, setsockopt, socket,
};

pub const MAX_TIMEOUT_MS: u64 = 60_000;

/// Default probe targets: Cloudflare's public IPv4 and IPv6 TCP/443 endpoints.
pub fn default_targets() -> Vec<ProbeTarget> {
    vec![
        ProbeTarget {
            family: AddressFamily::Ipv4,
            address: "1.1.1.1".into(),
            port: 443,
        },
        ProbeTarget {
            family: AddressFamily::Ipv6,
            address: "2606:4700:4700::1111".into(),
            port: 443,
        },
    ]
}

/// Parse a literal target address from CLI syntax.
///
/// IPv4 uses `address:port`; IPv6 uses `[address]:port`. No DNS resolution is
/// performed, so probes cannot accidentally depend on the system resolver.
pub fn parse_target(family: AddressFamily, input: &str) -> Result<ProbeTarget> {
    let trimmed = input.trim();
    match family {
        AddressFamily::Ipv4 => {
            let (address_text, port_text) = trimmed
                .rsplit_once(':')
                .ok_or_else(|| anyhow!("IPv4 target must use ADDRESS:PORT"))?;
            if address_text.contains(':') {
                bail!("IPv4 target must use ADDRESS:PORT (not [ADDRESS]:PORT)");
            }
            let address = Ipv4Addr::from_str(address_text)
                .with_context(|| format!("invalid IPv4 address '{address_text}'"))?;
            let port = parse_port(port_text)?;
            Ok(ProbeTarget {
                family,
                address: address.to_string(),
                port,
            })
        }
        AddressFamily::Ipv6 => {
            let rest = trimmed
                .strip_prefix('[')
                .ok_or_else(|| anyhow!("IPv6 target must use [ADDRESS]:PORT"))?;
            let (address_text, port_text) = rest
                .split_once("]:")
                .ok_or_else(|| anyhow!("IPv6 target must use [ADDRESS]:PORT"))?;
            let address = Ipv6Addr::from_str(address_text)
                .with_context(|| format!("invalid IPv6 address '{address_text}'"))?;
            let port = parse_port(port_text)?;
            Ok(ProbeTarget {
                family,
                address: address.to_string(),
                port,
            })
        }
    }
}

fn parse_port(text: &str) -> Result<u16> {
    let port: u16 = text
        .parse()
        .with_context(|| format!("invalid TCP port '{text}'"))?;
    if port == 0 {
        bail!("TCP port must be 1..=65535");
    }
    Ok(port)
}

/// Verify that the Winsock probe transport can be initialized without sending
/// any traffic or modifying system configuration.
pub fn winsock_ready() -> std::result::Result<(), String> {
    WinsockSession::start().map(|_| ())
}

/// Choose adapters for probing.
///
/// Without an explicit selector, only active (`Up`) non-loopback,
/// non-virtual, non-tunnel interfaces are chosen. An explicit selector accepts
/// the adapter alias (case-insensitive), decimal `ifIndex`, or LUID.
pub fn select_adapters(
    adapters: &[AdapterInfo],
    selector: Option<&str>,
) -> Result<Vec<AdapterInfo>> {
    if let Some(raw_selector) = selector {
        let selector = raw_selector.trim();
        if selector.is_empty() {
            bail!("interface selector must not be empty");
        }
        let mut matches: Vec<AdapterInfo> = adapters
            .iter()
            .filter(|adapter| adapter_matches_selector(adapter, selector))
            .cloned()
            .collect();
        matches.sort_by_key(|adapter| adapter.if_index);
        return match matches.len() {
            0 => bail!(
                "no adapter matches interface selector '{selector}'; use `multilink discover` to inspect aliases, ifIndexes, and LUIDs"
            ),
            1 => Ok(matches),
            _ => bail!(
                "interface selector '{selector}' matched {} adapters; use a unique alias, ifIndex, or LUID",
                matches.len()
            ),
        };
    }

    let mut selected: Vec<AdapterInfo> = adapters
        .iter()
        .filter(|adapter| {
            adapter.if_index != 0
                && adapter.status == InterfaceStatus::Up
                && !matches!(
                    adapter.classification.class,
                    AdapterClass::Loopback | AdapterClass::Virtual | AdapterClass::Tunnel
                )
        })
        .cloned()
        .collect();
    selected.sort_by_key(|adapter| adapter.if_index);
    if selected.is_empty() {
        bail!(
            "no eligible active adapters found; use `--interface <alias|ifIndex|LUID>` to select one explicitly"
        );
    }
    Ok(selected)
}

/// Discover adapters, select interfaces, and probe every target from each.
pub fn probe_adapters(
    selector: Option<&str>,
    targets: &[ProbeTarget],
    timeout_ms: u64,
) -> Result<ProbeReport> {
    probe_adapters_with_options(selector, targets, timeout_ms, &DiscoveryOptions::default())
}

/// Probe adapters after applying in-memory discovery/classification options.
pub fn probe_adapters_with_options(
    selector: Option<&str>,
    targets: &[ProbeTarget],
    timeout_ms: u64,
    options: &DiscoveryOptions,
) -> Result<ProbeReport> {
    validate_timeout(timeout_ms)?;
    if targets.is_empty() {
        bail!("at least one probe target is required");
    }
    for target in targets {
        validate_target(target)
            .with_context(|| format!("invalid probe target {}", target.label()))?;
    }

    let snapshot = discover_with_options(options).context("discovery failed before probing")?;
    let adapters = select_adapters(&snapshot.adapters, selector)?;

    let mut results = Vec::with_capacity(adapters.len() * targets.len());
    for adapter in &adapters {
        for target in targets {
            results.push(probe_target(adapter, target, timeout_ms));
        }
    }
    let succeeded = results.iter().filter(|result| result.success).count();
    let total = results.len();
    Ok(ProbeReport {
        timestamp_utc: utc_now_rfc3339(),
        timeout_ms,
        targets: targets.to_vec(),
        summary: ProbeSummary {
            total,
            succeeded,
            failed: total - succeeded,
        },
        results,
    })
}

fn validate_timeout(timeout_ms: u64) -> Result<()> {
    if timeout_ms == 0 || timeout_ms > MAX_TIMEOUT_MS {
        bail!("timeout must be in 1..={MAX_TIMEOUT_MS} ms");
    }
    Ok(())
}

fn validate_target(target: &ProbeTarget) -> Result<IpAddr> {
    if target.port == 0 {
        bail!("TCP port must be 1..=65535");
    }
    let ip = IpAddr::from_str(&target.address)
        .with_context(|| format!("invalid IP address '{}'", target.address))?;
    match (target.family, ip) {
        (AddressFamily::Ipv4, IpAddr::V4(_)) | (AddressFamily::Ipv6, IpAddr::V6(_)) => Ok(ip),
        _ => bail!(
            "address '{}' does not match family {:?}",
            target.address,
            target.family
        ),
    }
}

fn option_name(family: AddressFamily) -> &'static str {
    match family {
        AddressFamily::Ipv4 => "IP_UNICAST_IF",
        AddressFamily::Ipv6 => "IPV6_UNICAST_IF",
    }
}

/// `IP_UNICAST_IF` expects the interface index in network byte order.
fn ipv4_unicast_if_option(if_index: u32) -> [u8; 4] {
    if_index.to_be_bytes()
}

/// `IPV6_UNICAST_IF` expects the interface index in host byte order.
fn ipv6_unicast_if_option(if_index: u32) -> [u8; 4] {
    if_index.to_ne_bytes()
}

/// Probe one target from one interface without modifying system state.
pub fn probe_target(adapter: &AdapterInfo, target: &ProbeTarget, timeout_ms: u64) -> ProbeResult {
    let mut result = ProbeResult {
        interface_index: adapter.if_index,
        interface_alias: adapter.name.clone(),
        interface_class: adapter.classification.class,
        family: target.family,
        target: target.label(),
        socket_option: format!("{}={}", option_name(target.family), adapter.if_index),
        success: false,
        latency_us: None,
        error: None,
    };
    match probe_target_inner(adapter.if_index, target, timeout_ms) {
        Ok(latency_us) => {
            result.success = true;
            result.latency_us = Some(latency_us);
        }
        Err(error) => result.error = Some(error),
    }
    result
}

fn probe_target_inner(
    if_index: u32,
    target: &ProbeTarget,
    timeout_ms: u64,
) -> std::result::Result<u64, String> {
    if if_index == 0 {
        return Err("interface index must be non-zero".into());
    }
    validate_timeout(timeout_ms).map_err(|error| error.to_string())?;
    let ip = validate_target(target).map_err(|error| error.to_string())?;

    let _winsock = WinsockSession::start()?;
    let family = match target.family {
        AddressFamily::Ipv4 => AF_INET as i32,
        AddressFamily::Ipv6 => AF_INET6 as i32,
    };
    let raw_socket = unsafe { socket(family, SOCK_STREAM, IPPROTO_TCP) };
    if raw_socket == INVALID_SOCKET {
        return Err(format!(
            "socket: {}",
            format_wsa_error(unsafe { WSAGetLastError() })
        ));
    }
    let _socket = OwnedSocket(raw_socket);

    let (level, optname, option_value) = match target.family {
        AddressFamily::Ipv4 => (IPPROTO_IP, IP_UNICAST_IF, ipv4_unicast_if_option(if_index)),
        AddressFamily::Ipv6 => (
            IPPROTO_IPV6,
            IPV6_UNICAST_IF,
            ipv6_unicast_if_option(if_index),
        ),
    };
    let option_result = unsafe {
        setsockopt(
            raw_socket,
            level,
            optname,
            option_value.as_ptr(),
            option_value.len() as i32,
        )
    };
    if option_result == SOCKET_ERROR {
        return Err(format!(
            "setsockopt {}: {}",
            option_name(target.family),
            format_wsa_error(unsafe { WSAGetLastError() })
        ));
    }

    let mut nonblocking: u32 = 1;
    if unsafe { ioctlsocket(raw_socket, FIONBIO, &mut nonblocking) } == SOCKET_ERROR {
        return Err(format!(
            "ioctlsocket(FIONBIO): {}",
            format_wsa_error(unsafe { WSAGetLastError() })
        ));
    }

    let peer = SockAddr::new(ip, target.port);
    let started = Instant::now();
    let connect_result = unsafe { connect(raw_socket, peer.as_ptr(), peer.len()) };
    if connect_result == SOCKET_ERROR {
        let error = unsafe { WSAGetLastError() };
        if !matches!(error, WSAEWOULDBLOCK | WSAEINPROGRESS | WSAEALREADY) {
            return Err(format!("connect: {}", format_wsa_error(error)));
        }

        let mut write_set = socket_set(raw_socket);
        let mut except_set = socket_set(raw_socket);
        let timeout = TIMEVAL {
            tv_sec: (timeout_ms / 1000) as i32,
            tv_usec: ((timeout_ms % 1000) * 1000) as i32,
        };
        let ready = unsafe {
            select(
                0,
                ptr::null_mut(),
                &mut write_set,
                &mut except_set,
                &timeout,
            )
        };
        if ready == SOCKET_ERROR {
            return Err(format!(
                "select: {}",
                format_wsa_error(unsafe { WSAGetLastError() })
            ));
        }
        if ready == 0 {
            return Err(format!("timeout after {timeout_ms} ms"));
        }

        let mut so_error: i32 = 0;
        let mut length = size_of::<i32>() as i32;
        let get_result = unsafe {
            getsockopt(
                raw_socket,
                SOL_SOCKET,
                SO_ERROR,
                (&mut so_error as *mut i32).cast::<u8>(),
                &mut length,
            )
        };
        if get_result == SOCKET_ERROR {
            return Err(format!(
                "getsockopt(SO_ERROR): {}",
                format_wsa_error(unsafe { WSAGetLastError() })
            ));
        }
        if so_error != 0 {
            return Err(format!("connect: {}", format_wsa_error(so_error)));
        }
    }

    let latency_us = started.elapsed().as_micros().min(u64::MAX as u128) as u64;
    Ok(latency_us)
}

struct WinsockSession;

impl WinsockSession {
    fn start() -> std::result::Result<Self, String> {
        let mut data: WSADATA = unsafe { std::mem::zeroed() };
        let result = unsafe { WSAStartup(0x0202, &mut data) };
        if result == 0 {
            Ok(Self)
        } else {
            Err(format!("WSAStartup failed: {}", format_wsa_error(result)))
        }
    }
}

impl Drop for WinsockSession {
    fn drop(&mut self) {
        unsafe {
            WSACleanup();
        }
    }
}

fn socket_set(socket: SOCKET) -> FD_SET {
    let mut fd_array = [0; 64];
    fd_array[0] = socket;
    FD_SET {
        fd_count: 1,
        fd_array,
    }
}

struct OwnedSocket(SOCKET);

impl Drop for OwnedSocket {
    fn drop(&mut self) {
        unsafe {
            closesocket(self.0);
        }
    }
}

enum SockAddr {
    V4(SOCKADDR_IN),
    V6(SOCKADDR_IN6),
}

impl SockAddr {
    fn new(ip: IpAddr, port: u16) -> Self {
        match ip {
            IpAddr::V4(address) => Self::V4(SOCKADDR_IN {
                sin_family: AF_INET,
                sin_port: port.to_be(),
                sin_addr: IN_ADDR {
                    S_un: IN_ADDR_0 {
                        S_addr: u32::from_ne_bytes(address.octets()),
                    },
                },
                ..Default::default()
            }),
            IpAddr::V6(address) => Self::V6(SOCKADDR_IN6 {
                sin6_family: AF_INET6,
                sin6_port: port.to_be(),
                sin6_addr: IN6_ADDR {
                    u: IN6_ADDR_0 {
                        Byte: address.octets(),
                    },
                },
                ..Default::default()
            }),
        }
    }

    fn as_ptr(&self) -> *const SOCKADDR {
        match self {
            Self::V4(sockaddr) => (sockaddr as *const SOCKADDR_IN).cast::<SOCKADDR>(),
            Self::V6(sockaddr) => (sockaddr as *const SOCKADDR_IN6).cast::<SOCKADDR>(),
        }
    }

    fn len(&self) -> i32 {
        match self {
            Self::V4(_) => size_of::<SOCKADDR_IN>() as i32,
            Self::V6(_) => size_of::<SOCKADDR_IN6>() as i32,
        }
    }
}

fn format_wsa_error(code: i32) -> String {
    let name = match code {
        WSAECONNREFUSED => "WSAECONNREFUSED",
        WSAETIMEDOUT => "WSAETIMEDOUT",
        WSAEHOSTUNREACH => "WSAEHOSTUNREACH",
        WSAENETUNREACH => "WSAENETUNREACH",
        WSAEADDRNOTAVAIL => "WSAEADDRNOTAVAIL",
        WSAEACCES => "WSAEACCES",
        WSAEINVAL => "WSAEINVAL",
        WSAENOTSOCK => "WSAENOTSOCK",
        WSAENETDOWN => "WSAENETDOWN",
        WSAEFAULT => "WSAEFAULT",
        WSAEWOULDBLOCK => "WSAEWOULDBLOCK",
        WSAEINPROGRESS => "WSAEINPROGRESS",
        WSAEALREADY => "WSAEALREADY",
        _ => "WSA error",
    };
    format!("{name} ({code})")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Classification, Evidence};

    fn adapter(
        name: &str,
        if_index: u32,
        class: AdapterClass,
        status: InterfaceStatus,
    ) -> AdapterInfo {
        AdapterInfo {
            name: name.into(),
            description: format!("{name} description"),
            if_index,
            ipv6_if_index: Some(if_index),
            luid: format!("0x{:016X}", if_index as u64),
            mac: None,
            status,
            adapter_type: "ethernet_csmacd".into(),
            classification: Classification {
                class,
                confidence: "high".into(),
                evidence: vec![Evidence {
                    kind: "test".into(),
                    detail: "fixture".into(),
                }],
            },
            ipv4_addresses: Vec::new(),
            ipv6_addresses: Vec::new(),
            gateways: Vec::new(),
            dns_servers: Vec::new(),
            ipv4_metric: None,
            ipv6_metric: None,
            mtu: None,
            link_speed_bps: None,
            receive_link_speed_bps: None,
            transmit_link_speed_bps: None,
            counters: crate::model::AdapterCounters {
                rx_bytes: None,
                tx_bytes: None,
                rx_unicast_packets: None,
                tx_unicast_packets: None,
            },
            notes: Vec::new(),
        }
    }

    #[test]
    fn default_targets_cover_both_families() {
        let targets = default_targets();
        assert_eq!(targets.len(), 2);
        assert_eq!(targets[0].label(), "1.1.1.1:443");
        assert_eq!(targets[1].label(), "[2606:4700:4700::1111]:443");
    }

    #[test]
    fn parse_target_accepts_literal_ipv4_and_ipv6() {
        let v4 = parse_target(AddressFamily::Ipv4, "127.0.0.1:8443").unwrap();
        assert_eq!(v4.address, "127.0.0.1");
        assert_eq!(v4.port, 8443);

        let v6 = parse_target(AddressFamily::Ipv6, "[::1]:9443").unwrap();
        assert_eq!(v6.address, "::1");
        assert_eq!(v6.port, 9443);
    }

    #[test]
    fn parse_target_rejects_bad_syntax_and_zero_port() {
        assert!(parse_target(AddressFamily::Ipv4, "127.0.0.1").is_err());
        assert!(parse_target(AddressFamily::Ipv4, "[127.0.0.1]:443").is_err());
        assert!(parse_target(AddressFamily::Ipv4, "127.0.0.1:0").is_err());
        assert!(parse_target(AddressFamily::Ipv6, "::1:443").is_err());
        assert!(parse_target(AddressFamily::Ipv6, "[::1]:0").is_err());
        assert!(parse_target(AddressFamily::Ipv6, "[127.0.0.1]:443").is_err());
    }

    #[test]
    fn unicast_option_byte_order_matches_winsock_contract() {
        let value = 0x0102_0304;
        let v4_bytes = ipv4_unicast_if_option(value);
        assert_eq!(u32::from_be_bytes(v4_bytes), value);
        let v6_bytes = ipv6_unicast_if_option(value);
        assert_eq!(u32::from_ne_bytes(v6_bytes), value);
        assert_ne!(v4_bytes, v6_bytes);
    }

    #[test]
    fn select_default_excludes_down_virtual_loopback_and_tunnel() {
        let adapters = vec![
            adapter("WiFi", 10, AdapterClass::Wifi, InterfaceStatus::Up),
            adapter("Ethernet", 12, AdapterClass::Ethernet, InterfaceStatus::Up),
            adapter(
                "Ethernet 3",
                30,
                AdapterClass::UsbTether,
                InterfaceStatus::Up,
            ),
            adapter(
                "vEthernet (WSL)",
                40,
                AdapterClass::Virtual,
                InterfaceStatus::Up,
            ),
            adapter(
                "Loopback Pseudo-Interface 1",
                1,
                AdapterClass::Loopback,
                InterfaceStatus::Up,
            ),
            adapter("MultiLink", 50, AdapterClass::Tunnel, InterfaceStatus::Up),
            adapter("Down WiFi", 11, AdapterClass::Wifi, InterfaceStatus::Down),
        ];
        let selected = select_adapters(&adapters, None).unwrap();
        let indices: Vec<u32> = selected.iter().map(|a| a.if_index).collect();
        assert_eq!(indices, vec![10, 12, 30]);
    }

    #[test]
    fn select_explicit_accepts_alias_index_and_luid_including_loopback() {
        let adapters = vec![
            adapter("WiFi", 10, AdapterClass::Wifi, InterfaceStatus::Up),
            adapter(
                "Loopback Pseudo-Interface 1",
                1,
                AdapterClass::Loopback,
                InterfaceStatus::Up,
            ),
        ];
        assert_eq!(
            select_adapters(&adapters, Some("wifi")).unwrap()[0].if_index,
            10
        );
        assert_eq!(
            select_adapters(&adapters, Some("10")).unwrap()[0].name,
            "WiFi"
        );
        assert_eq!(
            select_adapters(&adapters, Some("0x000000000000000a")).unwrap()[0].name,
            "WiFi"
        );
        assert_eq!(
            select_adapters(&adapters, Some("1")).unwrap()[0]
                .classification
                .class,
            AdapterClass::Loopback
        );
        assert!(select_adapters(&adapters, Some("missing")).is_err());
        assert!(select_adapters(&adapters, Some("  ")).is_err());
    }

    #[test]
    fn target_validation_rejects_family_mismatch_and_bad_port() {
        let wrong_family = ProbeTarget {
            family: AddressFamily::Ipv4,
            address: "::1".into(),
            port: 443,
        };
        assert!(validate_target(&wrong_family).is_err());

        let zero_port = ProbeTarget {
            family: AddressFamily::Ipv4,
            address: "127.0.0.1".into(),
            port: 0,
        };
        assert!(validate_target(&zero_port).is_err());
    }

    #[test]
    fn wsa_errors_include_symbol_and_code() {
        assert_eq!(format_wsa_error(WSAECONNREFUSED), "WSAECONNREFUSED (10061)");
        assert_eq!(format_wsa_error(12345), "WSA error (12345)");
    }

    #[test]
    fn invalid_probe_parameters_return_failed_result() {
        let loopback = adapter(
            "Loopback Pseudo-Interface 1",
            1,
            AdapterClass::Loopback,
            InterfaceStatus::Up,
        );
        let target = ProbeTarget {
            family: AddressFamily::Ipv4,
            address: "127.0.0.1".into(),
            port: 443,
        };
        let result = probe_target(&loopback, &target, 0);
        assert!(!result.success);
        assert!(result.error.is_some());
        assert_eq!(result.socket_option, "IP_UNICAST_IF=1");
    }
}
