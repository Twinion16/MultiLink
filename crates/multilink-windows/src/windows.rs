//! Handles stay private. The owner keeps the session alive throughout wait.
use super::*;
use std::os::windows::io::{
    AsHandle, AsRawHandle, AsRawSocket, BorrowedHandle, FromRawHandle, OwnedHandle,
};
use windows_sys::Win32::{
    Foundation::{WAIT_FAILED, WAIT_TIMEOUT},
    Networking::WinSock::{FD_READ, WSAEventSelect, WSAGetLastError},
    System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects},
};

pub(crate) struct Signal(OwnedHandle);

impl Signal {
    pub fn handle(&self) -> BorrowedHandle<'_> {
        self.0.as_handle()
    }

    pub fn requested(&self) -> bool {
        // SAFETY: checking a live manual-reset event does not consume it.
        unsafe {
            windows_sys::Win32::System::Threading::WaitForSingleObject(self.0.as_raw_handle(), 0)
                == 0
        }
    }

    pub fn new() -> io::Result<Self> {
        // SAFETY: unnamed manual-reset event with default security. Only a
        // successful, newly owned event is transferred to OwnedHandle.
        unsafe {
            let h = CreateEventW(std::ptr::null(), 1, 0, std::ptr::null());
            if h.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(OwnedHandle::from_raw_handle(h)))
        }
    }

    pub fn set(&self) -> io::Result<()> {
        // SAFETY: self keeps this event alive for the call.
        if unsafe { SetEvent(self.0.as_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

struct Registration<'a> {
    socket: &'a UdpSocket,
    _event: Signal,
}

impl Drop for Registration<'_> {
    fn drop(&mut self) {
        // SAFETY: the borrowed socket outlives deregistration. Cancelling
        // before dropping our event leaves the socket nonblocking.
        unsafe {
            WSAEventSelect(self.socket.as_raw_socket() as usize, 0, 0);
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
    wait_handle(stop, read.handle(), sockets, deadline, before_sleep)
}

pub(crate) fn wait_handle(
    stop: &Signal,
    read: BorrowedHandle<'_>,
    sockets: &[&UdpSocket],
    deadline: Option<Instant>,
    before_sleep: impl FnOnce(),
) -> io::Result<WakeReason> {
    if sockets.len() > 62 {
        return Err(io::Error::other("Windows wait exceeds 64 events"));
    }
    let mut handles = vec![stop.0.as_raw_handle(), read.as_raw_handle()];
    let mut registrations = Vec::with_capacity(sockets.len());
    // FD_READ is level-triggered on registration, including datagrams left
    // unread. Fresh events avoid stale notifications from a previous wait.
    for socket in sockets {
        let event = Signal::new()?;
        let handle = event.0.as_raw_handle();
        // SAFETY: socket and event stay live until Registration is dropped.
        if unsafe {
            WSAEventSelect(
                socket.as_raw_socket() as usize,
                handle as isize,
                FD_READ as i32,
            )
        } != 0
        {
            // SAFETY: read this thread's Winsock error immediately.
            return Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() }));
        }
        registrations.push(Registration {
            socket,
            _event: event,
        });
        handles.push(handle);
    }
    before_sleep();
    loop {
        // SAFETY: all handles remain live under the owner's exclusive wait.
        // The session owns the read event. The shutdown event is first.
        let result = unsafe {
            WaitForMultipleObjects(
                handles.len() as u32,
                handles.as_ptr(),
                0,
                timeout_ms(deadline).unwrap_or(u32::MAX),
            )
        };
        match result {
            0 => return Ok(WakeReason::Shutdown),
            WAIT_TIMEOUT if timeout_ms(deadline) == Some(0) => return Ok(WakeReason::Deadline),
            WAIT_TIMEOUT => continue,
            WAIT_FAILED => return Err(io::Error::last_os_error()),
            n if (n as usize) < handles.len() => return Ok(WakeReason::Activity),
            _ => return Err(io::Error::other("unexpected wait status")),
        }
    }
}
