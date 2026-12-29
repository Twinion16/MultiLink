//! Memory-only packet queues. OS events let tests exercise real UDP waits.
use super::*;
#[cfg(target_os = "linux")]
use crate::linux as platform;
#[cfg(windows)]
use crate::windows as platform;
use platform::Signal;
use std::{collections::VecDeque, sync::Mutex};

struct Queues {
    incoming: VecDeque<io::Result<Vec<u8>>>,
    written: Option<Vec<u8>>,
    readable: Arc<Signal>,
}

/// The simulated OS end of a device. Enqueue can inject invalid data.
#[derive(Clone)]
pub struct FakePeer(Arc<Mutex<Queues>>);

impl FakePeer {
    fn lock(&self) -> std::sync::MutexGuard<'_, Queues> {
        self.0.lock().expect("fake queue lock poisoned")
    }

    fn push(&self, item: io::Result<Vec<u8>>) -> io::Result<()> {
        let mut queues = self.lock();
        queues.incoming.push_back(item);
        queues.readable.set()
    }

    pub fn enqueue(&self, packet: Vec<u8>) -> io::Result<()> {
        self.push(Ok(packet))
    }

    pub fn fail_read(&self, kind: io::ErrorKind) -> io::Result<()> {
        self.push(Err(kind.into()))
    }

    /// Free the single send slot.
    pub fn take_written(&self) -> Option<Vec<u8>> {
        self.lock().written.take()
    }
}

pub struct FakeDevice {
    link: Link,
    stop: Arc<Signal>,
    peer: FakePeer,
    #[cfg(test)]
    hook: Option<Box<dyn FnOnce() + Send>>,
}

impl FakeDevice {
    pub(crate) fn pause(&mut self) -> Result<(), crate::apply::Failure> {
        if matches!(self.link, Link::Closed(_)) {
            return Err(crate::apply::Failure::RecoveryRequired);
        }
        self.link = Link::Paused(self.mtu());
        Ok(())
    }

    pub fn new(mtu: u16) -> io::Result<(Self, FakePeer)> {
        if mtu < 576 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let peer = FakePeer(Arc::new(Mutex::new(Queues {
            incoming: VecDeque::new(),
            written: None,
            readable: Arc::new(Signal::new()?),
        })));
        Ok((
            Self {
                link: Link::Active(mtu),
                stop: Arc::new(Signal::new()?),
                peer: peer.clone(),
                #[cfg(test)]
                hook: None,
            },
            peer,
        ))
    }

    #[cfg(test)]
    pub(crate) fn before_sleep(&mut self, hook: impl FnOnce() + Send + 'static) {
        self.hook = Some(Box::new(hook));
    }

    /// Simulate the external plan's readback and rollback outcomes.
    pub fn change_mtu(&mut self, requested: u16, verified: bool, restored: bool) -> io::Result<()> {
        if matches!(self.link, Link::Closed(_)) {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        if verified && requested >= 576 {
            self.link = Link::Active(requested);
            return Ok(());
        }
        if restored {
            self.link = Link::Paused(self.mtu());
        } else {
            self.shutdown()?;
        }
        Err(io::Error::other("MTU verification failed"))
    }
}

impl PacketDevice for FakeDevice {
    fn read_packet(&mut self) -> io::Result<Vec<u8>> {
        let mtu = self.link.ready()?;
        let packet = self
            .peer
            .lock()
            .incoming
            .pop_front()
            .ok_or(io::ErrorKind::WouldBlock)??;
        check_packet(&packet, mtu, io::ErrorKind::InvalidData)?;
        Ok(packet)
    }

    fn write_packet(&mut self, packet: &[u8]) -> io::Result<()> {
        check_packet(packet, self.link.ready()?, io::ErrorKind::InvalidInput)?;
        let mut q = self.peer.lock();
        if q.written.is_some() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        q.written = Some(packet.to_vec());
        Ok(())
    }

    fn mtu(&self) -> u16 {
        self.link.mtu()
    }

    fn shutdown(&mut self) -> io::Result<()> {
        self.link = Link::Closed(self.mtu());
        self.stop.set()
    }
}

impl WaitableDevice for FakeDevice {
    fn wait(
        &mut self,
        sockets: &[&UdpSocket],
        deadline: Option<Instant>,
    ) -> io::Result<WakeReason> {
        if matches!(self.link, Link::Closed(_)) {
            return Ok(WakeReason::Shutdown);
        }
        let event = {
            // Replace the stale signal under the enqueue lock. A producer
            // either left a queued packet or signals this exact new event.
            let mut q = self.peer.lock();
            if matches!(self.link, Link::Active(_)) && !q.incoming.is_empty() {
                return Ok(if self.stop.requested() {
                    WakeReason::Shutdown
                } else {
                    WakeReason::Activity
                });
            }
            q.readable = Arc::new(Signal::new()?);
            Arc::clone(&q.readable)
        };
        #[cfg(test)]
        let hook = self.hook.take();
        platform::wait(&self.stop, &event, sockets, deadline, || {
            #[cfg(test)]
            if let Some(hook) = hook {
                hook();
            }
        })
    }

    fn shutdown_handle(&self) -> ShutdownHandle {
        let stop = Arc::clone(&self.stop);
        ShutdownHandle::new(move || stop.set())
    }
}
