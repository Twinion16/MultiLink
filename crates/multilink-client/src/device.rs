//! What the client needs from the tunnel adapter besides moving packets.

use std::io;

use multilink_engine::WaitableDevice;
use multilink_windows::FakeDevice;
use multilink_windows::apply::System;
use multilink_windows::connection::{Device, Tunnel};

/// A tunnel device whose MTU can change while the client runs.
pub trait TunnelDevice: WaitableDevice {
    /// Stop moving packets, change the MTU of the adapter, read it back and
    /// move packets again.
    ///
    /// After an error the old MTU is in force and the device stays paused:
    /// reading and writing return `WouldBlock` until a later call succeeds. If
    /// even the old MTU could not be restored, the device is shut down.
    fn set_mtu(&mut self, mtu: u16) -> io::Result<()>;
}

impl TunnelDevice for FakeDevice {
    fn set_mtu(&mut self, mtu: u16) -> io::Result<()> {
        self.change_mtu(mtu, true, true)
    }
}

/// Changes the MTU of the adapter as a part of the connection, so that the end
/// of the connection undoes it.
impl<S: System, D: Device> TunnelDevice for Tunnel<S, D> {
    fn set_mtu(&mut self, mtu: u16) -> io::Result<()> {
        self.change_mtu(mtu)
    }
}
