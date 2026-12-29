use super::*;
use std::{
    io::Write,
    os::unix::{io::AsRawFd, net::UnixStream},
};

use std::sync::atomic::{AtomicBool, Ordering};
pub(crate) struct Signal(UnixStream, UnixStream, AtomicBool);

impl Signal {
    pub fn new() -> io::Result<Self> {
        let (rx, tx) = UnixStream::pair()?;
        tx.set_nonblocking(true)?;
        Ok(Self(rx, tx, AtomicBool::new(false)))
    }

    pub fn requested(&self) -> bool {
        self.2.load(Ordering::Acquire)
    }

    pub fn set(&self) -> io::Result<()> {
        self.2.store(true, Ordering::Release);
        match (&self.1).write_all(&[1]) {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(()),
            other => other,
        }
    }
}

pub(crate) fn wait(
    stop: &Signal,
    read: &Signal,
    sockets: &[&UdpSocket],
    deadline: Option<Instant>,
    before_sleep: impl FnOnce(),
) -> io::Result<WakeReason> {
    let mut fds = [stop.0.as_raw_fd(), read.0.as_raw_fd()]
        .into_iter()
        .chain(sockets.iter().map(|s| s.as_raw_fd()))
        .map(|fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        })
        .collect::<Vec<_>>();
    before_sleep();
    loop {
        // SAFETY: poll receives the full initialized writable array. All
        // descriptors are borrowed for the duration of this call.
        let n = unsafe {
            libc::poll(
                fds.as_mut_ptr(),
                fds.len() as _,
                timeout_ms(deadline).map_or(-1, |ms| ms as i32),
            )
        };
        if n > 0 {
            return Ok(if fds[0].revents != 0 {
                WakeReason::Shutdown
            } else {
                WakeReason::Activity
            });
        }
        if n == 0 {
            if timeout_ms(deadline) == Some(0) {
                return Ok(WakeReason::Deadline);
            }
            continue;
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err);
        }
    }
}
