#[cfg(test)]
mod tests;

use std::{io, net::UdpSocket, sync::Arc, time::Instant};

pub use multilink_engine::{PacketDevice, ShutdownHandle, WaitableDevice, WakeReason};

#[cfg(any(windows, target_os = "linux"))]
mod fake;
#[cfg(any(windows, target_os = "linux"))]
pub use fake::{FakeDevice, FakePeer};
#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

// Validate IPv4 framing only. Higher-layer checks belong to the IP stack.
fn check_packet(bytes: &[u8], mtu: u16, kind: io::ErrorKind) -> io::Result<()> {
    if bytes.len() < 20 || bytes.len() > usize::from(mtu) {
        return Err(kind.into());
    }
    let header = usize::from(bytes[0] & 15) * 4;
    let total = usize::from(u16::from_be_bytes([bytes[2], bytes[3]]));
    if bytes[0] >> 4 != 4 || !(20..=bytes.len()).contains(&header) || total != bytes.len() {
        return Err(kind.into());
    }
    Ok(())
}

fn timeout_ms(deadline: Option<Instant>) -> Option<u32> {
    deadline.map(|t| {
        let ns = t.saturating_duration_since(Instant::now()).as_nanos();
        ns.div_ceil(1_000_000).min(i32::MAX as u128) as u32
    })
}

#[derive(Clone, Copy)]
enum Link {
    Active(u16),
    Paused(u16),
    Closed(u16),
}

impl Link {
    fn mtu(self) -> u16 {
        match self {
            Self::Active(n) | Self::Paused(n) | Self::Closed(n) => n,
        }
    }

    fn ready(self) -> io::Result<u16> {
        match self {
            Self::Active(n) => Ok(n),
            Self::Paused(_) => Err(io::ErrorKind::WouldBlock.into()),
            Self::Closed(_) => Err(io::ErrorKind::BrokenPipe.into()),
        }
    }
}

pub mod apply;
#[cfg(any(windows, target_os = "linux"))]
pub mod connection;
#[cfg(any(test, all(windows, target_arch = "x86_64", feature = "network-writer")))]
mod filters;
mod folder;
pub use folder::PrivateFolder;
#[cfg(any(test, all(windows, feature = "wintun", target_arch = "x86_64")))]
mod guard;
/// Windows 11 x64 only. Reads the network settings. Can change them only with
/// the feature `network-writer`.
#[cfg(all(windows, target_arch = "x86_64", any(test, feature = "wintun")))]
pub mod native;
pub mod plan;
#[cfg(any(test, all(windows, feature = "wintun", target_arch = "x86_64")))]
mod ring;
#[cfg(all(windows, target_arch = "x86_64", any(test, feature = "wintun")))]
mod system;

/// Windows 11 x64 only. No automatic discovery, installation, or loading.
#[cfg(all(windows, target_arch = "x86_64", feature = "wintun", not(test)))]
pub mod wintun;
