//! Read-only questions to Windows. Nothing here changes the system.
use crate::guard::{ADAPTER_NAME, DriverPackage, Surroundings};
use std::{
    ffi::OsString,
    io,
    os::windows::ffi::OsStringExt,
    path::{Component, PathBuf, Prefix},
    ptr::{null, null_mut},
    time::UNIX_EPOCH,
};
use windows_sys::{
    Win32::{
        Devices::DeviceAndDriverInstallation::*,
        Foundation::{ERROR_INVALID_DATA, ERROR_INVALID_PARAMETER, ERROR_NO_MORE_ITEMS, MAX_PATH},
        NetworkManagement::{
            IpHelper::{
                ConvertInterfaceAliasToLuid, ConvertInterfaceLuidToGuid, FreeMibTable, GetIfTable2,
                MIB_IF_TABLE2,
            },
            Ndis::NET_LUID_LH,
        },
        System::{Com::CoTaskMemFree, SystemInformation::GetSystemDirectoryW},
        UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath},
    },
    core::GUID,
};

impl Surroundings {
    pub fn read() -> io::Result<Self> {
        Ok(Self {
            name_owner: interface_named(ADAPTER_NAME)?,
            interfaces: interfaces()?,
            wintun_devices: wintun_devices()?,
            driver_packages: driver_packages()?,
        })
    }
}

pub(crate) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub(crate) fn text(units: &[u16]) -> String {
    let end = units.iter().position(|n| *n == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

pub(crate) fn guid_value(guid: &GUID) -> u128 {
    let tail = u64::from_be_bytes(guid.data4);
    u128::from(guid.data1) << 96
        | u128::from(guid.data2) << 80
        | u128::from(guid.data3) << 64
        | u128::from(tail)
}

pub(crate) fn status(code: u32) -> io::Result<()> {
    match code {
        0 => Ok(()),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

/// Wintun finds the interface to rename with the same two functions.
fn interface_named(name: &str) -> io::Result<Option<u128>> {
    let name = wide(name);
    let mut luid = NET_LUID_LH::default();
    let mut guid = GUID::from_u128(0);
    // SAFETY: a terminated string and a writable LUID.
    match unsafe { ConvertInterfaceAliasToLuid(name.as_ptr(), &mut luid) } {
        // The answer for a name that no interface has. Our pointers are valid.
        ERROR_INVALID_PARAMETER => return Ok(None),
        code => status(code)?,
    }
    // SAFETY: the LUID from above and a writable GUID.
    status(unsafe { ConvertInterfaceLuidToGuid(&luid, &mut guid) })?;
    Ok(Some(guid_value(&guid)))
}

/// GUIDs of all interfaces that exist now.
pub(super) fn interfaces() -> io::Result<Vec<u128>> {
    let mut table: *mut MIB_IF_TABLE2 = null_mut();
    // SAFETY: Windows allocates the table; it is freed below.
    status(unsafe { GetIfTable2(&mut table) })?;
    // SAFETY: a successful call returns NumEntries rows after the header. The
    // GUIDs are copied before the table is freed exactly once.
    unsafe {
        let rows = std::slice::from_raw_parts(
            (&raw const (*table).Table).cast(),
            (*table).NumEntries as usize,
        );
        let guids = rows
            .iter()
            .map(
                |row: &windows_sys::Win32::NetworkManagement::IpHelper::MIB_IF_ROW2| {
                    guid_value(&row.InterfaceGuid)
                },
            )
            .collect();
        FreeMibTable(table.cast());
        Ok(guids)
    }
}

struct Devices(HDEVINFO);

impl Drop for Devices {
    fn drop(&mut self) {
        // SAFETY: the only owner of this list. It exists in memory only.
        unsafe { SetupDiDestroyDeviceInfoList(self.0) };
    }
}

/// Network devices that belong to Wintun: current ones (`SWD\WINTUN`) and
/// old-style ones, which only their hardware ID reveals.
fn wintun_devices() -> io::Result<Vec<String>> {
    // SAFETY: a static class GUID. No flags: absent devices are included.
    let list = unsafe { SetupDiGetClassDevsW(&GUID_DEVCLASS_NET, null(), null_mut(), 0) };
    if list == -1 {
        return Err(io::Error::last_os_error());
    }
    let list = Devices(list);
    let mut found = Vec::new();
    for index in 0.. {
        let mut device = SP_DEVINFO_DATA {
            cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        // SAFETY: a live list and a writable record with its size set.
        if unsafe { SetupDiEnumDeviceInfo(list.0, index, &mut device) } == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_NO_MORE_ITEMS as i32) {
                break;
            }
            return Err(error);
        }
        let mut id = [0u16; 512];
        // SAFETY: a live list and record, and a buffer of the given length.
        let ok = unsafe {
            SetupDiGetDeviceInstanceIdW(
                list.0,
                &device,
                id.as_mut_ptr(),
                id.len() as u32,
                null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let id = text(&id);
        if id.to_ascii_uppercase().starts_with(r"SWD\WINTUN\") || has_wintun_id(&list, &device)? {
            found.push(id);
        }
    }
    Ok(found)
}

fn has_wintun_id(list: &Devices, device: &SP_DEVINFO_DATA) -> io::Result<bool> {
    let mut ids = [0u16; 2048];
    // SAFETY: a live list and record, and a buffer of the given size in bytes.
    let ok = unsafe {
        SetupDiGetDeviceRegistryPropertyW(
            list.0,
            device,
            SPDRP_HARDWAREID,
            null_mut(),
            ids.as_mut_ptr().cast(),
            size_of_val(&ids) as u32,
            null_mut(),
        )
    };
    if ok == 0 {
        let error = io::Error::last_os_error();
        // The device has no hardware ID.
        return match error.raw_os_error() {
            Some(code) if code == ERROR_INVALID_DATA as i32 => Ok(false),
            _ => Err(error),
        };
    }
    Ok(ids
        .split(|unit| *unit == 0)
        .any(|id| String::from_utf16_lossy(id).eq_ignore_ascii_case("wintun")))
}

/// The folder name contains a hash of the package, so it identifies it.
fn driver_packages() -> io::Result<Vec<DriverPackage>> {
    let mut path = [0u16; MAX_PATH as usize];
    // SAFETY: a writable buffer of the given length.
    let length = unsafe { GetSystemDirectoryW(path.as_mut_ptr(), MAX_PATH) } as usize;
    if length == 0 || length >= path.len() {
        return Err(io::Error::other("cannot find the system folder"));
    }
    let store =
        PathBuf::from(OsString::from_wide(&path[..length])).join(r"DriverStore\FileRepository");
    let mut found = Vec::new();
    for entry in store.read_dir()? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.to_ascii_lowercase().starts_with("wintun") {
            let created = entry.metadata()?.created()?;
            let created = created
                .duration_since(UNIX_EPOCH)
                .map_err(io::Error::other)?;
            found.push(DriverPackage {
                name,
                created: created.as_secs(),
            });
        }
    }
    Ok(found)
}

/// `Program Files` can be on any local drive.
pub(super) fn program_files() -> io::Result<PathBuf> {
    let mut raw = null_mut();
    // SAFETY: a static folder ID and a writable pointer. The current user's
    // token is not involved in this machine-wide folder.
    let result = unsafe { SHGetKnownFolderPath(&FOLDERID_ProgramFiles, 0, null_mut(), &mut raw) };
    let path = if result == 0 {
        // SAFETY: success returns a terminated string, valid until freed.
        unsafe {
            let length = (0..).take_while(|i| *raw.add(*i) != 0).count();
            PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(raw, length)))
        }
    } else {
        PathBuf::new()
    };
    // SAFETY: Windows asks for this call after success and failure alike.
    unsafe { CoTaskMemFree(raw.cast()) };
    let local = matches!(path.components().next(), Some(Component::Prefix(prefix))
        if matches!(prefix.kind(), Prefix::Disk(_)));
    if !local || !path.is_absolute() {
        return Err(io::Error::other("no usable Program Files folder"));
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_answers_every_question() {
        let found = Surroundings::read().unwrap();
        println!(
            "Wintun: {} devices, {} driver packages",
            found.wintun_devices.len(),
            found.driver_packages.len()
        );
        assert!(!found.interfaces.is_empty());
        assert_eq!(
            interface_named("MultiLink test: no such name").unwrap(),
            None
        );
    }

    #[test]
    fn an_existing_interface_is_found_by_its_name() {
        // Windows always has this software loopback interface.
        let mut luid = NET_LUID_LH::default();
        let mut alias = [0u16; 257];
        // SAFETY: interface 1, a writable LUID and a buffer with its length.
        unsafe {
            use windows_sys::Win32::NetworkManagement::IpHelper::*;
            assert_eq!(ConvertInterfaceIndexToLuid(1, &mut luid), 0);
            assert_eq!(
                ConvertInterfaceLuidToAlias(&luid, alias.as_mut_ptr(), alias.len()),
                0
            );
        }
        let guid = interface_named(&text(&alias)).unwrap().unwrap();
        assert!(interfaces().unwrap().contains(&guid));
    }

    #[test]
    fn program_files_is_a_real_local_folder() {
        assert!(program_files().unwrap().is_dir());
    }

    #[test]
    fn guids_keep_their_value() {
        let value = 0x0123_4567_89AB_CDEF_0123_4567_89AB_CDEF;
        assert_eq!(guid_value(&GUID::from_u128(value)), value);
    }
}
