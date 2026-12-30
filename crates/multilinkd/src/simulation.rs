//! `multilinkd simulate`: the whole service with a real client, but with an
//! adapter in memory. Reads the network settings of Windows and changes none.

use std::fs;
use std::io;
use std::net::{Ipv4Addr, UdpSocket};
use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result};
use multilink_client::config::{PathSettings, Settings};
use multilink_core::discovery::{adapter_addresses, discover_routes};
use multilink_engine::{PacketDevice, ShutdownHandle, WaitableDevice, WakeReason};
use multilink_windows::apply::{Failure, FakeSystem, Session};
use multilink_windows::connection::{Adapter, Device};
use multilink_windows::plan::{Interface, Key, Snapshot, Value};
use multilink_windows::{FakeDevice, FakePeer};

use crate::networks;
use crate::runner::{FUTURE_ADAPTER, Machine, Network, new_adapter};

pub struct Simulation {
    /// The configuration file, with the key files next to it.
    pub config: PathBuf,
}

impl Machine for Simulation {
    type System = FakeSystem;
    type Adapter = MemoryAdapter;

    fn is_simulated(&self) -> bool {
        true
    }

    fn settings(&self) -> Result<(String, Settings)> {
        let text = fs::read_to_string(&self.config).context("cannot read the configuration")?;
        Ok((text, Settings::load(&self.config)?))
    }

    fn networks(&self, paths: &[PathSettings]) -> Result<Vec<Option<Network>>> {
        networks::current(paths)
    }

    /// The routes are enough to find other VPNs.
    fn before(&self) -> io::Result<Snapshot> {
        routes().map_err(io::Error::other)
    }

    /// A copy of the routes of this computer, without a journal.
    fn open(&self) -> Result<Session<FakeSystem>, Failure> {
        let mut state = routes().map_err(|_| Failure::RecoveryRequired)?;
        state.extend(new_adapter(FUTURE_ADAPTER));
        Ok(Session::new(FakeSystem::new(state)))
    }

    fn create(&self, _: &mut dyn FnMut(&str)) -> io::Result<MemoryAdapter> {
        Ok(MemoryAdapter)
    }

    fn snapshot(&self, system: &FakeSystem) -> io::Result<Snapshot> {
        Ok(system.snapshot().clone())
    }
}

fn routes() -> Result<Snapshot> {
    let adapters = adapter_addresses()?;
    let mut state = Snapshot::new();
    for route in discover_routes()? {
        let adapter = adapters
            .iter()
            .find(|adapter| adapter.if_index == route.interface_index);
        let (Some(adapter), Some((to, bits))) = (adapter, route.destination_prefix.split_once('/'))
        else {
            continue;
        };
        let (Ok(to), Ok(gateway)) = (to.parse::<Ipv4Addr>(), route.next_hop.parse()) else {
            // IPv6
            continue;
        };
        let interface = networks::number(&adapter.luid)?;
        let key = Key::Route(interface, to, bits.parse()?, gateway);
        state.insert(key, Value::Metric(route.route_metric.unwrap_or_default()));
    }
    Ok(state)
}

pub struct MemoryAdapter;

impl Adapter for MemoryAdapter {
    type Device = MemoryDevice;

    fn interface(&self) -> Interface {
        FUTURE_ADAPTER
    }

    fn start(self, mtu: u16) -> Result<MemoryDevice, (Self, io::Error)> {
        match FakeDevice::new(mtu) {
            Ok((device, peer)) => Ok(MemoryDevice { device, peer }),
            Err(error) => Err((self, error)),
        }
    }

    fn close(self) -> io::Result<()> {
        Ok(())
    }
}

/// Nobody sends anything through it, and what arrives is thrown away.
pub struct MemoryDevice {
    device: FakeDevice,
    peer: FakePeer,
}

impl PacketDevice for MemoryDevice {
    fn read_packet(&mut self) -> io::Result<Vec<u8>> {
        self.device.read_packet()
    }

    fn write_packet(&mut self, packet: &[u8]) -> io::Result<()> {
        self.device.write_packet(packet)?;
        self.peer.take_written();
        Ok(())
    }

    fn mtu(&self) -> u16 {
        self.device.mtu()
    }

    fn shutdown(&mut self) -> io::Result<()> {
        self.device.shutdown()
    }
}

impl WaitableDevice for MemoryDevice {
    fn wait(
        &mut self,
        sockets: &[&UdpSocket],
        deadline: Option<Instant>,
    ) -> io::Result<WakeReason> {
        self.device.wait(sockets, deadline)
    }

    fn shutdown_handle(&self) -> ShutdownHandle {
        self.device.shutdown_handle()
    }
}

impl Device for MemoryDevice {
    fn pause(&mut self) -> io::Result<()> {
        Device::pause(&mut self.device)
    }

    fn resume(&mut self, mtu: u16) -> io::Result<()> {
        self.device.resume(mtu)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_simulation_starts_from_the_real_routes() {
        let simulation = Simulation {
            config: PathBuf::from("missing"),
        };
        let before = simulation.before().unwrap();
        // Windows always has routes for its loopback adapter.
        let loopback = |key: &Key| matches!(key, Key::Route(_, to, _, _) if to.is_loopback());
        assert!(before.keys().any(loopback));
        let session = simulation.open().unwrap();
        assert_eq!(session.pending(), 0);
        assert_eq!(session.system().snapshot().len(), before.len() + 2);
        simulation.settings().unwrap_err();
    }

    #[test]
    fn arriving_packets_never_fill_the_adapter() {
        let mut packet = [0u8; 20];
        packet[0] = 0x45;
        packet[3] = 20;
        let Ok(mut device) = MemoryAdapter.start(1_400) else {
            panic!();
        };
        for _ in 0..3 {
            device.write_packet(&packet).unwrap();
        }
    }
}
