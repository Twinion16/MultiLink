//! The only owner of the DLL, adapter, ring and packet pointers.
//! ABI: https://git.zx2c4.com/wintun/plain/api/wintun.h?h=0.14.1
use super::image;
use crate::{
    PrivateFolder,
    guard::{Creation, Surroundings, confirm_removed, create_adapter},
    system,
};
use std::{
    ffi::c_void,
    io,
    os::windows::io::BorrowedHandle,
    ptr::{NonNull, copy_nonoverlapping},
    time::{SystemTime, UNIX_EPOCH},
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

// The only types with a layout that cross the interface, as wintun.h and the
// Windows headers define them. Everything else is a pointer or a DWORD.
const _: () = {
    assert!(size_of::<GUID>() == 16 && align_of::<GUID>() == 4);
    assert!(std::mem::offset_of!(GUID, data4) == 8);
    assert!(size_of::<NET_LUID_LH>() == 8 && align_of::<NET_LUID_LH>() == 8);
    assert!(size_of::<HANDLE>() == 8 && size_of::<Raw>() == 8);
    assert!(size_of::<Option<Close>>() == size_of::<Raw>());
    // WINTUN_MIN_RING_CAPACITY and WINTUN_MAX_RING_CAPACITY
    assert!(RING_CAPACITY.is_power_of_two());
    assert!(RING_CAPACITY >= 0x20000 && RING_CAPACITY <= 0x4000000);
    // The image stays loaded, so nothing may unload it with the table.
    assert!(!std::mem::needs_drop::<Api>());
};

const RING_CAPACITY: u32 = 4 * 1024 * 1024;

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
}

impl Api {
    fn load(image: image::Verified) -> io::Result<Self> {
        let module = image.load()?;
        macro_rules! export {
            ($name:literal, $ty:ty) => {{
                // SAFETY: pinned module, static NUL-terminated ASCII name.
                // Each target signature below follows wintun.h exactly.
                let address =
                    unsafe { GetProcAddress(module, concat!("Wintun", $name, "\0").as_ptr()) }
                        .ok_or_else(io::Error::last_os_error)?;
                // SAFETY: same-sized Windows function pointers. The module
                // stays loaded until the process ends.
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
        })
    }
}

pub(super) struct Adapter {
    /// Boxed so that an error can hand the adapter back cheaply.
    api: Box<Api>,
    handle: NonNull<c_void>,
    guid: u128,
}

// SAFETY: Wintun handles are process-scoped. The DLL stays
// loaded. No alias is exposed, and all packet operations require &mut.
unsafe impl Send for Adapter {}

struct Wintun<'a> {
    guid: u128,
    warn: &'a mut dyn FnMut(&str),
}

impl Creation for Wintun<'_> {
    type Image = image::Verified;
    type Library = Box<Api>;
    type Adapter = Adapter;

    fn now(&self) -> io::Result<u64> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        Ok(now.map_err(io::Error::other)?.as_secs())
    }

    fn look(&mut self) -> io::Result<Surroundings> {
        Surroundings::read()
    }

    fn verify(&mut self) -> io::Result<(image::Verified, Option<&'static str>)> {
        image::verify()
    }

    fn warn(&mut self, message: &str) {
        (self.warn)(message);
    }

    fn load(&mut self, image: image::Verified) -> io::Result<Box<Api>> {
        Api::load(image).map(Box::new)
    }

    fn create(&mut self, api: Box<Api>) -> io::Result<Adapter> {
        let id = GUID::from_u128(self.guid);
        // SAFETY: static terminated strings and a valid GUID for the
        // duration of the synchronous call. Only new adapters.
        let raw = unsafe {
            (api.create)(
                windows_sys::core::w!("MultiLink"),
                windows_sys::core::w!("MultiLink"),
                &id,
            )
        };
        Ok(Adapter {
            api,
            handle: NonNull::new(raw).ok_or_else(io::Error::last_os_error)?,
            guid: self.guid,
        })
    }
}

impl Adapter {
    /// See [`create_adapter`] for the order and the small gap that remains.
    pub(super) fn create(
        guid: u128,
        journal: &PrivateFolder,
        warn: &mut dyn FnMut(&str),
    ) -> io::Result<Self> {
        create_adapter(&mut Wintun { guid, warn }, guid, journal)
    }

    /// Close the adapter and check that Windows removed it.
    pub(super) fn close(self) -> io::Result<()> {
        let guid = self.guid;
        drop(self);
        confirm_removed(
            || Ok(system::interfaces()?.contains(&guid)),
            || std::thread::sleep(std::time::Duration::from_millis(100)),
        )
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

    /// A failure returns the adapter, which stays open.
    pub(super) fn start(self) -> Result<Session, (Self, io::Error)> {
        // SAFETY: live adapter and power-of-two capacity in the API range.
        let raw = unsafe { (self.api.start)(self.handle.as_ptr(), RING_CAPACITY) };
        match NonNull::new(raw) {
            Some(handle) => Ok(Session {
                running: Running {
                    handle,
                    end: self.api.end,
                },
                adapter: self,
            }),
            None => {
                let error = io::Error::last_os_error();
                Err((self, error))
            }
        }
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        // SAFETY: sole adapter reference, after any session has ended.
        unsafe { (self.api.close)(self.handle.as_ptr()) };
    }
}

struct Running {
    handle: NonNull<c_void>,
    end: Close,
}

impl Drop for Running {
    fn drop(&mut self) {
        // SAFETY: one end per successful start, before the adapter closes.
        unsafe { (self.end)(self.handle.as_ptr()) };
    }
}

pub(super) struct Session {
    /// Declared first: the session must end before the adapter closes.
    running: Running,
    pub(super) adapter: Adapter,
}

// SAFETY: single movable owner as for Adapter. Borrowed event lifetimes
// exclude ending the session during wait. Ring pointers never escape.
unsafe impl Send for Session {}

impl Session {
    /// End the session, close the adapter and check that it is gone.
    pub fn close(self) -> io::Result<()> {
        drop(self.running);
        self.adapter.close()
    }

    pub fn event(&self) -> io::Result<BorrowedHandle<'_>> {
        // SAFETY: session owns the event. Never close it or reset it.
        let raw = unsafe { (self.adapter.api.event)(self.running.handle.as_ptr()) };
        if raw.is_null() {
            return Err(io::Error::other("missing Wintun event"));
        }
        // SAFETY: borrow tied to the live session.
        Ok(unsafe { BorrowedHandle::borrow_raw(raw) })
    }

    pub fn receive(&mut self) -> io::Result<Vec<u8>> {
        let mut size = 0u32;
        let api = &self.adapter.api;
        let session = self.running.handle.as_ptr();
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
        let session = self.running.handle.as_ptr();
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
