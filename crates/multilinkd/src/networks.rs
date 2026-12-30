//! Finds the configured networks and their gateways in Windows. Read only.

use std::net::Ipv4Addr;

use anyhow::{Context, Result};
use multilink_client::adapters::find;
use multilink_client::config::PathSettings;
use multilink_core::discovery::{AdapterAddress, adapter_addresses, discover_routes};
use multilink_core::model::RouteInfo;
use multilink_windows::plan::{Interface, Path};

use crate::runner::Network;

/// One entry per path, in this order.
pub fn current(paths: &[PathSettings]) -> Result<Vec<Option<Network>>> {
    resolve(paths, &adapter_addresses()?, &discover_routes()?)
}

fn resolve(
    paths: &[PathSettings],
    adapters: &[AdapterAddress],
    routes: &[RouteInfo],
) -> Result<Vec<Option<Network>>> {
    let network = |path: &PathSettings| {
        let Some((adapter, link)) = find(&path.adapter, adapters) else {
            return Ok(None);
        };
        let interface = number(&adapter.luid)?;
        let path = gateway(link.if_index, routes)?.map(|gateway| Path { interface, gateway });
        Ok(Some(Network {
            interface,
            link,
            path,
        }))
    };
    paths.iter().map(network).collect()
}

/// The number that identifies an adapter as long as Windows knows it.
pub(crate) fn number(luid: &str) -> Result<Interface> {
    let digits = luid.trim_start_matches("0x");
    u64::from_str_radix(digits, 16).context("an adapter has an unknown kind of number")
}

/// The next hop of the best default route of this adapter. Unspecified if the
/// adapter needs none.
fn gateway(if_index: u32, routes: &[RouteInfo]) -> Result<Option<Ipv4Addr>> {
    let best = routes
        .iter()
        .filter(|route| {
            route.interface_index == if_index && route.destination_prefix == "0.0.0.0/0"
        })
        .min_by_key(|route| route.route_metric.unwrap_or(u32::MAX));
    best.map(|route| route.next_hop.parse().context("a gateway is no address"))
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapter(name: &str, if_index: u32) -> AdapterAddress {
        AdapterAddress {
            name: name.to_owned(),
            luid: format!("0x{:016X}", u64::from(if_index) << 32),
            if_index,
            up: true,
            mtu: 1_500,
            ipv4: vec![[192, 168, 42, 20].into()],
        }
    }

    fn route(if_index: u32, to: &str, next_hop: &str, metric: u32) -> RouteInfo {
        RouteInfo {
            address_family: "ipv4".to_owned(),
            destination_prefix: to.to_owned(),
            next_hop: next_hop.to_owned(),
            interface_index: if_index,
            interface_alias: None,
            route_metric: Some(metric),
            interface_metric: None,
            protocol: None,
        }
    }

    fn paths(names: &[&str]) -> Vec<PathSettings> {
        let path = |name: &&str| PathSettings {
            name: (*name).to_owned(),
            adapter: (*name).to_owned(),
            backup: false,
            max_upload_bps: 1,
        };
        names.iter().map(path).collect()
    }

    #[test]
    fn every_network_gets_its_own_gateway() {
        let adapters = [adapter("A", 11), adapter("B", 12), adapter("C", 13)];
        let routes = [
            route(12, "0.0.0.0/0", "192.168.42.2", 50),
            // Two phones often have the same gateway.
            route(11, "0.0.0.0/0", "192.168.42.1", 5),
            route(12, "0.0.0.0/0", "192.168.42.1", 1),
            route(13, "10.0.0.0/8", "192.168.42.9", 1),
            route(13, "::/0", "fe80::1", 1),
        ];
        let found = resolve(&paths(&["B", "missing", "A", "C"]), &adapters, &routes).unwrap();
        let path = |interface: u64, last| {
            Some(Path {
                interface: interface << 32,
                gateway: [192, 168, 42, last].into(),
            })
        };
        assert_eq!(found[0].unwrap().path, path(12, 1));
        assert_eq!(found[0].unwrap().link.if_index, 12);
        assert_eq!(found[0].unwrap().interface, 12 << 32);
        assert_eq!(found[1], None);
        assert_eq!(found[2].unwrap().path, path(11, 1));
        // Connected, but it does not lead to the Internet.
        assert_eq!(found[3].unwrap().path, None);
    }

    #[test]
    fn a_modem_without_a_gateway_is_a_way_too() {
        let routes = [route(11, "0.0.0.0/0", "0.0.0.0", 1)];
        let found = resolve(&paths(&["A"]), &[adapter("A", 11)], &routes).unwrap();
        let gateway = found[0].unwrap().path.unwrap().gateway;
        assert!(gateway.is_unspecified());
    }

    #[test]
    fn this_computer_can_be_read() {
        assert_eq!(current(&paths(&["no such adapter"])).unwrap(), [None]);
    }
}
