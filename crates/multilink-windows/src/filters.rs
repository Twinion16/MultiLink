//! Which traffic is blocked while connected. Plain data, so that tests can
//! check it without Windows. The filters disappear when our process ends.

/// Matches if all conditions match. Each kind of condition is used only once:
/// Microsoft's documentation says that some versions of Windows are satisfied
/// with one of several conditions of the same kind, and others are not.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rule {
    pub ipv6: bool,
    /// Rules that allow something win against rules that block.
    pub allow: bool,
    pub when: &'static [Match],
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Match {
    /// The software loopback interface.
    Loopback,
    OurAdapter,
    Protocol(u8),
    RemotePort(u16),
    RemoteNetwork([u8; 16], u8),
}

const ICMPV6: u8 = 58;
const TCP: u8 = 6;
const UDP: u8 = 17;

const LINK_LOCAL: Match =
    Match::RemoteNetwork([0xfe, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], 10);
const LINK_MULTICAST: Match =
    Match::RemoteNetwork([0xff, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], 16);

/// Block IPv6, which the tunnel does not carry.
const NO_IPV6: [Rule; 6] = [
    Rule {
        ipv6: true,
        allow: false,
        when: &[],
    },
    Rule {
        ipv6: true,
        allow: true,
        when: &[Match::Loopback],
    },
    // Without neighbour discovery and address renewal, the network could
    // still be broken after disconnecting. Neither leaves the local network.
    Rule {
        ipv6: true,
        allow: true,
        when: &[Match::Protocol(ICMPV6), LINK_LOCAL],
    },
    Rule {
        ipv6: true,
        allow: true,
        when: &[Match::Protocol(ICMPV6), LINK_MULTICAST],
    },
    Rule {
        ipv6: true,
        allow: true,
        when: &[Match::Protocol(UDP), Match::RemotePort(547), LINK_LOCAL],
    },
    Rule {
        ipv6: true,
        allow: true,
        when: &[Match::Protocol(UDP), Match::RemotePort(547), LINK_MULTICAST],
    },
];

/// Also block DNS that does not go through the tunnel.
const NO_OUTSIDE_DNS: [Rule; 4] = [
    Rule {
        ipv6: false,
        allow: false,
        when: &[Match::Protocol(UDP), Match::RemotePort(53)],
    },
    Rule {
        ipv6: false,
        allow: false,
        when: &[Match::Protocol(TCP), Match::RemotePort(53)],
    },
    Rule {
        ipv6: false,
        allow: true,
        when: &[Match::Loopback],
    },
    Rule {
        ipv6: false,
        allow: true,
        when: &[Match::OurAdapter],
    },
];

pub(crate) fn rules(dns: bool) -> Vec<Rule> {
    let mut rules = NO_IPV6.to_vec();
    if dns {
        rules.extend(NO_OUTSIDE_DNS);
    }
    rules
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{mem::discriminant, net::IpAddr};

    struct Packet {
        remote: IpAddr,
        protocol: u8,
        port: u16,
        interface: Interface,
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Interface {
        Loopback,
        Ours,
        Phone,
    }
    use Interface::*;

    fn packet(remote: &str, protocol: u8, port: u16, interface: Interface) -> Packet {
        Packet {
            remote: remote.parse().unwrap(),
            protocol,
            port,
            interface,
        }
    }

    fn matches(condition: &Match, packet: &Packet) -> bool {
        match condition {
            Match::Loopback => packet.interface == Loopback,
            Match::OurAdapter => packet.interface == Ours,
            Match::Protocol(protocol) => packet.protocol == *protocol,
            Match::RemotePort(port) => packet.port == *port,
            Match::RemoteNetwork(network, bits) => match packet.remote {
                IpAddr::V6(ip) => {
                    (ip.to_bits() ^ u128::from_be_bytes(*network)) >> (128 - bits) == 0
                }
                IpAddr::V4(_) => false,
            },
        }
    }

    /// Decide like Windows does, as described at [`Rule`].
    fn allowed(dns: bool, packet: &Packet) -> bool {
        let rules = rules(dns);
        let hits: Vec<_> = rules
            .iter()
            .filter(|rule| rule.ipv6 == packet.remote.is_ipv6())
            .filter(|rule| rule.when.iter().all(|one| matches(one, packet)))
            .collect();
        hits.is_empty() || hits.iter().any(|rule| rule.allow)
    }

    #[test]
    fn no_rule_has_two_conditions_of_the_same_kind() {
        for rule in rules(true) {
            for (i, one) in rule.when.iter().enumerate() {
                for other in &rule.when[i + 1..] {
                    assert_ne!(discriminant(one), discriminant(other), "{rule:?}");
                }
            }
        }
    }

    #[test]
    fn ipv6_to_the_internet_is_blocked_on_every_adapter() {
        for dns in [false, true] {
            // An old kind of local address, next to the allowed ones.
            assert!(!allowed(dns, &packet("fec0::1", ICMPV6, 0, Phone)));
            for interface in [Ours, Phone] {
                for (protocol, port) in [(TCP, 443), (UDP, 443), (UDP, 53), (UDP, 547), (ICMPV6, 0)]
                {
                    let packet = packet("2001:db8::1", protocol, port, interface);
                    assert!(!allowed(dns, &packet), "{protocol} {port}");
                }
            }
        }
    }

    #[test]
    fn ipv6_only_keeps_what_the_local_network_needs() {
        for remote in ["fe80::1", "ff02::2", "ff02::1:ff00:1"] {
            assert!(allowed(true, &packet(remote, ICMPV6, 0, Phone)));
        }
        assert!(allowed(true, &packet("ff02::1:2", UDP, 547, Phone)));
        assert!(allowed(true, &packet("fe80::1", UDP, 547, Phone)));
        // Many routers offer DNS at such an address.
        for (protocol, port) in [(UDP, 53), (TCP, 53), (UDP, 5355), (TCP, 547), (TCP, 80)] {
            for dns in [false, true] {
                let packet = packet("fe80::1", protocol, port, Phone);
                assert!(!allowed(dns, &packet), "{protocol} {port}");
            }
        }
        assert!(allowed(true, &packet("::1", TCP, 80, Loopback)));
    }

    #[test]
    fn dns_only_leaves_through_our_adapter() {
        for protocol in [UDP, TCP] {
            for remote in ["192.0.2.53", "198.51.100.1"] {
                assert!(!allowed(true, &packet(remote, protocol, 53, Phone)));
                assert!(allowed(true, &packet(remote, protocol, 53, Ours)));
                assert!(allowed(false, &packet(remote, protocol, 53, Phone)));
            }
            assert!(allowed(true, &packet("127.0.0.1", protocol, 53, Loopback)));
        }
    }

    #[test]
    fn other_ipv4_traffic_is_not_filtered() {
        for (protocol, port) in [(UDP, 51820), (TCP, 443), (1, 53), (UDP, 67)] {
            assert!(allowed(true, &packet("203.0.113.1", protocol, port, Phone)));
        }
    }
}
