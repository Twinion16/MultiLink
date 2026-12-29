//! Inner IPv4 addresses of tunnel clients.

use std::collections::{HashMap, HashSet};
use std::net::Ipv4Addr;

use multilink_proto::PublicKey;

use crate::error::EngineError;

/// Who may use which inner IPv4 address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InnerAddressing {
    /// Every allowlisted client owns one address. Packets from any other
    /// source are dropped, and replies are routed by destination.
    Assigned {
        server: Ipv4Addr,
        clients: HashMap<PublicKey, Ipv4Addr>,
    },
    /// Payloads are opaque: nothing is checked and nothing can be routed.
    /// For tests and measurements only, never in front of a tunnel device.
    Unchecked,
}

impl InnerAddressing {
    /// Addresses for a server at `server` with the given clients.
    pub fn assigned(
        server: Ipv4Addr,
        clients: impl IntoIterator<Item = (PublicKey, Ipv4Addr)>,
    ) -> Self {
        Self::Assigned {
            server,
            clients: clients.into_iter().collect(),
        }
    }

    /// The address owned by a client, if addresses are checked.
    pub(crate) fn client(&self, key: &PublicKey) -> Option<Ipv4Addr> {
        match self {
            Self::Assigned { clients, .. } => clients.get(key).copied(),
            Self::Unchecked => None,
        }
    }

    pub(crate) fn validate(&self, allowed: &[PublicKey]) -> Result<(), EngineError> {
        let Self::Assigned { server, clients } = self else {
            return Ok(());
        };
        let invalid = |reason: String| Err(EngineError::InvalidConfig(reason));
        if allowed.iter().any(|key| !clients.contains_key(key)) {
            return invalid("an allowed client has no inner address".to_owned());
        }
        if clients.keys().any(|key| !allowed.contains(key)) {
            return invalid("an inner address belongs to a client that is not allowed".to_owned());
        }
        let mut used = HashSet::new();
        for address in clients.values().chain([server]) {
            if address.is_unspecified()
                || address.is_loopback()
                || address.is_link_local()
                || address.is_multicast()
                || address.is_broadcast()
            {
                return invalid(format!("inner address {address} is not usable"));
            }
            if !used.insert(address) {
                return invalid(format!("inner address {address} is used twice"));
            }
        }
        Ok(())
    }
}

/// Source and destination of a complete IPv4 packet.
pub(crate) fn ipv4_endpoints(packet: &[u8]) -> Option<(Ipv4Addr, Ipv4Addr)> {
    let header = packet.first_chunk::<20>()?;
    let header_len = usize::from(header[0] & 0x0f) * 4;
    let total_len = usize::from(u16::from_be_bytes([header[2], header[3]]));
    if header[0] >> 4 != 4 || !(20..=total_len).contains(&header_len) || total_len != packet.len() {
        return None;
    }
    let address =
        |at: usize| Ipv4Addr::new(header[at], header[at + 1], header[at + 2], header[at + 3]);
    Some((address(12), address(16)))
}
