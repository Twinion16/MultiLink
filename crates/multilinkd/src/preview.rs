//! Describes the planned network changes for the person who confirms them.

use multilink_client::config::Settings;
use multilink_windows::plan::{Key, Path, Plan, Value};

/// One line per change, in the order in which they are made. `networks` are
/// the names of the networks and the paths they stand for.
pub fn changes(plan: &Plan, networks: &[(String, Path)]) -> Vec<String> {
    let mut lines = vec!["add a virtual network adapter named MultiLink".to_owned()];
    for change in plan.steps() {
        let line = match (change.key, &change.after) {
            (Key::Address(_, address), Some(Value::Prefix(bits))) => {
                format!("give this adapter the address {address}/{bits}")
            }
            (Key::Mtu(_), Some(Value::Mtu(mtu))) => {
                format!("limit packets on this adapter to {mtu} bytes")
            }
            (Key::Dns(_), Some(Value::Servers(servers))) => {
                let servers: Vec<String> = servers.iter().map(ToString::to_string).collect();
                format!("use the DNS server {} on this adapter", servers.join(", "))
            }
            (Key::BlockIpv6(_), Some(Value::BlockOutboundIpv6AndDns)) => {
                "block IPv6, and DNS that does not use this adapter".to_owned()
            }
            (Key::BlockIpv6(_), _) => "block IPv6".to_owned(),
            (Key::Route(_, _, 1, _), _) => {
                "send all other IPv4 traffic through this adapter".to_owned()
            }
            (Key::Route(interface, server, 32, gateway), _) => {
                let used = Path { interface, gateway };
                let name = networks.iter().find(|(_, path)| *path == used);
                let name = name.map_or("another network", |(name, _)| name.as_str());
                format!("reach the server {server} directly through \"{name}\"")
            }
            // Nothing else is planned. Show it as it is if it ever is.
            _ => change.to_string(),
        };
        // Two halves of the Internet make one line.
        if lines.last() != Some(&line) {
            lines.push(line);
        }
    }
    lines
}

pub fn warnings(settings: &Settings, found: usize) -> Vec<String> {
    let mut lines = vec![
        "Everything is undone when you disconnect.".to_owned(),
        "IPv6 does not work while MultiLink is connected.".to_owned(),
        "Without a connection to the server, there is no Internet until you disconnect.".to_owned(),
    ];
    let missing = settings.paths.len() - found;
    if missing > 0 {
        lines.push(format!(
            "{missing} of {} configured networks are not connected now.",
            settings.paths.len()
        ));
    }
    lines
}
