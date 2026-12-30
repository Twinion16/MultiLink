//! The network settings of this computer, as Windows reports them. This part
//! only reads.
#[cfg(test)]
mod tests;

#[cfg(any(test, feature = "network-writer"))]
mod rows;
#[cfg(all(feature = "network-writer", not(test)))]
mod writer;
#[cfg(all(feature = "network-writer", not(test)))]
pub use writer::Writer;

use crate::{
    apply::{
        Origin,
        network::{Action, Found, Os},
    },
    plan::{Interface, Key, Snapshot, Value},
    system::{guid_value, status, text},
};
use std::{io, net::Ipv4Addr, ptr::null_mut};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NOT_FOUND},
        NetworkManagement::{
            IpHelper::*,
            Ndis::{IfOperStatusNotPresent, NET_LUID_LH},
        },
        Networking::WinSock::{AF_INET, SOCKADDR_INET},
        System::{
            Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW},
            SystemInformation::GetTickCount64,
        },
    },
    core::{GUID, w},
};

/// The network settings of this computer.
pub struct Windows {
    boot: Option<u32>,
}

impl Windows {
    pub fn new() -> Self {
        Self {
            boot: boot_number(),
        }
    }

    /// IPv4 addresses, packet sizes, routes and DNS servers of all interfaces.
    /// Interfaces with an unlimited packet size have no entry for it. Windows
    /// can change something meanwhile, so the session checks each value again.
    pub fn snapshot(&self) -> io::Result<Snapshot> {
        let mut all = Snapshot::new();
        for (interface, mtu) in packet_sizes()? {
            if let Ok(mtu) = u16::try_from(mtu) {
                all.insert(Key::Mtu(interface), Value::Mtu(mtu));
            }
            if let Some(servers) = dns(interface)? {
                all.insert(Key::Dns(interface), servers);
            }
        }
        all.extend(addresses()?);
        for (key, found) in routes()? {
            all.insert(key, found.value);
        }
        Ok(all)
    }
}

impl Default for Windows {
    fn default() -> Self {
        Self::new()
    }
}

impl Os for Windows {
    fn find(&self, key: Key) -> io::Result<Option<Found>> {
        let value = match key {
            Key::Route(..) => {
                return Ok(routes()?
                    .into_iter()
                    .find_map(|(found, route)| (found == key).then_some(route)));
            }
            Key::Address(..) => addresses()?
                .into_iter()
                .find_map(|(found, value)| (found == key).then_some(value)),
            Key::Mtu(interface) => {
                let size = packet_sizes()?
                    .into_iter()
                    .find_map(|(found, mtu)| (found == interface).then_some(mtu));
                size.map(|mtu| u16::try_from(mtu).map(Value::Mtu))
                    .transpose()
                    .map_err(|_| io::Error::other("the packet size is unlimited"))?
            }
            Key::Dns(interface) => dns(interface)?,
            // The block ends with the process that made it.
            Key::BlockIpv6(_) => None,
        };
        Ok(value.map(|value| Found { value, age: None }))
    }

    fn origin(&self, key: Key) -> io::Result<Origin> {
        Ok(Origin {
            interface: guid_value(&guid(key.interface())?),
            boot: self.boot,
            // SAFETY: no arguments, cannot fail.
            uptime: unsafe { GetTickCount64() } / 1000,
        })
    }

    /// Windows can keep the name and GUID of an unplugged adapter, so they
    /// prove nothing. It must say that the device is not there.
    fn present(&self, interface: Interface) -> io::Result<bool> {
        let mut row = MIB_IF_ROW2 {
            InterfaceLuid: NET_LUID_LH { Value: interface },
            ..Default::default()
        };
        // SAFETY: a writable row that names the interface.
        let device = match unsafe { GetIfEntry2(&mut row) } {
            ERROR_FILE_NOT_FOUND => false,
            code => {
                status(code)?;
                row.OperStatus != IfOperStatusNotPresent
            }
        };
        let used = packet_sizes()?.iter().any(|(found, _)| *found == interface);
        presence(device, used)
    }

    fn act(&mut self, _: &Action) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "this version cannot change network settings",
        ))
    }
}

/// Whether an adapter is there, from its device and its use for IPv4. A missing
/// adapter that is in use is a contradiction and decides nothing.
fn presence(device: bool, used: bool) -> io::Result<bool> {
    match (device, used) {
        (false, true) => Err(io::Error::other(
            "Windows still uses an adapter that it reports as missing",
        )),
        _ => Ok(device),
    }
}

/// Windows counts its starts here. A computer without this number cannot
/// tell whether something was made before a restart.
fn boot_number() -> Option<u32> {
    let (mut number, mut size) = (0u32, size_of::<u32>() as u32);
    // SAFETY: static strings, a writable number and its size.
    let code = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(
                r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management\PrefetchParameters"
            ),
            w!("BootId"),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&raw mut number).cast(),
            &mut size,
        )
    };
    (code == 0).then_some(number)
}

fn guid(interface: Interface) -> io::Result<GUID> {
    let mut guid = GUID::from_u128(0);
    // SAFETY: a LUID by value and a writable GUID.
    status(unsafe { ConvertInterfaceLuidToGuid(&NET_LUID_LH { Value: interface }, &mut guid) })?;
    Ok(guid)
}

fn luid(luid: NET_LUID_LH) -> Interface {
    // SAFETY: both views of this union cover the same 64 bits.
    unsafe { luid.Value }
}

/// Copy a table that Windows allocated, and free it.
macro_rules! table {
    ($get:ident, $table:ty, $row:ty) => {{
        let mut table: *mut $table = null_mut();
        // SAFETY: Windows allocates the table; it is freed below.
        status(unsafe { $get(AF_INET, &mut table) })?;
        // SAFETY: a successful call returns NumEntries rows after the header.
        // They are plain data and are copied before the table is freed once.
        let rows: Vec<$row> = unsafe {
            let rows = std::slice::from_raw_parts(
                (&raw const (*table).Table).cast::<$row>(),
                (*table).NumEntries as usize,
            )
            .to_vec();
            FreeMibTable(table.cast());
            rows
        };
        rows
    }};
}

fn ipv4(address: &SOCKADDR_INET) -> io::Result<Ipv4Addr> {
    // SAFETY: every variant starts with the family; it decides which one is
    // valid. All bit patterns are valid addresses.
    unsafe {
        if address.si_family != AF_INET {
            return Err(io::Error::other("an IPv4 table has another address"));
        }
        Ok(u32::from_be(address.Ipv4.sin_addr.S_un.S_addr).into())
    }
}

fn packet_sizes() -> io::Result<Vec<(Interface, u32)>> {
    let rows = table!(
        GetIpInterfaceTable,
        MIB_IPINTERFACE_TABLE,
        MIB_IPINTERFACE_ROW
    );
    Ok(rows
        .iter()
        .map(|row| (luid(row.InterfaceLuid), row.NlMtu))
        .collect())
}

fn addresses() -> io::Result<Vec<(Key, Value)>> {
    let rows = table!(
        GetUnicastIpAddressTable,
        MIB_UNICASTIPADDRESS_TABLE,
        MIB_UNICASTIPADDRESS_ROW
    );
    rows.iter()
        .map(|row| {
            Ok((
                Key::Address(luid(row.InterfaceLuid), ipv4(&row.Address)?),
                Value::Prefix(row.OnLinkPrefixLength),
            ))
        })
        .collect()
}

fn routes() -> io::Result<Vec<(Key, Found)>> {
    let rows = table!(GetIpForwardTable2, MIB_IPFORWARD_TABLE2, MIB_IPFORWARD_ROW2);
    rows.iter()
        .map(|row| {
            Ok((
                Key::Route(
                    luid(row.InterfaceLuid),
                    ipv4(&row.DestinationPrefix.Prefix)?,
                    row.DestinationPrefix.PrefixLength,
                    ipv4(&row.NextHop)?,
                ),
                Found {
                    value: Value::Metric(row.Metric),
                    age: Some(row.Age.into()),
                },
            ))
        })
        .collect()
}

/// `None` if the interface has no DNS settings.
fn dns(interface: Interface) -> io::Result<Option<Value>> {
    let guid = match guid(interface) {
        // The interface is gone, and its settings with it.
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        other => other?,
    };
    let mut settings = DNS_INTERFACE_SETTINGS {
        Version: DNS_INTERFACE_SETTINGS_VERSION1,
        ..Default::default()
    };
    // SAFETY: a GUID by value and writable settings with their version.
    match unsafe { GetInterfaceDnsSettings(guid, &mut settings) } {
        ERROR_FILE_NOT_FOUND | ERROR_NOT_FOUND => return Ok(None),
        code => status(code)?,
    }
    let list = if settings.NameServer.is_null() {
        String::new()
    } else {
        // SAFETY: a terminated string, valid until the settings are freed.
        unsafe {
            let length = (0..)
                .take_while(|i| *settings.NameServer.add(*i) != 0)
                .count();
            text(std::slice::from_raw_parts(settings.NameServer, length))
        }
    };
    // SAFETY: filled by the successful call above and freed once.
    unsafe { FreeInterfaceDnsSettings(&mut settings) };
    servers(&list).map(Some)
}

/// Windows separates the servers with commas or spaces. None are listed if
/// the network assigns them.
fn servers(list: &str) -> io::Result<Value> {
    let servers = list
        .split([',', ' ', ';'])
        .filter(|server| !server.is_empty())
        .map(|server| server.parse())
        .collect::<Result<Vec<Ipv4Addr>, _>>()
        .map_err(|_| io::Error::other("Windows reports an unknown kind of DNS server"))?;
    Ok(match servers.is_empty() {
        true => Value::Automatic,
        false => Value::Servers(servers),
    })
}
