//! The virtual network device of the client (Wintun) and the server (TUN).

use std::io;

/// A layer 3 network device. No method waits.
///
/// Rules on every system:
///
/// * Packets are read and written whole, never truncated.
/// * `WouldBlock` is normal and never ends the tunnel.
/// * `InvalidInput` loses only that packet. The caller counts it.
/// * `BrokenPipe` means the device is gone. The caller ends the tunnel cleanly.
/// * One wait covers the device, UDP, the next timer and the shutdown. How to
///   wait for a packet depends on the system (a file descriptor on Linux, an
///   event on Windows), so it is not part of this trait.
/// * `mtu` is the value that is in effect.
pub trait PacketDevice: Send {
    /// Read one complete outbound IP packet from the operating system.
    /// Returns `WouldBlock` when no packet is ready.
    fn read_packet(&mut self) -> io::Result<Vec<u8>>;

    /// Deliver one complete inbound IP packet to the operating system.
    /// Returns `WouldBlock` when the send queue is full.
    fn write_packet(&mut self, packet: &[u8]) -> io::Result<()>;

    /// Current inner MTU in bytes.
    fn mtu(&self) -> u16;

    /// Stop packet I/O and release device resources. Safe to repeat.
    /// Afterwards reading and writing return `BrokenPipe`.
    fn shutdown(&mut self) -> io::Result<()>;
}
