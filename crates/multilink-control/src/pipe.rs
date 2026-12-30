//! A named pipe that only chosen accounts of this computer can open.
//!
//! Every connection carries one request and one answer, with a time limit.
mod account;
#[cfg(test)]
mod tests;

use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_PIPE_BUSY,
    ERROR_PIPE_CONNECTED, GetLastError, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::*;
use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects};

use crate::messages::{
    self, ErrorCode, LENGTH_BYTES, MAX_REQUEST_BYTES, MAX_RESPONSE_BYTES, Refusal, Request,
    Response,
};
use crate::{Caller, Sid};
pub use account::{current_user, is_administrator, is_user};

/// Programs that are served at the same time. More of them wait.
const INSTANCES: usize = 4;
/// For one request with its answer. A program that stops in the middle would
/// otherwise keep others out.
const WAIT: Duration = Duration::from_secs(5);
/// What the user may do with the pipe: read, write and see its owner, but not
/// create another instance and pose as the service.
const USER_ACCESS: u32 = FILE_GENERIC_READ | FILE_WRITE_DATA | FILE_WRITE_ATTRIBUTES;

const SYSTEM: &str = "S-1-5-18";

/// Who may open the pipe. Nobody can over the network.
#[derive(Clone, Debug)]
pub enum Access {
    /// Windows itself, administrators and the user who installed MultiLink.
    Service { user: Option<Sid> },
    /// For the simulation.
    OnlyMe(Sid),
}

impl Access {
    fn rules(&self) -> String {
        match self {
            Self::Service { user } => {
                let mut rules = "O:SYD:P(D;;GA;;;NU)(A;;GA;;;SY)(A;;GA;;;BA)".to_owned();
                if let Some(user) = user {
                    rules += &format!("(A;;{USER_ACCESS:#x};;;{user})");
                }
                rules
            }
            Self::OnlyMe(me) => format!("O:{me}D:P(D;;GA;;;NU)(A;;GA;;;{me})"),
        }
    }

    /// Windows has already refused everybody else. Check it again, because
    /// this decides about the whole network of the computer.
    fn caller(&self, account: &str, administrator: bool) -> Option<Caller> {
        let user = match self {
            Self::Service { user } => user.as_ref(),
            Self::OnlyMe(me) => Some(me),
        };
        if administrator || account == SYSTEM {
            Some(Caller::Administrator)
        } else {
            (user.map(Sid::as_str) == Some(account)).then_some(Caller::User)
        }
    }
}

pub trait Handler: Send + Sync + 'static {
    /// Must return quickly. An unreadable request arrives as an error, so
    /// that it can be logged.
    fn handle(&self, caller: Caller, request: Result<Request, Refusal>) -> Response;
}

/// The serving side. Dropping it ends all connections.
pub struct Server {
    stop: Arc<Event>,
    threads: Vec<JoinHandle<()>>,
}

impl Server {
    /// Fails if a pipe with this name already exists.
    pub fn start(name: &str, access: &Access, handler: Arc<dyn Handler>) -> io::Result<Self> {
        Self::start_with(name, access, handler, WAIT)
    }

    fn start_with(
        name: &str,
        access: &Access,
        handler: Arc<dyn Handler>,
        limit: Duration,
    ) -> io::Result<Self> {
        let rules = access.rules();
        // The instances exist until the end, so nobody can take over the name.
        let pipes = (0..INSTANCES)
            .map(|index| Pipe::create(name, &rules, index == 0))
            .collect::<io::Result<Vec<_>>>()?;
        let mut server = Self {
            stop: Arc::new(Event::new()?),
            threads: Vec::new(),
        };
        for pipe in pipes {
            let (stop, handler) = (Arc::clone(&server.stop), Arc::clone(&handler));
            let access = access.clone();
            let thread = std::thread::Builder::new()
                .name("multilink-control".into())
                .spawn(move || serve(&pipe, &access, &*handler, &stop, limit))?;
            server.threads.push(thread);
        }
        Ok(server)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.set();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

fn serve(pipe: &Pipe, access: &Access, handler: &dyn Handler, stop: &Event, limit: Duration) {
    while !stop.is_set() {
        if pipe.accept(stop).is_ok() {
            // A failure ends this connection only.
            let _ = answer(pipe, access, handler, stop, Instant::now() + limit);
        } else if !stop.is_set() {
            // Never spin if Windows keeps refusing.
            std::thread::sleep(Duration::from_millis(50));
        }
        pipe.disconnect();
    }
}

fn answer(
    pipe: &Pipe,
    access: &Access,
    handler: &dyn Handler,
    stop: &Event,
    until: Instant,
) -> io::Result<()> {
    let request = read_message(pipe, MAX_REQUEST_BYTES, until, Some(stop))?;
    // Windows knows the account only after something was read.
    let (account, administrator) = account::of_client(pipe.raw())?;
    let caller = access
        .caller(&account, administrator)
        .ok_or(ErrorKind::PermissionDenied)?;
    let request = messages::decode(&request);
    let response = catch_unwind(AssertUnwindSafe(|| handler.handle(caller, request)))
        .unwrap_or_else(|_| internal_error());
    let message = messages::encode(&response, MAX_RESPONSE_BYTES)
        .or_else(|_| messages::encode(&internal_error(), MAX_RESPONSE_BYTES))?;
    pipe.write_all(&message, until, Some(stop))?;
    // Disconnecting would discard what was not read yet. The other side
    // closes the pipe when it has everything.
    pipe.read(&mut [0], until, Some(stop)).map(drop)
}

fn internal_error() -> Response {
    let message = "the service made an error, see its log";
    Response::Refused(Refusal::new(ErrorCode::InternalError, message))
}

/// Who has to own the pipe. Otherwise another program could wait for the
/// commands in place of the service.
#[derive(Clone, Debug)]
pub enum Owner {
    Service,
    Me(Sid),
}

/// Send one command and wait for its answer.
pub fn request(name: &str, owner: &Owner, request: &Request) -> io::Result<Response> {
    request_from(name, owner, request, 2 * WAIT)
}

fn request_from(
    name: &str,
    owner: &Owner,
    request: &Request,
    limit: Duration,
) -> io::Result<Response> {
    let until = Instant::now() + limit;
    let message = messages::encode(request, MAX_REQUEST_BYTES)?;
    let pipe = connect(name, owner, until)?;
    pipe.write_all(&message, until, None)?;
    let answer = read_message(&pipe, MAX_RESPONSE_BYTES, until, None)?;
    messages::decode(&answer).map_err(|refusal| io::Error::other(refusal.message))
}

fn connect(name: &str, owner: &Owner, until: Instant) -> io::Result<Pipe> {
    loop {
        // The service may learn who asks, but not act in our name.
        let opened = OpenOptions::new()
            .access_mode(USER_ACCESS)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OVERLAPPED)
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(name);
        match opened {
            Ok(file) => {
                let expected = match owner {
                    Owner::Service => SYSTEM,
                    Owner::Me(me) => me.as_str(),
                };
                if account::owner_of(&file)? != expected {
                    return Err(io::Error::new(
                        ErrorKind::PermissionDenied,
                        "another program poses as the MultiLink service",
                    ));
                }
                return Pipe::new(file);
            }
            Err(error)
                if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32)
                    && Instant::now() < until =>
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => return Err(error),
        }
    }
}

fn read_message(
    pipe: &Pipe,
    max: usize,
    until: Instant,
    stop: Option<&Event>,
) -> io::Result<Vec<u8>> {
    let mut length = [0; LENGTH_BYTES];
    pipe.read_exact(&mut length, until, stop)?;
    let mut message = vec![0; messages::length(length, max)?];
    pipe.read_exact(&mut message, until, stop)?;
    Ok(message)
}

/// One end of a pipe. One operation at a time.
struct Pipe {
    file: File,
    done: Event,
}

impl Pipe {
    fn new(file: File) -> io::Result<Self> {
        let done = Event::new()?;
        Ok(Self { file, done })
    }

    fn create(name: &str, rules: &str, first: bool) -> io::Result<Self> {
        let name: Vec<u16> = std::ffi::OsStr::new(name)
            .encode_wide()
            .chain([0])
            .collect();
        let descriptor = account::descriptor(rules)?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: 0,
        };
        let flag = match first {
            true => FILE_FLAG_FIRST_PIPE_INSTANCE,
            false => 0,
        };
        // SAFETY: a terminated name, and attributes that outlive the call.
        // Only a valid new handle becomes a file.
        let file = unsafe {
            let handle = CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | flag,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                INSTANCES as u32,
                MAX_RESPONSE_BYTES as u32,
                MAX_REQUEST_BYTES as u32,
                0,
                &attributes,
            );
            if handle == INVALID_HANDLE_VALUE {
                return Err(match GetLastError() {
                    ERROR_ACCESS_DENIED | ERROR_PIPE_BUSY if first => io::Error::new(
                        ErrorKind::AlreadyExists,
                        "another program already uses the name of the MultiLink service",
                    ),
                    code => io::Error::from_raw_os_error(code as i32),
                });
            }
            File::from_raw_handle(handle)
        };
        Self::new(file)
    }

    fn raw(&self) -> HANDLE {
        self.file.as_raw_handle()
    }

    /// Wait for a program that opens the pipe.
    fn accept(&self, stop: &Event) -> io::Result<()> {
        // SAFETY: `perform` keeps the structure alive until the end.
        let connected = self.perform(None, Some(stop), |pipe, overlapped| unsafe {
            ConnectNamedPipe(pipe, overlapped)
        });
        match connected {
            Err(error) if error.raw_os_error() == Some(ERROR_PIPE_CONNECTED as i32) => Ok(()),
            other => other.map(drop),
        }
    }

    fn disconnect(&self) {
        // SAFETY: the serving end of a pipe. Not being connected is no problem.
        unsafe { DisconnectNamedPipe(self.raw()) };
    }

    /// Returns 0 if the other side has closed the pipe.
    fn read(&self, buffer: &mut [u8], until: Instant, stop: Option<&Event>) -> io::Result<usize> {
        let (start, length) = (buffer.as_mut_ptr(), buffer.len() as u32);
        // SAFETY: the buffer is borrowed until `perform` returns, and Windows
        // is then done with it.
        let read = self.perform(Some(until), stop, |pipe, overlapped| unsafe {
            ReadFile(pipe, start, length, null_mut(), overlapped)
        });
        match read {
            Err(error)
                if [ERROR_BROKEN_PIPE, ERROR_NO_DATA]
                    .map(|code| Some(code as i32))
                    .contains(&error.raw_os_error()) =>
            {
                Ok(0)
            }
            other => other,
        }
    }

    fn read_exact(
        &self,
        mut buffer: &mut [u8],
        until: Instant,
        stop: Option<&Event>,
    ) -> io::Result<()> {
        while !buffer.is_empty() {
            match self.read(buffer, until, stop)? {
                0 => return Err(ErrorKind::UnexpectedEof.into()),
                read => buffer = &mut buffer[read..],
            }
        }
        Ok(())
    }

    fn write_all(&self, mut bytes: &[u8], until: Instant, stop: Option<&Event>) -> io::Result<()> {
        while !bytes.is_empty() {
            let (start, length) = (bytes.as_ptr(), bytes.len() as u32);
            // SAFETY: as in `read`; Windows only reads these bytes.
            let written = self.perform(Some(until), stop, |pipe, overlapped| unsafe {
                WriteFile(pipe, start, length, null_mut(), overlapped)
            })?;
            bytes = &bytes[written..];
        }
        Ok(())
    }

    /// Start an operation and wait for its end, the time limit or a stop
    /// request. Windows does not use any memory of it after this returns.
    fn perform(
        &self,
        until: Option<Instant>,
        stop: Option<&Event>,
        start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> i32,
    ) -> io::Result<usize> {
        let mut overlapped = OVERLAPPED {
            hEvent: self.done.raw(),
            ..Default::default()
        };
        // Written through this pointer only, also by Windows.
        let overlapped = &raw mut overlapped;
        if start(self.raw(), overlapped) == 0 {
            // SAFETY: reads the error of the call above.
            match unsafe { GetLastError() } {
                ERROR_IO_PENDING => {}
                code => return Err(io::Error::from_raw_os_error(code as i32)),
            }
        }
        let ended = wait(&self.done, stop, until);
        if ended.is_err() {
            // SAFETY: an operation of this handle, which may have ended.
            unsafe { CancelIoEx(self.raw(), overlapped) };
        }
        let mut moved = 0;
        // SAFETY: waits until Windows is done with the structure and buffer.
        let ok = unsafe { GetOverlappedResult(self.raw(), overlapped, &mut moved, 1) };
        let failed = io::Error::last_os_error();
        ended?;
        match ok {
            0 => Err(failed),
            _ => Ok(moved as usize),
        }
    }
}

fn wait(done: &Event, stop: Option<&Event>, until: Option<Instant>) -> io::Result<()> {
    let handles = [stop.unwrap_or(done).raw(), done.raw()];
    let handles = match stop {
        Some(_) => &handles[..],
        None => &handles[1..],
    };
    loop {
        let rest = until.map(|until| until.saturating_duration_since(Instant::now()));
        let timeout = rest.map_or(u32::MAX, |rest| {
            rest.as_nanos().div_ceil(1_000_000).min(i32::MAX as u128) as u32
        });
        // SAFETY: valid handles that outlive the call.
        let result =
            unsafe { WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, timeout) };
        match result {
            WAIT_OBJECT_0 if stop.is_some() => return Err(ErrorKind::Interrupted.into()),
            n if n < handles.len() as u32 => return Ok(()),
            WAIT_TIMEOUT if rest.is_some_and(|rest| rest.is_zero()) => {
                return Err(ErrorKind::TimedOut.into());
            }
            WAIT_TIMEOUT => {}
            _ => return Err(io::Error::last_os_error()),
        }
    }
}

/// Stays set until something resets it.
struct Event(OwnedHandle);

impl Event {
    fn new() -> io::Result<Self> {
        // SAFETY: an unnamed event. Only a valid new handle is kept.
        unsafe {
            let handle = CreateEventW(null(), 1, 0, null());
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(OwnedHandle::from_raw_handle(handle)))
        }
    }

    fn raw(&self) -> HANDLE {
        self.0.as_raw_handle()
    }

    fn set(&self) {
        // SAFETY: an open event. Cannot fail for a valid handle.
        unsafe { SetEvent(self.raw()) };
    }

    fn is_set(&self) -> bool {
        wait(self, None, Some(Instant::now())).is_ok()
    }
}
