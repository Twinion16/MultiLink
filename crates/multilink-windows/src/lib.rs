#[cfg(test)]
mod tests;

use std::{io, net::UdpSocket, sync::Arc, time::Instant};

#[cfg(any(windows, target_os = "linux"))]
mod fake;
#[cfg(any(windows, target_os = "linux"))]
pub use fake::{FakeDevice, FakePeer};
#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

/// A portable, shared signal. The implementation must latch the request
/// and wake its waiter, including requests made just before a wait.
#[derive(Clone)]
pub struct ShutdownHandle(Arc<dyn Fn() -> io::Result<()> + Send + Sync>);

impl ShutdownHandle {
    /// Wrap a thread-safe, repeatable platform signal with owned lifetime.
    pub fn new(signal: impl Fn() -> io::Result<()> + Send + Sync + 'static) -> Self {
        Self(Arc::new(signal))
    }

    /// Wake the owner. It retains sole responsibility for cleanup.
    /// Treat failure to signal as fatal.
    pub fn request_shutdown(&self) -> io::Result<()> {
        (self.0)()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeReason {
    Activity,
    Deadline,
    Shutdown,
}

/// Nonblocking layer 3 I/O with a single owner. Each call transfers a
/// whole packet or none. The caller counts and drops InvalidInput (bad
/// write) and InvalidData (bad read, already discarded), including empty,
/// malformed and oversized packets. WouldBlock means retry later. BrokenPipe
/// means stop using the device. All other errors require stopping forwarding
/// and initiating cleanup. Never log packet contents.
///
/// The client supplies its configured inner IPv4 address, matching the
/// server's assignment (proposed ADR-0047), outside this interface.
pub trait PacketDevice: Send {
    /// Read one outbound packet from the OS, or WouldBlock if empty.
    fn read_packet(&mut self) -> io::Result<Vec<u8>>;
    /// Inject one inbound packet into the OS. On WouldBlock keep it for retry.
    fn write_packet(&mut self, packet: &[u8]) -> io::Result<()>;
    /// Last verified effective inner MTU. Historical only after shutdown.
    /// The journal owner pauses forwarding during changes, verifies readback
    /// before publishing, and on failure verifies rollback or closes the
    /// device. Resume only when the engine agrees. Recheck queued packets
    /// against the new limit on both sides of this boundary.
    fn mtu(&self) -> u16;
    /// Wait for device input, any UDP input/error, the monotonic deadline
    /// (None for indefinite), or sticky shutdown. Shutdown wins, including
    /// immediately after shutdown(). An expired deadline needs no sleep.
    /// Unread packets remain ready even after a partial drain. Poll both
    /// directions fairly on Activity because readiness can be stale.
    /// Check timers after every Activity wake, even if input stays ready.
    /// A busy device or socket can otherwise starve an expired timer.
    /// Include the send retry timer because ring space has no event.
    /// Supply nonblocking sockets with exclusive notification use during
    /// this call. Every wait error is fatal.
    fn wait(&mut self, sockets: &[&UdpSocket], deadline: Option<Instant>)
    -> io::Result<WakeReason>;
    /// The returned signal can interrupt wait from a different thread.
    fn shutdown_handle(&self) -> ShutdownHandle;
    /// Idempotent. End I/O and release resources. Further I/O returns BrokenPipe.
    fn shutdown(&mut self) -> io::Result<()>;
}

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
pub mod plan;
#[cfg(any(test, all(windows, feature = "wintun", target_arch = "x86_64")))]
mod ring;

/// Windows 11 x64 only. No automatic discovery, installation, or loading.
#[cfg(all(windows, target_arch = "x86_64", feature = "wintun", not(test)))]
pub mod wintun;
