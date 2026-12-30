//! The networks that carry the encrypted tunnel, such as two phones.

use std::io;
use std::net::Ipv4Addr;

use multilink_proto::MIN_INNER_MTU;

/// Largest difference between an inner packet and its packet on the link:
/// 20 bytes IPv4, 8 bytes UDP and 50 bytes MultiLink (`docs/PROTOCOL.md`).
const OVERHEAD: u32 = 78;

/// How one network can be used at the moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Link {
    pub if_index: u32,
    /// Two phones can give out the same address. The index tells them apart.
    pub address: Ipv4Addr,
    pub mtu: u32,
}

impl Link {
    /// Largest inner packet for this link, or `None` if it is too small.
    pub(crate) fn inner_mtu(&self, tunnel_mtu: u16) -> Option<u16> {
        let fits = self.mtu.saturating_sub(OVERHEAD);
        let mtu = u16::try_from(fits).map_or(tunnel_mtu, |fits| fits.min(tunnel_mtu));
        (mtu >= MIN_INNER_MTU).then_some(mtu)
    }
}

/// Finds the configured networks. Read only.
pub trait Networks: Send {
    /// One entry per configured path, in the order of the configuration.
    /// `None` means that the network is missing or has no address.
    fn links(&mut self) -> io::Result<Vec<Option<Link>>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_inner_mtu_leaves_room_for_the_tunnel() {
        let link = |mtu| Link {
            if_index: 1,
            address: Ipv4Addr::LOCALHOST,
            mtu,
        };
        assert_eq!(link(1_500).inner_mtu(1_400), Some(1_400));
        assert_eq!(link(1_428).inner_mtu(1_400), Some(1_350));
        assert_eq!(link(u32::MAX).inner_mtu(1_400), Some(1_400));
        assert_eq!(link(653).inner_mtu(1_400), None);
        assert_eq!(link(0).inner_mtu(1_400), None);
    }
}
