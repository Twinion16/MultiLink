//! The only owner of the DLL, adapter, ring and packet pointers.
//! ABI: https://git.zx2c4.com/wintun/plain/api/wintun.h?h=0.14.1
use super::image::Module;
use std::{
    ffi::c_void,
    io,
    os::windows::io::BorrowedHandle,
    ptr::{NonNull, copy_nonoverlapping},
};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_HANDLE_EOF, ERROR_NO_MORE_ITEMS, HANDLE},
        NetworkManagement::{
            IpHelper::{GetIpInterfaceEntry, MIB_IPINTERFACE_ROW},
            Ndis::NET_LUID_LH,
        },
        Networking::WinSock::AF_INET,
        System::LibraryLoader::GetProcAddress,
    },
    core::GUID,
};

type Raw = *mut c_void;
type Close = unsafe extern "system" fn(Raw);
type SendPacket = unsafe extern "system" fn(Raw, *const u8);

struct Api {
    create: unsafe extern "system" fn(*const u16, *const u16, *const GUID) -> Raw,
    close: Close,
    luid: unsafe extern "system" fn(Raw, *mut NET_LUID_LH),
    start: unsafe extern "system" fn(Raw, u32) -> Raw,
    end: Close,
    event: unsafe extern "system" fn(Raw) -> HANDLE,
    receive: unsafe extern "system" fn(Raw, *mut u32) -> *mut u8,
    release: SendPacket,
    allocate: unsafe extern "system" fn(Raw, u32) -> *mut u8,
    send: SendPacket,
    _module: Module,
}

impl Api {
    fn load() -> io::Result<Self> {
        let module = Module::load()?;
        macro_rules! export {
            ($name:literal, $ty:ty) => {{
                // SAFETY: pinned module, static NUL-terminated ASCII name.
                // Each target signature below follows wintun.h exactly.
                let address =
                    unsafe { GetProcAddress(module.0, concat!("Wintun", $name, "\0").as_ptr()) }
                        .ok_or_else(io::Error::last_os_error)?;
                // SAFETY: same-sized Windows function pointers. Api owns
                // the module for the lifetime of every call.
                unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(address) }
            }};
        }
        Ok(Self {
            create: export!(
                "CreateAdapter",
                unsafe extern "system" fn(*const u16, *const u16, *const GUID) -> Raw
            ),
            close: export!("CloseAdapter", Close),
            luid: export!(
                "GetAdapterLUID",
                unsafe extern "system" fn(Raw, *mut NET_LUID_LH)
            ),
            start: export!("StartSession", unsafe extern "system" fn(Raw, u32) -> Raw),
            end: export!("EndSession", Close),
            event: export!("GetReadWaitEvent", unsafe extern "system" fn(Raw) -> HANDLE),
            receive: export!(
                "ReceivePacket",
                unsafe extern "system" fn(Raw, *mut u32) -> *mut u8
            ),
            release: export!("ReleaseReceivePacket", SendPacket),
            allocate: export!(
                "AllocateSendPacket",
                unsafe extern "system" fn(Raw, u32) -> *mut u8
            ),
            send: export!("SendPacket", SendPacket),
            _module: module,
        })
    }
}

pub(super) struct Adapter {
    api: Api,
    handle: NonNull<c_void>,
}

// SAFETY: Wintun handles are process-scoped. Ownership moves with the DLL
// reference. No alias is exposed, and all packet operations require &mut.
unsafe impl Send for Adapter {}

impl Adapter {
    pub(super) fn create(guid: u128) -> io::Result<Self> {
        if guid == 0 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let api = Api::load()?;
        let id = GUID::from_u128(guid);
        // SAFETY: static terminated strings and a valid GUID for the
        // duration of the synchronous call. Only newly created adapters.
        let raw = unsafe {
            (api.create)(
                windows_sys::core::w!("MultiLink"),
                windows_sys::core::w!("MultiLink"),
                &id,
            )
        };
        Ok(Self {
            api,
            handle: NonNull::new(raw).ok_or_else(io::Error::last_os_error)?,
        })
    }

    fn luid(&self) -> NET_LUID_LH {
        let mut luid = NET_LUID_LH::default();
        // SAFETY: adapter is open and output storage is correctly aligned.
        unsafe { (self.api.luid)(self.handle.as_ptr(), &mut luid) };
        luid
    }

    pub(super) fn interface(&self) -> u64 {
        // SAFETY: WintunGetAdapterLUID populated the 64-bit union.
        unsafe { self.luid().Value }
    }

    pub(super) fn mtu(&self) -> io::Result<u16> {
        let mut row = MIB_IPINTERFACE_ROW {
            Family: AF_INET,
            InterfaceLuid: self.luid(),
            ..Default::default()
        };
        // SAFETY: initialized row with IPv4 family and adapter LUID.
        let status = unsafe { GetIpInterfaceEntry(&mut row) };
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        u16::try_from(row.NlMtu)
            .ok()
            .filter(|n| *n >= 576)
            .ok_or_else(|| io::Error::other("unusable interface MTU"))
    }

    pub(super) fn start(self) -> io::Result<Session> {
        // SAFETY: live adapter and power-of-two capacity in the API range.
        let raw = unsafe { (self.api.start)(self.handle.as_ptr(), 4 * 1024 * 1024) };
        Ok(Session {
            handle: NonNull::new(raw).ok_or_else(io::Error::last_os_error)?,
            adapter: self,
        })
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        // SAFETY: sole adapter reference, after any session has ended.
        unsafe { (self.api.close)(self.handle.as_ptr()) };
    }
}

pub(super) struct Session {
    handle: NonNull<c_void>,
    pub(super) adapter: Adapter,
}

// SAFETY: single movable owner as for Adapter. Borrowed event lifetimes
// exclude ending the session during wait. Ring pointers never escape.
unsafe impl Send for Session {}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: one end per successful start, before adapter/module drop.
        unsafe { (self.adapter.api.end)(self.handle.as_ptr()) };
    }
}

impl Session {
    pub fn event(&self) -> io::Result<BorrowedHandle<'_>> {
        // SAFETY: session owns the event. Never close it or reset it.
        let raw = unsafe { (self.adapter.api.event)(self.handle.as_ptr()) };
        if raw.is_null() {
            return Err(io::Error::other("missing Wintun event"));
        }
        // SAFETY: borrow tied to the live session.
        Ok(unsafe { BorrowedHandle::borrow_raw(raw) })
    }

    pub fn receive(&mut self) -> io::Result<Vec<u8>> {
        let mut size = 0u32;
        let api = &self.adapter.api;
        let session = self.handle.as_ptr();
        // SAFETY: unique session owner and valid writable size.
        let packet = unsafe { (api.receive)(session, &mut size) };
        if packet.is_null() {
            return Err(driver_error(ERROR_NO_MORE_ITEMS));
        }
        // SAFETY: the verified driver owns size initialized bytes until
        // release. Copy into private storage. Always release exactly once,
        // including when the length reported by the driver is invalid.
        unsafe {
            let result = if size == 0 || size > 65535 {
                Err(io::ErrorKind::InvalidData.into())
            } else {
                Ok(std::slice::from_raw_parts(packet, size as usize).to_vec())
            };
            (api.release)(session, packet);
            result
        }
    }

    pub fn inject(&mut self, packet: &[u8]) -> io::Result<()> {
        let size = u16::try_from(packet.len()).map_err(|_| io::ErrorKind::InvalidInput)?;
        let api = &self.adapter.api;
        let session = self.handle.as_ptr();
        // SAFETY: live session. Caller validated the full packet before
        // reserving space. A reservation must always be submitted.
        let slot = unsafe { (api.allocate)(session, u32::from(size)) };
        if slot.is_null() {
            return Err(driver_error(ERROR_BUFFER_OVERFLOW));
        }
        // SAFETY: new exclusive slot exactly packet.len() bytes long.
        // Input lives in separate caller memory. Send consumes the slot.
        unsafe {
            copy_nonoverlapping(packet.as_ptr(), slot, packet.len());
            (api.send)(session, slot);
        }
        Ok(())
    }
}

fn driver_error(full_or_empty: u32) -> io::Error {
    let e = io::Error::last_os_error();
    match e.raw_os_error().map(|n| n as u32) {
        Some(n) if n == full_or_empty => io::ErrorKind::WouldBlock.into(),
        Some(ERROR_HANDLE_EOF) => io::ErrorKind::BrokenPipe.into(),
        // ERROR_INVALID_DATA here is ring corruption, not a bad IP packet.
        _ => io::Error::other(e),
    }
}
