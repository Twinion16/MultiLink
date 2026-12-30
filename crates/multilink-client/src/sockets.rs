//! One UDP socket per network.

use std::io;
use std::net::UdpSocket;

use crate::networks::Link;

/// A socket that sends and receives over this network only.
pub(crate) fn bind(link: &Link) -> io::Result<UdpSocket> {
    let socket = UdpSocket::bind((link.address, 0))?;
    #[cfg(windows)]
    windows::configure(&socket, link.if_index)?;
    Ok(socket)
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows {
    use std::io;
    use std::net::UdpSocket;
    use std::os::windows::io::AsRawSocket;

    use windows_sys::Win32::Networking::WinSock::{
        IP_UNICAST_IF, IPPROTO_IP, SO_RCVBUF, SOCKET, SOL_SOCKET, setsockopt,
    };

    /// Room for bursts while the loop does something else, as on the server.
    const RECEIVE_BUFFER_BYTES: u32 = 4 << 20;

    pub(super) fn configure(socket: &UdpSocket, if_index: u32) -> io::Result<()> {
        // The address alone is not enough: Windows would still choose the
        // adapter by its routes. IPv4 wants the index in network byte order.
        set(socket, IPPROTO_IP, IP_UNICAST_IF, if_index.to_be_bytes())?;
        let bytes = RECEIVE_BUFFER_BYTES.to_ne_bytes();
        set(socket, SOL_SOCKET, SO_RCVBUF, bytes)
    }

    fn set(socket: &UdpSocket, level: i32, option: i32, value: [u8; 4]) -> io::Result<()> {
        let raw = socket.as_raw_socket() as SOCKET;
        // SAFETY: an open socket, and a value that lives through the call.
        let result = unsafe { setsockopt(raw, level, option, value.as_ptr(), value.len() as i32) };
        match result {
            0 => Ok(()),
            _ => Err(io::Error::last_os_error()),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::net::Ipv4Addr;
        use windows_sys::Win32::Networking::WinSock::getsockopt;

        fn get(socket: &UdpSocket, level: i32, option: i32) -> [u8; 4] {
            let mut value = [0u8; 4];
            let mut size = 4;
            let raw = socket.as_raw_socket() as SOCKET;
            // SAFETY: an open socket and a writable buffer of the given size.
            let result = unsafe { getsockopt(raw, level, option, value.as_mut_ptr(), &mut size) };
            assert_eq!(result, 0);
            value
        }

        #[test]
        fn the_socket_is_bound_to_the_adapter() {
            let link = crate::networks::Link {
                if_index: 1,
                address: Ipv4Addr::LOCALHOST,
                mtu: 1_500,
            };
            let socket = super::super::bind(&link).unwrap();
            assert_eq!(socket.local_addr().unwrap().ip(), Ipv4Addr::LOCALHOST);
            let index = get(&socket, IPPROTO_IP, IP_UNICAST_IF);
            assert!(index == [0, 0, 0, 1] || index == [1, 0, 0, 0], "{index:?}");
            let buffer = u32::from_ne_bytes(get(&socket, SOL_SOCKET, SO_RCVBUF));
            assert!(buffer >= RECEIVE_BUFFER_BYTES);
        }

        #[test]
        fn an_adapter_that_does_not_exist_is_refused() {
            let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            assert!(configure(&socket, 0x00FF_FFF0).is_err());
        }
    }
}
