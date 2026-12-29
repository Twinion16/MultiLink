//! Optional Wintun device. No executable, service or test invokes creation.
//! Windows 11 x64 only. An owner-approved G3 plan is required before use.
mod image;
mod session;
use super::{
    ring::Pending,
    windows::{Signal, wait_handle},
    *,
};
use session::{Adapter, Session};

/// Holds an adapter without packet I/O while the external journal owner
/// configures the interface. Drop closes the created adapter, but only
/// [`Prepared::close`] reports whether Windows removed it.
pub struct Prepared(Adapter);

impl Prepared {
    /// **Privileged and system-changing.** May install a driver and create a
    /// new network interface. Requires explicit G3 consent, a journal intent
    /// for the stable, deployment-specific adapter GUID, and an approved
    /// installation of the pinned Wintun image. Never call in CI or tests.
    ///
    /// Refuses with `AlreadyExists` if another interface has our name or
    /// GUID, if another program uses Wintun, or if a Wintun driver other
    /// than `known_driver` is installed. Pass what [`Self::driver_package`]
    /// returned after an earlier creation, or `None` the first time.
    ///
    /// Write every message that `warn` receives to the log.
    ///
    /// # Safety
    /// The caller must ensure a protected local installation tree (including
    /// all ancestors and DOS drive mappings), trusted loader configuration,
    /// no prior untrusted modules, and exclusive control until the process ends.
    pub unsafe fn create_after_g3_approval(
        adapter_guid: u128,
        known_driver: Option<&str>,
        warn: &mut dyn FnMut(&str),
    ) -> io::Result<Self> {
        Adapter::create(adapter_guid, known_driver, warn).map(Self)
    }

    pub fn interface(&self) -> u64 {
        self.0.interface()
    }

    /// Name of the installed driver package, to record for the next creation.
    pub fn driver_package(&self) -> io::Result<String> {
        let mut packages = crate::system::driver_packages()?;
        match (packages.pop(), packages.is_empty()) {
            (Some(package), true) => Ok(package),
            _ => Err(io::Error::other("expected exactly one Wintun driver")),
        }
    }

    /// Close the adapter. An error means that it may still exist: keep the
    /// journal and check again at the next start.
    pub fn close(self) -> io::Result<()> {
        self.0.close()
    }

    /// Start only after the external plan has configured this adapter. A
    /// failure returns the adapter unchanged, so that the caller can undo its
    /// settings in order.
    pub fn start(self, expected_mtu: u16) -> Result<WintunDevice, (Self, io::Error)> {
        let checked = Signal::new().and_then(|stop| match self.0.mtu()? {
            mtu if mtu == expected_mtu => Ok((stop, mtu)),
            _ => Err(io::Error::other("adapter MTU mismatch")),
        });
        let (stop, mtu) = match checked {
            Ok(checked) => checked,
            Err(error) => return Err((self, error)),
        };
        match self.0.start() {
            Ok(session) => Ok(WintunDevice {
                session: Some(session),
                stop: Arc::new(stop),
                pending: Pending::default(),
                link: Link::Active(mtu),
            }),
            Err((adapter, error)) => Err((Self(adapter), error)),
        }
    }
}

pub struct WintunDevice {
    session: Option<Session>,
    stop: Arc<Signal>,
    pending: Pending,
    link: Link,
}

impl WintunDevice {
    /// Call before the journal owner changes MTU. Quiesce the client as
    /// well. It must reconcile its own queued packets before resuming.
    pub fn pause(&mut self) -> io::Result<()> {
        self.link = Link::Paused(self.link.ready()?);
        Ok(())
    }

    /// Use only after a committed change or verified rollback and engine
    /// agreement. Failed readback keeps I/O paused. On unverified rollback
    /// the owner must shut down and retain the journal for startup.
    pub fn resume_verified(&mut self, expected: u16) -> io::Result<()> {
        let session = self.session.as_ref().ok_or(io::ErrorKind::BrokenPipe)?;
        if !matches!(self.link, Link::Paused(_)) {
            return Err(io::Error::other("device must be paused"));
        }
        let actual = session.adapter.mtu()?;
        if actual != expected {
            return Err(io::Error::other("adapter MTU readback mismatch"));
        }
        self.link = Link::Active(actual);
        Ok(())
    }
}

impl PacketDevice for WintunDevice {
    fn read_packet(&mut self) -> io::Result<Vec<u8>> {
        let mtu = self.link.ready()?;
        let session = self.session.as_mut().ok_or(io::ErrorKind::BrokenPipe)?;
        self.pending.read(mtu, || session.receive())
    }

    fn write_packet(&mut self, packet: &[u8]) -> io::Result<()> {
        check_packet(packet, self.link.ready()?, io::ErrorKind::InvalidInput)?;
        self.session
            .as_mut()
            .ok_or(io::ErrorKind::BrokenPipe)?
            .inject(packet)
    }

    fn mtu(&self) -> u16 {
        self.link.mtu()
    }

    /// Can take up to two seconds. The first call reports an error if the
    /// adapter still exists afterwards; keep the journal then.
    fn shutdown(&mut self) -> io::Result<()> {
        self.link = Link::Closed(self.mtu());
        self.pending = Pending::default();
        let closed = self.session.take().map_or(Ok(()), Session::close);
        self.stop.set()?;
        closed
    }
}

impl WaitableDevice for WintunDevice {
    fn wait(
        &mut self,
        sockets: &[&UdpSocket],
        deadline: Option<Instant>,
    ) -> io::Result<WakeReason> {
        let Some(session) = &mut self.session else {
            return Ok(WakeReason::Shutdown);
        };
        if self.stop.requested() {
            return Ok(WakeReason::Shutdown);
        }
        // Wintun's auto-reset event isn't a packet count. Probe even after
        // a partial drain. Never reset the event: a packet arriving after
        // an empty probe remains signaled through Winsock registration and
        // entry into WaitForMultipleObjects.
        if matches!(self.link, Link::Active(_)) && self.pending.probe(|| session.receive())? {
            return Ok(if self.stop.requested() {
                WakeReason::Shutdown
            } else {
                WakeReason::Activity
            });
        }
        wait_handle(&self.stop, session.event()?, sockets, deadline, || {})
    }

    fn shutdown_handle(&self) -> ShutdownHandle {
        let stop = Arc::clone(&self.stop);
        ShutdownHandle::new(move || stop.set())
    }
}
