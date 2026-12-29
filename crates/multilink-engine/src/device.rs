//! The virtual network device of the client (Wintun) and the server (TUN).

use std::io;
use std::net::UdpSocket;
use std::sync::Arc;
use std::time::Instant;

/// A layer 3 network device with one owner. No method waits.
///
/// Rules on every system:
///
/// * Packets are read and written whole, never truncated.
/// * `WouldBlock` is normal and never ends the tunnel.
/// * `InvalidInput` from a write and `InvalidData` from a read lose only that
///   packet. The caller counts it. A device that does not check packets never
///   returns `InvalidData`.
/// * `BrokenPipe` means the device is gone. The caller ends the tunnel cleanly.
/// * Any other read error ends the tunnel.
/// * `mtu` is the last value that was verified. After `shutdown` it is history.
///   Whoever changes it pauses forwarding, reads the new value back before
///   publishing it, and checks queued packets against the new limit.
/// * Packet contents are never logged.
///
/// What the caller does when a write returns `WouldBlock` or an unknown error
/// differs between the server and the client; see ADR-0051.
///
/// One wait covers the device, UDP, the next timer and the shutdown. The Linux
/// server waits for its file descriptor itself; the Windows client uses
/// [`WaitableDevice`].
pub trait PacketDevice: Send {
    /// Read one complete outbound IP packet from the operating system.
    /// Returns `WouldBlock` when no packet is ready.
    fn read_packet(&mut self) -> io::Result<Vec<u8>>;

    /// Deliver one complete inbound IP packet to the operating system.
    /// Returns `WouldBlock` when the send queue is full; nothing was sent.
    fn write_packet(&mut self, packet: &[u8]) -> io::Result<()>;

    /// Current inner MTU in bytes.
    fn mtu(&self) -> u16;

    /// Stop packet I/O and release device resources. Safe to repeat.
    /// Afterwards reading and writing return `BrokenPipe`.
    fn shutdown(&mut self) -> io::Result<()>;
}

/// Why [`WaitableDevice::wait`] returned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeReason {
    /// The device or a socket may have input.
    Activity,
    Deadline,
    Shutdown,
}

/// Asks the owner of a device to stop, from any thread.
#[derive(Clone)]
pub struct ShutdownHandle(Arc<dyn Fn() -> io::Result<()> + Send + Sync>);

impl ShutdownHandle {
    /// Wrap a signal that can be repeated. It must stay set, so that a request
    /// made just before a wait still ends that wait.
    pub fn new(signal: impl Fn() -> io::Result<()> + Send + Sync + 'static) -> Self {
        Self(Arc::new(signal))
    }

    /// Wake the owner, which alone does the cleanup. A failure is fatal.
    pub fn request_shutdown(&self) -> io::Result<()> {
        (self.0)()
    }
}

/// A device that can wait for itself and the UDP sockets together.
pub trait WaitableDevice: PacketDevice {
    /// Wait for device input, input or an error on a socket, the deadline
    /// (`None` waits forever), or a shutdown. Every error is fatal.
    ///
    /// * A shutdown wins over everything else, also after `shutdown`.
    /// * Unread packets and datagrams count as activity again.
    /// * Activity can be stale, so read both sides without blocking.
    /// * Check the timers after activity too: a busy socket could otherwise
    ///   hold up an expired timer.
    /// * Nothing signals room in the send queue. Include the time of the next
    ///   write attempt in the deadline.
    /// * The sockets must be nonblocking and in no other wait.
    fn wait(&mut self, sockets: &[&UdpSocket], deadline: Option<Instant>)
    -> io::Result<WakeReason>;

    /// A handle that ends `wait` from another thread.
    fn shutdown_handle(&self) -> ShutdownHandle;
}
