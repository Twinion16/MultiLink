//! What Windows is told when something changes. This only fills structures.
#[cfg(test)]
mod tests;

use crate::{
    apply::network::Route,
    filters::{Match, Rule},
    plan::Interface,
    system::wide,
};
use std::{net::Ipv4Addr, ptr::null_mut};
use windows_sys::{
    Win32::{
        NetworkManagement::{IpHelper::*, Ndis::NET_LUID_LH, WindowsFilteringPlatform::*},
        Networking::WinSock::{AF_INET, IpDadStatePreferred, SOCKADDR_INET},
    },
    core::{GUID, w},
};

/// Our own group of filters. The rules of a firewall are in other groups, and
/// a block in any group wins.
pub const SUBLAYER: GUID = GUID::from_u128(0x4972a5bb_4f12_4f3e_b3af_50a9a838b26f);

pub fn name() -> FWPM_DISPLAY_DATA0 {
    FWPM_DISPLAY_DATA0 {
        name: w!("MultiLink").cast_mut(),
        ..Default::default()
    }
}

fn socket_address(ip: Ipv4Addr) -> SOCKADDR_INET {
    let mut address = SOCKADDR_INET::default();
    address.Ipv4.sin_family = AF_INET;
    address.Ipv4.sin_addr.S_un.S_addr = u32::from(ip).to_be();
    address
}

pub fn address_row(interface: Interface, ip: Ipv4Addr, prefix: u8) -> MIB_UNICASTIPADDRESS_ROW {
    let mut row = MIB_UNICASTIPADDRESS_ROW::default();
    // SAFETY: a writable row. The call only fills it with default values.
    unsafe { InitializeUnicastIpAddressEntry(&mut row) };
    row.InterfaceLuid = NET_LUID_LH { Value: interface };
    row.Address = socket_address(ip);
    row.OnLinkPrefixLength = prefix;
    // Usable at once. The server gives each address to one client only.
    row.DadState = IpDadStatePreferred;
    row
}

pub fn route_row(route: Route, metric: u32) -> MIB_IPFORWARD_ROW2 {
    let mut row = MIB_IPFORWARD_ROW2::default();
    // SAFETY: a writable row. The call only fills it with default values.
    unsafe { InitializeIpForwardEntry(&mut row) };
    row.InterfaceLuid = NET_LUID_LH {
        Value: route.interface,
    };
    row.DestinationPrefix = IP_ADDRESS_PREFIX {
        Prefix: socket_address(route.destination),
        PrefixLength: route.prefix,
    };
    row.NextHop = socket_address(route.gateway);
    row.Metric = metric;
    row
}

/// An empty list means that the network assigns the servers.
pub fn dns_list(servers: &[Ipv4Addr]) -> Vec<u16> {
    let servers: Vec<_> = servers.iter().map(Ipv4Addr::to_string).collect();
    wide(&servers.join(","))
}

/// `adapter` and `network` must stay valid as long as the conditions are used.
/// A rule has at most one network.
pub fn conditions(
    rule: &Rule,
    adapter: *mut u64,
    network: *mut FWP_V6_ADDR_AND_MASK,
) -> Vec<FWPM_FILTER_CONDITION0> {
    use FWP_CONDITION_VALUE0_0 as Is;
    let one = |condition: &Match| {
        let (field, matching, kind, value) = match *condition {
            Match::Loopback => (
                FWPM_CONDITION_FLAGS,
                FWP_MATCH_FLAGS_ALL_SET,
                FWP_UINT32,
                Is {
                    uint32: FWP_CONDITION_FLAG_IS_LOOPBACK,
                },
            ),
            Match::OurAdapter => (
                FWPM_CONDITION_IP_LOCAL_INTERFACE,
                FWP_MATCH_EQUAL,
                FWP_UINT64,
                Is { uint64: adapter },
            ),
            Match::Protocol(uint8) => (
                FWPM_CONDITION_IP_PROTOCOL,
                FWP_MATCH_EQUAL,
                FWP_UINT8,
                Is { uint8 },
            ),
            Match::RemotePort(uint16) => (
                FWPM_CONDITION_IP_REMOTE_PORT,
                FWP_MATCH_EQUAL,
                FWP_UINT16,
                Is { uint16 },
            ),
            Match::RemoteNetwork(addr, prefix) => {
                // SAFETY: the callers pass a variable that outlives this call.
                unsafe {
                    network.write(FWP_V6_ADDR_AND_MASK {
                        addr,
                        prefixLength: prefix,
                    });
                }
                (
                    FWPM_CONDITION_IP_REMOTE_ADDRESS,
                    FWP_MATCH_EQUAL,
                    FWP_V6_ADDR_MASK,
                    Is {
                        v6AddrMask: network,
                    },
                )
            }
        };
        FWPM_FILTER_CONDITION0 {
            fieldKey: field,
            matchType: matching,
            conditionValue: FWP_CONDITION_VALUE0 {
                r#type: kind,
                Anonymous: value,
            },
        }
    };
    rule.when.iter().map(one).collect()
}

/// Points to the conditions, if there are any.
pub fn filter(rule: &Rule, conditions: &mut [FWPM_FILTER_CONDITION0]) -> FWPM_FILTER0 {
    let (action, weight) = match rule.allow {
        true => (FWP_ACTION_PERMIT, 15),
        false => (FWP_ACTION_BLOCK, 0),
    };
    FWPM_FILTER0 {
        displayData: name(),
        layerKey: match rule.ipv6 {
            true => FWPM_LAYER_ALE_AUTH_CONNECT_V6,
            false => FWPM_LAYER_ALE_AUTH_CONNECT_V4,
        },
        subLayerKey: SUBLAYER,
        weight: FWP_VALUE0 {
            r#type: FWP_UINT8,
            Anonymous: FWP_VALUE0_0 { uint8: weight },
        },
        numFilterConditions: conditions.len() as u32,
        filterCondition: match conditions {
            [] => null_mut(),
            _ => conditions.as_mut_ptr(),
        },
        action: FWPM_ACTION0 {
            r#type: action,
            ..Default::default()
        },
        ..Default::default()
    }
}
