//! The rules of `PacketDevice` that every implementation follows. The crates
//! with a device include this file in their tests.

use std::io::ErrorKind;

use multilink_engine::PacketDevice;

/// A complete IPv4 packet with an empty payload.
fn packet() -> [u8; 20] {
    let mut packet = [0; 20];
    packet[0] = 0x45;
    packet[3] = 20;
    packet
}

/// Check a new device that has room for one packet.
pub fn check(device: &mut impl PacketDevice) {
    assert!(device.mtu() >= 576);
    // The system may announce itself on a new interface.
    let empty = loop {
        if let Err(error) = device.read_packet() {
            break error.kind();
        }
    };
    assert_eq!(empty, ErrorKind::WouldBlock);
    let error = device.write_packet(&[0; 40]).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput, "not an IP packet");
    device.write_packet(&packet()).unwrap();

    for _ in 0..2 {
        device.shutdown().unwrap();
        let read = device.read_packet().unwrap_err();
        let write = device.write_packet(&packet()).unwrap_err();
        assert_eq!(read.kind(), ErrorKind::BrokenPipe);
        assert_eq!(write.kind(), ErrorKind::BrokenPipe);
    }
}
