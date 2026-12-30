//! The real virtual machine. This changes Windows, so it is compiled, but
//! never run, until the owners approve gate G3.

use std::io;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use multilink_core::discovery::adapter_addresses;
use multilink_windows::PrivateFolder;
use multilink_windows::apply::network::Network;
use multilink_windows::native::{Windows, Writer};
use multilink_windows::plan::{Path, Snapshot};
use multilink_windows::wintun::Prepared;
use windows_sys::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};

use crate::facts;
use crate::gate::{LAB, Permit};
use crate::lab::Lab;

/// Only for this test. The product gets another one for every installation.
const ADAPTER: u128 = 0x6e1b_7c52_93d4_4f0a_8b6d_2f31_c05a_97e8;
const GATEWAYS: [Ipv4Addr; 2] = [
    Ipv4Addr::new(198, 51, 100, 1),
    Ipv4Addr::new(203, 0, 113, 1),
];
/// What the plan expects as the exit code of an intended end.
pub const ENDED: u32 = 75;

#[derive(Clone)]
pub struct Machine {
    folder: PathBuf,
}

impl Machine {
    /// Only with a permit of the gate.
    pub fn new(folder: PathBuf, _: &Permit) -> io::Result<Self> {
        // SAFETY: a documented flag.
        match unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) } {
            0 => Err(io::Error::last_os_error()),
            _ => Ok(Self { folder }),
        }
    }
}

impl Lab for Machine {
    type System = Network<Writer>;
    type Adapter = Prepared;

    fn system(&self) -> Self::System {
        Network::new(Writer::after_g3_approval(), ADAPTER)
    }

    fn snapshot(&self) -> io::Result<Snapshot> {
        Windows::new().snapshot()
    }

    fn paths(&self) -> io::Result<[Option<Path>; 2]> {
        let adapters = adapter_addresses().map_err(io::Error::other)?;
        let path = |index: usize| -> io::Result<Option<Path>> {
            let adapter = adapters
                .iter()
                .find(|adapter| adapter.name == LAB[index] && adapter.up);
            let Some(adapter) = adapter.filter(|adapter| !adapter.ipv4.is_empty()) else {
                return Ok(None);
            };
            let digits = adapter.luid.trim_start_matches("0x");
            let interface = u64::from_str_radix(digits, 16).map_err(io::Error::other)?;
            let gateway = GATEWAYS[index];
            Ok(Some(Path { interface, gateway }))
        };
        Ok([path(0)?, path(1)?])
    }

    fn journal(&self, without_record: bool) -> io::Result<Arc<PrivateFolder>> {
        let name = match without_record {
            true => "journal-without-record",
            false => "journal",
        };
        PrivateFolder::open(&self.folder.join(name)).map(Arc::new)
    }

    fn create(&self, journal: &PrivateFolder, warn: &mut dyn FnMut(&str)) -> io::Result<Prepared> {
        // SAFETY: the approved plan puts the verified image into a folder
        // that only administrators can change. `new` allows only DLLs of
        // Windows itself, and the journal folder admits one process.
        unsafe { Prepared::create_after_g3_approval(ADAPTER, journal, warn) }
    }

    fn sleep(&self, time: Duration) {
        std::thread::sleep(time);
    }

    fn now_unix(&self) -> u64 {
        facts::now_unix()
    }

    fn started_unix(&self) -> u64 {
        facts::started_unix()
    }

    fn halt(&self) {
        // SAFETY: ends this process without running any more of its code.
        unsafe { TerminateProcess(GetCurrentProcess(), ENDED) };
    }
}
