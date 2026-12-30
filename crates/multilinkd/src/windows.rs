//! The installed service. The only place where the parts that change Windows
//! come together. It is compiled, never run, until the owners approve gate G3.

use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};

use anyhow::{Context, Result, bail};
use multilink_client::config::{PathSettings, Settings};
use multilink_control::SERVICE_PIPE;
use multilink_control::pipe::{Server, is_user};
use multilink_windows::PrivateFolder;
use multilink_windows::apply::network::Network as RealNetwork;
use multilink_windows::apply::{Failure, Session};
use multilink_windows::native::{Windows, Writer};
use multilink_windows::plan::Snapshot;
use multilink_windows::wintun::Prepared;
use serde_json::json;
use windows_sys::Win32::Foundation::{
    ERROR_CALL_NOT_IMPLEMENTED, ERROR_SERVICE_SPECIFIC_ERROR, NO_ERROR,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
};
use windows_sys::Win32::System::Services::*;
use windows_sys::Win32::UI::Shell::{FOLDERID_ProgramData, SHGetKnownFolderPath};
use windows_sys::core::{PWSTR, w};

use crate::log::{LimitedFile, Log};
use crate::networks;
use crate::runner::{Machine, Network, Runner};
use crate::service::Service;
use crate::settings::{ServiceSettings, access, client_settings};

const MAX_LOG_BYTES: u64 = 1024 * 1024;
const MAX_SETTINGS_BYTES: u64 = 64 * 1024;
/// Undoing the network changes and removing the adapter takes a few seconds.
const WAIT_HINT_MS: u32 = 30_000;

struct Installed {
    /// Held as long as the service runs, so that nobody can replace it.
    folder: PrivateFolder,
    journal: Arc<PrivateFolder>,
    adapter: u128,
}

impl Machine for Installed {
    type System = RealNetwork<Writer>;
    type Adapter = Prepared;

    fn is_simulated(&self) -> bool {
        false
    }

    fn settings(&self) -> Result<(String, Settings)> {
        client_settings(&self.folder)
    }

    fn networks(&self, paths: &[PathSettings]) -> Result<Vec<Option<Network>>> {
        networks::current(paths)
    }

    fn before(&self) -> io::Result<Snapshot> {
        Windows::new().snapshot()
    }

    fn open(&self) -> Result<Session<Self::System>, Failure> {
        let network = RealNetwork::new(Writer::after_g3_approval(), self.adapter);
        Session::open(network, &self.journal)
    }

    fn create(&self, warn: &mut dyn FnMut(&str)) -> io::Result<Prepared> {
        // SAFETY: the installation is part of the approved G3 plan: a folder
        // that only administrators can change. `run` allows only DLLs of
        // Windows itself, and one service process exists at a time.
        unsafe { Prepared::create_after_g3_approval(self.adapter, &self.journal, warn) }
    }

    fn snapshot(&self, _: &Self::System) -> io::Result<Snapshot> {
        Windows::new().snapshot()
    }
}

/// Hand this process over to the service manager of Windows. Fails if
/// somebody else started it.
pub fn run() -> Result<()> {
    // SAFETY: a documented flag. No other DLL was needed so far.
    if unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) } == 0 {
        return Err(io::Error::last_os_error()).context("cannot restrict the DLL search");
    }
    let services = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: w!("MultiLink").cast_mut(),
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    // SAFETY: a table that ends with an empty entry and outlives the call.
    if unsafe { StartServiceCtrlDispatcherW(services.as_ptr()) } == 0 {
        return Err(io::Error::last_os_error()).context("only Windows can start the service");
    }
    Ok(())
}

static STOP: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
/// The status handle of this service. Windows never closes it.
static HANDLE: OnceLock<usize> = OnceLock::new();

unsafe extern "system" fn service_main(_: u32, _: *mut PWSTR) {
    // SAFETY: a static name and a handler that uses no context.
    let handle = unsafe { RegisterServiceCtrlHandlerExW(w!("MultiLink"), Some(control), null()) };
    if handle.is_null() || HANDLE.set(handle as usize).is_err() {
        return;
    }
    report(SERVICE_START_PENDING, NO_ERROR);
    let result = std::panic::catch_unwind(serve);
    let code = match result {
        Ok(Ok(())) => NO_ERROR,
        _ => ERROR_SERVICE_SPECIFIC_ERROR,
    };
    report(SERVICE_STOPPED, code);
}

unsafe extern "system" fn control(
    code: u32,
    _: u32,
    _: *mut core::ffi::c_void,
    _: *mut core::ffi::c_void,
) -> u32 {
    match code {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            report(SERVICE_STOP_PENDING, NO_ERROR);
            *STOP.0.lock().unwrap_or_else(PoisonError::into_inner) = true;
            STOP.1.notify_all();
            NO_ERROR
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR,
        _ => ERROR_CALL_NOT_IMPLEMENTED,
    }
}

fn report(state: u32, code: u32) {
    let pending = matches!(state, SERVICE_START_PENDING | SERVICE_STOP_PENDING);
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: match state {
            SERVICE_RUNNING => SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN,
            _ => 0,
        },
        dwWin32ExitCode: code,
        dwServiceSpecificExitCode: u32::from(code != NO_ERROR),
        dwCheckPoint: 0,
        dwWaitHint: if pending { WAIT_HINT_MS } else { 0 },
    };
    if let Some(handle) = HANDLE.get() {
        // SAFETY: the handle from the registration and a filled structure.
        // Nothing useful can be done about an error.
        unsafe { SetServiceStatus(*handle as SERVICE_STATUS_HANDLE, &status) };
    }
}

/// Run until Windows asks to stop.
fn serve() -> Result<()> {
    let path = program_data()?.join("MultiLink");
    let folder = PrivateFolder::open(&path)?;
    let log = Log::new(LimitedFile::open(&path.join("service.log"), MAX_LOG_BYTES)?);
    let result = serve_from(folder, &log);
    if let Err(error) = &result {
        let details = json!({ "reason": format!("{error:#}") });
        log.event("error", "service_failed", details);
    }
    result
}

fn serve_from(folder: PrivateFolder, log: &Log) -> Result<()> {
    let text = String::from_utf8(folder.read("service.toml", MAX_SETTINGS_BYTES)?)?;
    let settings = ServiceSettings::parse(&text).context("invalid service.toml")?;
    let journal = Arc::new(PrivateFolder::open(&folder.path().join("journal"))?);
    let access = access(settings.allowed_user, is_user, log);
    let machine = Installed {
        folder,
        journal,
        adapter: settings.adapter,
    };
    let service = Arc::new(Service::start(
        Runner::new(machine, log.clone()),
        log.clone(),
    ));
    let server = Server::start(SERVICE_PIPE, &access, service.clone())?;
    report(SERVICE_RUNNING, NO_ERROR);
    let mut stop = STOP.0.lock().unwrap_or_else(PoisonError::into_inner);
    while !*stop {
        stop = STOP.1.wait(stop).unwrap_or_else(PoisonError::into_inner);
    }
    drop(stop);
    // No new commands while the connection ends.
    drop(server);
    service.close();
    Ok(())
}

fn program_data() -> Result<PathBuf> {
    let mut path = null_mut();
    // SAFETY: a static folder ID and a writable pointer. Windows allocates a
    // terminated text, also after some errors, which is freed once.
    unsafe {
        let code = SHGetKnownFolderPath(&FOLDERID_ProgramData, 0, null_mut(), &mut path);
        let text = (code == 0).then(|| {
            let length = (0..).take_while(|i| *path.add(*i) != 0).count();
            OsString::from_wide(std::slice::from_raw_parts(path, length))
        });
        CoTaskMemFree(path.cast());
        match text {
            Some(text) => Ok(PathBuf::from(text)),
            None => bail!("Windows does not name its folder for program data ({code:#x})"),
        }
    }
}
