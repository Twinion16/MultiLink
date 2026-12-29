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
/// configures the interface. Drop closes the created adapter.
pub struct Prepared(Adapter);

impl Prepared {
    /// **Privileged and system-changing.** May install a driver and create a
    /// new network interface. Requires explicit G3 consent, a journal intent
    /// for the stable, deployment-specific adapter GUID, and an approved
    /// installation of the pinned Wintun image. Never call in CI or tests.
    ///
    /// # Safety
    /// The caller must ensure a protected local installation tree (including
    /// all ancestors and DOS drive mappings), trusted loader configuration,
    /// no prior untrusted modules, and exclusive control until unload.
    pub unsafe fn create_after_g3_approval(adapter_guid: u128) -> io::Result<Self> {
        Adapter::create(adapter_guid).map(Self)
    }

    pub fn interface(&self) -> u64 {
        self.0.interface()
    }

    /// Start only after the external plan has configured this adapter.
    pub fn start(self, expected_mtu: u16) -> io::Result<WintunDevice> {
        let stop = Arc::new(Signal::new()?);
        let mtu = self.0.mtu()?;
        if mtu != expected_mtu {
            return Err(io::Error::other("adapter MTU mismatch"));
        }
        Ok(WintunDevice {
            session: Some(self.0.start()?),
            stop,
            pending: Pending::default(),
            link: Link::Active(mtu),
        })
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

    fn shutdown(&mut self) -> io::Result<()> {
        self.link = Link::Closed(self.mtu());
        self.pending = Pending::default();
        self.session = None;
        self.stop.set()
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
