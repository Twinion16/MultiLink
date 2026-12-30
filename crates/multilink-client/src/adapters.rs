//! Finds the configured networks among the adapters of Windows. Read only.

use std::io;

use multilink_core::discovery::{AdapterAddress, adapter_addresses};
use multilink_core::selector_matches;

use crate::config::PathSettings;
use crate::networks::{Link, Networks};

/// The adapters that the configuration names, one per path.
pub struct Adapters {
    selectors: Vec<String>,
}

impl Adapters {
    pub fn new(paths: &[PathSettings]) -> Self {
        Self {
            selectors: paths.iter().map(|path| path.adapter.clone()).collect(),
        }
    }
}

impl Networks for Adapters {
    fn links(&mut self) -> io::Result<Vec<Option<Link>>> {
        let adapters = adapter_addresses().map_err(io::Error::other)?;
        let links = self.selectors.iter().map(|name| find(name, &adapters));
        Ok(links.collect())
    }
}

/// The usable IPv4 address of an adapter. Windows assigns a link-local
/// address when the network gave none, and that one leads nowhere.
fn find(selector: &str, adapters: &[AdapterAddress]) -> Option<Link> {
    let adapter = adapters.iter().find(|adapter| {
        selector_matches(selector, &adapter.name, adapter.if_index, &adapter.luid)
    })?;
    let mut addresses = adapter.ipv4.iter();
    let address = *addresses.find(|address| !address.is_link_local())?;
    adapter.up.then_some(Link {
        if_index: adapter.if_index,
        address,
        mtu: adapter.mtu,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn adapter(name: &str, if_index: u32, ipv4: &[[u8; 4]]) -> AdapterAddress {
        AdapterAddress {
            name: name.to_owned(),
            luid: format!("0x{if_index:016X}"),
            if_index,
            up: true,
            mtu: 1_500,
            ipv4: ipv4.iter().map(|&octets| octets.into()).collect(),
        }
    }

    #[test]
    fn an_adapter_is_found_by_name_or_luid() {
        // Two phones often use the same address range.
        let adapters = [
            adapter("Ethernet 3", 11, &[[192, 168, 42, 20]]),
            adapter("Ethernet 4", 12, &[[169, 254, 1, 1], [192, 168, 42, 20]]),
        ];
        assert_eq!(find("ethernet 3", &adapters).unwrap().if_index, 11);
        let second = find("0x000000000000000C", &adapters).unwrap();
        assert_eq!(second.if_index, 12);
        assert_eq!(second.address, Ipv4Addr::new(192, 168, 42, 20));
        assert_eq!(find("Ethernet 5", &adapters), None);
    }

    #[test]
    fn an_adapter_without_a_connection_is_missing() {
        let mut down = adapter("A", 1, &[[10, 0, 0, 1]]);
        down.up = false;
        let no_dhcp = adapter("B", 2, &[[169, 254, 1, 1]]);
        let adapters = [down, no_dhcp, adapter("C", 3, &[])];
        for name in ["A", "B", "C"] {
            assert_eq!(find(name, &adapters), None, "{name}");
        }
    }

    #[test]
    fn windows_lists_its_loopback_adapter() {
        let adapters = adapter_addresses().unwrap();
        let loopback = adapters.iter().find(|adapter| adapter.if_index == 1);
        let link = find("1", &adapters).unwrap();
        assert_eq!(link.address, Ipv4Addr::LOCALHOST);
        assert_eq!(link.if_index, loopback.unwrap().if_index);
    }
}
