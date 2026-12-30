//! The only code that changes Windows network settings. It is compiled, never
//! run, until the owners approve gate G3. What it may change is decided by
//! `apply::network`, which tests cover without this file.
use super::{Windows, rows};
use crate::{
    apply::{
        Origin,
        network::{Action, Found, Os},
    },
    filters,
    plan::{Interface, Key, Value},
    system::status,
};
use std::{
    io,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{ERROR_OBJECT_ALREADY_EXISTS, HANDLE},
    NetworkManagement::{IpHelper::*, Ndis::NET_LUID_LH, WindowsFilteringPlatform::*},
    Networking::WinSock::AF_INET,
    System::Rpc::RPC_C_AUTHN_DEFAULT,
};

/// `FWP_E_FILTER_NOT_FOUND` from fwpmu.h.
const FILTER_NOT_FOUND: u32 = 0x8032_0003;

/// Reads and changes the network settings of this computer. Needs
/// administrator rights.
pub struct Writer {
    read: Windows,
    block: Option<Block>,
}

impl Writer {
    /// Only for the approved test plan in `docs/G3_TEST_PLAN.md`. This alone
    /// changes nothing.
    pub fn after_g3_approval() -> Self {
        Self {
            read: Windows::new(),
            block: None,
        }
    }
}

impl Os for Writer {
    fn find(&self, key: Key) -> io::Result<Option<Found>> {
        let Key::BlockIpv6(adapter) = key else {
            return self.read.find(key);
        };
        let Some(block) = self.block.as_ref().filter(|block| block.adapter == adapter) else {
            return Ok(None);
        };
        let value = match block.dns {
            true => Value::BlockOutboundIpv6AndDns,
            false => Value::BlockOutboundIpv6,
        };
        let complete = block.session.has(&block.filters)?;
        Ok(complete.then_some(Found { value, age: None }))
    }

    fn origin(&self, key: Key) -> io::Result<Origin> {
        self.read.origin(key)
    }

    fn present(&self, interface: Interface) -> io::Result<bool> {
        self.read.present(interface)
    }

    fn act(&mut self, action: &Action) -> io::Result<()> {
        match action {
            Action::AddAddress(interface, ip, prefix) => {
                // SAFETY: a completely filled row.
                status(unsafe {
                    CreateUnicastIpAddressEntry(&rows::address_row(*interface, *ip, *prefix))
                })
            }
            Action::RemoveAddress(interface, ip) => {
                // SAFETY: a row with the address and the interface.
                status(unsafe {
                    DeleteUnicastIpAddressEntry(&rows::address_row(*interface, *ip, 32))
                })
            }
            Action::SetMtu(interface, mtu) => set_mtu(*interface, *mtu),
            // Routes made this way are gone after a restart.
            Action::AddRoute(route, metric) => {
                // SAFETY: a completely filled row.
                match unsafe { CreateIpForwardEntry2(&rows::route_row(*route, *metric)) } {
                    ERROR_OBJECT_ALREADY_EXISTS => Err(io::ErrorKind::AlreadyExists.into()),
                    code => status(code),
                }
            }
            Action::RemoveRoute(route) => {
                // SAFETY: a row with the interface, destination and gateway.
                status(unsafe { DeleteIpForwardEntry2(&rows::route_row(*route, 0)) })
            }
            Action::SetDns(interface, servers) => {
                let mut list = rows::dns_list(servers);
                let settings = DNS_INTERFACE_SETTINGS {
                    Version: DNS_INTERFACE_SETTINGS_VERSION1,
                    Flags: DNS_SETTING_NAMESERVER.into(),
                    NameServer: list.as_mut_ptr(),
                    ..Default::default()
                };
                // SAFETY: settings with their version and a terminated list
                // that outlives the call.
                status(unsafe { SetInterfaceDnsSettings(super::guid(*interface)?, &settings) })
            }
            Action::Block { adapter, dns } => {
                self.unblock()?;
                self.block = Some(Block::new(*adapter, *dns)?);
                Ok(())
            }
            Action::Unblock => self.unblock(),
        }
    }
}

impl Writer {
    fn unblock(&mut self) -> io::Result<()> {
        if let Some(block) = &mut self.block {
            block.session.close()?;
        }
        self.block = None;
        Ok(())
    }
}

/// Changes only the packet size and keeps all other settings.
fn set_mtu(interface: Interface, mtu: u16) -> io::Result<()> {
    let mut row = MIB_IPINTERFACE_ROW {
        Family: AF_INET,
        InterfaceLuid: NET_LUID_LH { Value: interface },
        ..Default::default()
    };
    // SAFETY: a writable row with the family and the interface.
    status(unsafe { GetIpInterfaceEntry(&mut row) })?;
    // Windows requires this for IPv4, whatever it reported.
    row.SitePrefixLength = 0;
    row.NlMtu = mtu.into();
    // SAFETY: the row that Windows filled above.
    status(unsafe { SetIpInterfaceEntry(&mut row) })
}

struct Block {
    adapter: Interface,
    dns: bool,
    filters: Vec<u64>,
    session: FilterSession,
}

impl Block {
    /// All filters start to work at the same moment, or none do.
    fn new(adapter: Interface, dns: bool) -> io::Result<Self> {
        let session = FilterSession::open()?;
        // SAFETY: a live session. If anything fails, closing it ends the
        // transaction without effect.
        status(unsafe { FwpmTransactionBegin0(session.0, 0) })?;
        let sublayer = FWPM_SUBLAYER0 {
            subLayerKey: rows::SUBLAYER,
            displayData: rows::name(),
            weight: u16::MAX,
            ..Default::default()
        };
        // SAFETY: a live session and a completely filled structure.
        status(unsafe { FwpmSubLayerAdd0(session.0, &sublayer, null_mut()) })?;
        let mut added = Vec::new();
        for rule in filters::rules(dns) {
            let (mut luid, mut network, mut id) = (adapter, FWP_V6_ADDR_AND_MASK::default(), 0);
            let mut conditions = rows::conditions(&rule, &raw mut luid, &raw mut network);
            let filter = rows::filter(&rule, &mut conditions);
            // SAFETY: a live session, and a filter whose conditions point to
            // the variables above, which outlive the call.
            status(unsafe { FwpmFilterAdd0(session.0, &filter, null_mut(), &mut id) })?;
            added.push(id);
        }
        // SAFETY: a live session with an open transaction.
        status(unsafe { FwpmTransactionCommit0(session.0) })?;
        Ok(Self {
            adapter,
            dns,
            filters: added,
            session,
        })
    }
}

/// Windows removes everything that was added in this session when it is closed
/// or when the process ends, for whatever reason.
struct FilterSession(HANDLE);

// SAFETY: the handle belongs to the process, not to a thread.
unsafe impl Send for FilterSession {}

impl FilterSession {
    fn open() -> io::Result<Self> {
        let session = FWPM_SESSION0 {
            displayData: rows::name(),
            flags: FWPM_SESSION_FLAG_DYNAMIC,
            ..Default::default()
        };
        let mut handle = null_mut();
        // SAFETY: a filled structure and a writable handle. The local computer
        // and the current user are the defaults.
        status(unsafe {
            FwpmEngineOpen0(
                null(),
                RPC_C_AUTHN_DEFAULT as u32,
                null(),
                &session,
                &mut handle,
            )
        })?;
        Ok(Self(handle))
    }

    fn has(&self, filters: &[u64]) -> io::Result<bool> {
        for id in filters {
            let mut filter = null_mut();
            // SAFETY: a live session and a writable pointer.
            match unsafe { FwpmFilterGetById0(self.0, *id, &mut filter) } {
                FILTER_NOT_FOUND => return Ok(false),
                code => status(code)?,
            }
            // SAFETY: allocated by the successful call above, freed once.
            unsafe { FwpmFreeMemory0((&raw mut filter).cast()) };
        }
        Ok(true)
    }

    fn close(&mut self) -> io::Result<()> {
        if !self.0.is_null() {
            // SAFETY: a live session, forgotten as soon as it is closed.
            status(unsafe { FwpmEngineClose0(self.0) })?;
            self.0 = null_mut();
        }
        Ok(())
    }
}

impl Drop for FilterSession {
    fn drop(&mut self) {
        // Windows closes it at the latest when the process ends.
        let _ = self.close();
    }
}
