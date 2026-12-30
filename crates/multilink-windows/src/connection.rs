//! One connection: sets up the network for an adapter, moves its packets and
//! undoes everything at the end, also after an error or a panic.
#[cfg(test)]
mod tests;

use crate::{
    FakeDevice, PacketDevice, ShutdownHandle, WaitableDevice, WakeReason,
    apply::{Failure, Session, System},
    plan::{Config, Interface, Key, Plan, PlanError, Snapshot, Value},
};
use std::{
    fmt, io,
    net::UdpSocket,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Instant,
};

/// The changes of a connection. Its tunnel changes the packet size and the
/// network check adds routes.
pub type Shared<S> = Arc<Mutex<Session<S>>>;

/// A panic elsewhere must not keep us from cleaning up.
pub fn lock<S>(session: &Shared<S>) -> MutexGuard<'_, Session<S>> {
    session.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An adapter that exists, but moves no packets yet.
pub trait Adapter: Sized {
    type Device: Device;

    fn interface(&self) -> Interface;

    /// Begin to move packets. A failure returns the adapter unchanged.
    fn start(self, mtu: u16) -> Result<Self::Device, (Self, io::Error)>;

    fn close(self) -> io::Result<()>;
}

/// A device whose adapter can change its packet size.
pub trait Device: WaitableDevice {
    /// Stop moving packets. Does nothing if they are stopped already.
    fn pause(&mut self) -> io::Result<()>;

    /// Go on with the packet size that the adapter has now.
    fn resume(&mut self, mtu: u16) -> io::Result<()>;
}

impl Device for FakeDevice {
    fn pause(&mut self) -> io::Result<()> {
        FakeDevice::pause(self).map_err(|_| io::ErrorKind::BrokenPipe.into())
    }

    fn resume(&mut self, mtu: u16) -> io::Result<()> {
        self.change_mtu(mtu, true, true)
    }
}

#[cfg(all(windows, target_arch = "x86_64", feature = "wintun", not(test)))]
mod real {
    use super::*;
    use crate::wintun::{Prepared, WintunDevice};

    impl Adapter for Prepared {
        type Device = WintunDevice;

        fn interface(&self) -> Interface {
            Prepared::interface(self)
        }

        fn start(self, mtu: u16) -> Result<WintunDevice, (Self, io::Error)> {
            Prepared::start(self, mtu)
        }

        fn close(self) -> io::Result<()> {
            Prepared::close(self)
        }
    }

    impl Device for WintunDevice {
        fn pause(&mut self) -> io::Result<()> {
            match WintunDevice::pause(self) {
                // It is paused already.
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(()),
                other => other,
            }
        }

        fn resume(&mut self, mtu: u16) -> io::Result<()> {
            self.resume_verified(mtu)
        }
    }
}

#[derive(Debug)]
pub enum Cause {
    Plan(PlanError),
    Settings(Failure),
    Device(io::Error),
}

/// Why there is no connection.
#[derive(Debug)]
pub struct Unconnected {
    pub cause: Cause,
    /// Everything is as it was before. Otherwise the journal still has the
    /// changes that remain.
    pub is_clean: bool,
}

impl fmt::Display for Cause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Plan(PlanError::CompetingCapture(_)) => f.write_str(
                "another VPN is connected that sends all traffic through itself. \
                 Disconnect it and try again",
            ),
            Self::Plan(PlanError::Conflict(_)) => f.write_str(
                "a network setting that MultiLink needs has another value already, \
                 for example a route to the server",
            ),
            Self::Plan(error) => write!(f, "the network cannot be set up: {error:?}"),
            Self::Settings(Failure::Apply(step)) => {
                write!(f, "Windows did not accept network change {}", step + 1)
            }
            Self::Settings(failure) => write!(
                f,
                "earlier network changes could not be undone or explained ({failure:?})"
            ),
            Self::Device(error) => write!(f, "the network adapter does not work: {error}"),
        }
    }
}

/// Set up the network for this adapter. After an error the adapter is closed
/// and the changes are undone.
pub fn connect<S: System, A: Adapter>(
    session: &Shared<S>,
    adapter: A,
    config: &Config,
    snapshot: impl FnOnce(&S) -> io::Result<Snapshot>,
) -> Result<Tunnel<S, A::Device>, Unconnected> {
    let config = Config {
        adapter: adapter.interface(),
        ..config.clone()
    };
    let applied = {
        let mut session = lock(session);
        snapshot(session.system())
            .map_err(Cause::Device)
            .and_then(|now| Plan::connect(&config, &now).map_err(Cause::Plan))
            .and_then(|plan| session.apply(&plan).map_err(Cause::Settings))
    };
    let (adapter, cause) = match applied {
        Ok(()) => match adapter.start(config.mtu) {
            Ok(device) => {
                return Ok(Tunnel {
                    device,
                    session: Arc::clone(session),
                    adapter: config.adapter,
                    open: true,
                });
            }
            Err((adapter, error)) => (adapter, Cause::Device(error)),
        },
        Err(cause) => (adapter, cause),
    };
    let is_clean = undo(session, || adapter.close()).is_ok();
    Err(Unconnected { cause, is_clean })
}

/// First the settings, so that nothing is sent to an adapter that is gone.
/// What could not be undone may have disappeared with the adapter.
fn undo<S: System>(session: &Shared<S>, close: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
    let undone = lock(session).cleanup();
    let closed = close();
    undone
        .or_else(|_| lock(session).cleanup())
        .map_err(|failure| io::Error::other(Cause::Settings(failure).to_string()))?;
    closed
}

/// A connected adapter. Shutting it down also undoes the network changes.
pub struct Tunnel<S: System, D: Device> {
    device: D,
    session: Shared<S>,
    adapter: Interface,
    open: bool,
}

impl<S: System, D: Device> Tunnel<S, D> {
    /// An error keeps the old packet size, and no packets move until a later
    /// call succeeds. If the old size is uncertain, the tunnel shuts down and
    /// the error is `BrokenPipe`.
    pub fn change_mtu(&mut self, mtu: u16) -> io::Result<()> {
        self.device.pause()?;
        let key = Key::Mtu(self.adapter);
        let changed = {
            let mut session = lock(&self.session);
            let current: Snapshot = session
                .system()
                .read(key)?
                .map(|value: Value| (key, value))
                .into_iter()
                .collect();
            Plan::change_mtu(self.adapter, &current, mtu)
                .map_err(|_| Failure::Apply(0))
                .and_then(|plan| session.apply(&plan))
        };
        match changed {
            Ok(()) => self.device.resume(mtu),
            Err(Failure::Apply(_)) => Err(io::Error::other(
                "Windows did not accept the new packet size",
            )),
            Err(_) => {
                let _ = self.shutdown();
                Err(io::ErrorKind::BrokenPipe.into())
            }
        }
    }
}

impl<S: System, D: Device> PacketDevice for Tunnel<S, D> {
    fn read_packet(&mut self) -> io::Result<Vec<u8>> {
        self.device.read_packet()
    }

    fn write_packet(&mut self, packet: &[u8]) -> io::Result<()> {
        self.device.write_packet(packet)
    }

    fn mtu(&self) -> u16 {
        self.device.mtu()
    }

    /// The first call reports an error if something may be left. The journal
    /// has it then.
    fn shutdown(&mut self) -> io::Result<()> {
        if !std::mem::take(&mut self.open) {
            return Ok(());
        }
        undo(&self.session, || self.device.shutdown())
    }
}

impl<S: System, D: Device> WaitableDevice for Tunnel<S, D> {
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

impl<S: System, D: Device> Drop for Tunnel<S, D> {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}
