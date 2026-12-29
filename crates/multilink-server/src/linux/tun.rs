//! A layer 3 tunnel device. It disappears when it is dropped.
//!
//! The kernel interface consists of `ioctl` calls with an `ifreq` structure,
//! so this is the only module with unsafe code.
#![allow(unsafe_code)]

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::mem;
use std::net::{Ipv4Addr, UdpSocket};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
use std::os::unix::fs::OpenOptionsExt;

use multilink_engine::PacketDevice;
use nix::libc::{self, c_int, c_short, ifreq, sockaddr_in};

use crate::config::Tunnel;

// linux/if_tun.h: _IOW('T', 202, int). It takes an ifreq in spite of the "int".
nix::ioctl_write_ptr_bad!(tun_set_iff, 0x4004_54ca, ifreq);
nix::ioctl_write_ptr_bad!(set_address, libc::SIOCSIFADDR, ifreq);
nix::ioctl_write_ptr_bad!(set_netmask, libc::SIOCSIFNETMASK, ifreq);
nix::ioctl_write_ptr_bad!(set_mtu, libc::SIOCSIFMTU, ifreq);
nix::ioctl_write_ptr_bad!(set_flags, libc::SIOCSIFFLAGS, ifreq);

/// Largest IPv4 packet.
const MAX_PACKET: usize = 65_535;
/// Refuse a device that another program already uses.
const IFF_TUN_EXCL: c_int = 0x8000;

#[derive(Debug)]
pub struct Tun {
    /// `None` after the shutdown.
    file: Option<File>,
    mtu: u16,
    buffer: Vec<u8>,
}

impl Tun {
    /// Create the device, give it its address and switch it on.
    pub fn create(tunnel: &Tunnel) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open("/dev/net/tun")?;
        let name = &tunnel.interface;
        let mut request = named(name)?;
        request.ifr_ifru.ifru_flags = (libc::IFF_TUN | libc::IFF_NO_PI | IFF_TUN_EXCL) as c_short;
        // SAFETY: the descriptor is open and the request is a complete ifreq.
        unsafe { tun_set_iff(file.as_raw_fd(), &request) }?;

        // Interfaces are configured through any socket.
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        let fd = socket.as_raw_fd();
        // SAFETY: as above; every call gets an ifreq with the field it reads.
        unsafe {
            set_address(fd, &with_address(name, tunnel.address)?)?;
            set_netmask(fd, &with_address(name, tunnel.netmask())?)?;
            let mut request = named(name)?;
            request.ifr_ifru.ifru_mtu = c_int::from(tunnel.mtu);
            set_mtu(fd, &request)?;
            let mut request = named(name)?;
            request.ifr_ifru.ifru_flags = (libc::IFF_UP | libc::IFF_RUNNING) as c_short;
            set_flags(fd, &request)?;
        }
        Ok(Self {
            file: Some(file),
            mtu: tunnel.mtu,
            buffer: vec![0; MAX_PACKET],
        })
    }

    /// Becomes readable when a packet is waiting.
    pub fn wait_fd(&self) -> io::Result<BorrowedFd<'_>> {
        Ok(open(&self.file)?.as_fd())
    }
}

impl PacketDevice for Tun {
    fn read_packet(&mut self) -> io::Result<Vec<u8>> {
        let mut file = open(&self.file)?;
        loop {
            match file.read(&mut self.buffer) {
                Ok(len) => return Ok(self.buffer[..len].to_vec()),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(gone(error)),
            }
        }
    }

    fn write_packet(&mut self, packet: &[u8]) -> io::Result<()> {
        open(&self.file)?.write(packet).map(|_| ()).map_err(gone)
    }

    fn mtu(&self) -> u16 {
        self.mtu
    }

    /// Closing the file removes the interface with its address and routes.
    fn shutdown(&mut self) -> io::Result<()> {
        self.file = None;
        Ok(())
    }
}

fn open(file: &Option<File>) -> io::Result<&File> {
    file.as_ref()
        .ok_or_else(|| io::ErrorKind::BrokenPipe.into())
}

/// The kernel reports EBADFD once somebody has deleted the interface.
fn gone(error: io::Error) -> io::Error {
    if error.raw_os_error() == Some(libc::EBADFD) {
        return io::Error::new(io::ErrorKind::BrokenPipe, error);
    }
    error
}

fn named(name: &str) -> io::Result<ifreq> {
    // SAFETY: ifreq consists of integers and unions of them.
    let mut request: ifreq = unsafe { mem::zeroed() };
    // The last byte stays zero: the name is a C string.
    if name.is_empty() || name.len() >= request.ifr_name.len() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    for (target, byte) in request.ifr_name.iter_mut().zip(name.bytes()) {
        *target = byte as libc::c_char;
    }
    Ok(request)
}

fn with_address(name: &str, address: Ipv4Addr) -> io::Result<ifreq> {
    let mut request = named(name)?;
    // SAFETY: sockaddr_in consists of integers.
    let mut socket_address: sockaddr_in = unsafe { mem::zeroed() };
    socket_address.sin_family = libc::AF_INET as libc::sa_family_t;
    socket_address.sin_addr.s_addr = u32::from(address).to_be();
    // SAFETY: both types have the same size and exist to be converted.
    request.ifr_ifru.ifru_addr =
        unsafe { mem::transmute::<sockaddr_in, libc::sockaddr>(socket_address) };
    Ok(request)
}
