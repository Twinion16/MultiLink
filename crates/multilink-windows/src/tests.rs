#[path = "../../multilink-engine/tests/common/device_rules.rs"]
mod device_rules;

use super::*;
use std::{io::ErrorKind::*, net::Ipv4Addr, thread, time::Duration};

fn packet(size: u16) -> Vec<u8> {
    let mut bytes = vec![0; size as usize];
    bytes[0] = 0x45;
    bytes[2..4].copy_from_slice(&size.to_be_bytes());
    bytes
}

fn socket() -> UdpSocket {
    let s = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    s.set_nonblocking(true).unwrap();
    s
}

fn limit() -> Option<Instant> {
    Some(Instant::now() + Duration::from_secs(3))
}

#[test]
fn the_fake_device_follows_the_shared_rules() -> io::Result<()> {
    let (mut device, _peer) = FakeDevice::new(1400)?;
    device_rules::check(&mut device);
    Ok(())
}

#[test]
fn queued_before_wait_and_left_unread() -> io::Result<()> {
    let (mut d, peer) = FakeDevice::new(1400)?;
    for n in [32, 33] {
        peer.enqueue(packet(n))?;
    }
    for n in [32, 33] {
        assert_eq!(d.wait(&[], limit())?, WakeReason::Activity);
        assert_eq!(d.read_packet()?, packet(n));
    }
    Ok(())
}

#[test]
fn udp_on_every_path_including_unread_datagrams() -> io::Result<()> {
    let (mut d, _) = FakeDevice::new(1400)?;
    let paths = (0..8).map(|_| socket()).collect::<Vec<_>>();
    let refs = paths.iter().collect::<Vec<_>>();
    let sender = socket();
    for path in &paths {
        for b in [1, 2] {
            sender.send_to(&[b], path.local_addr()?)?;
        }
        for b in [1, 2] {
            assert_eq!(d.wait(&refs, limit())?, WakeReason::Activity);
            let mut data = [0];
            assert_eq!(path.recv_from(&mut data)?.0, 1);
            assert_eq!(data, [b]);
        }
    }
    Ok(())
}

#[test]
fn arrival_at_sleep_boundary_and_no_deadline() -> io::Result<()> {
    let (mut d, peer) = FakeDevice::new(1400)?;
    d.before_sleep(move || peer.enqueue(packet(60)).unwrap());
    assert_eq!(d.wait(&[], None)?, WakeReason::Activity);
    assert_eq!(d.read_packet()?, packet(60));
    let path = socket();
    let addr = path.local_addr()?;
    d.before_sleep(move || {
        socket().send_to(&[1], addr).unwrap();
    });
    assert_eq!(d.wait(&[&path], limit())?, WakeReason::Activity);
    Ok(())
}

#[test]
fn shutdown_before_during_and_after_wait() -> io::Result<()> {
    let (mut d, peer) = FakeDevice::new(1400)?;
    let stop = d.shutdown_handle();
    let (tx, rx) = std::sync::mpsc::channel();
    d.before_sleep(move || tx.send(()).unwrap());
    let worker = thread::spawn(move || {
        rx.recv_timeout(Duration::from_secs(3)).unwrap();
        stop.request_shutdown().unwrap();
    });
    assert_eq!(d.wait(&[], limit())?, WakeReason::Shutdown);
    worker.join().unwrap();
    peer.enqueue(packet(64))?;
    assert_eq!(d.wait(&[], None)?, WakeReason::Shutdown);
    d.shutdown()?;
    d.shutdown()?;
    assert_eq!(d.wait(&[], None)?, WakeReason::Shutdown);
    assert_eq!(d.read_packet().unwrap_err().kind(), BrokenPipe);
    assert_eq!(d.write_packet(&packet(64)).unwrap_err().kind(), BrokenPipe);
    let (mut d, _) = FakeDevice::new(1400)?;
    d.shutdown_handle().request_shutdown()?;
    assert_eq!(d.wait(&[], limit())?, WakeReason::Shutdown);
    Ok(())
}

#[test]
fn deadlines_and_portable_signal() -> io::Result<()> {
    let (mut d, _) = FakeDevice::new(1400)?;
    assert_eq!(
        d.wait(&[], Some(Instant::now() - Duration::from_secs(1)))?,
        WakeReason::Deadline
    );
    let until = Instant::now() + Duration::from_millis(10);
    assert_eq!(d.wait(&[], Some(until))?, WakeReason::Deadline);
    assert!(Instant::now() >= until);
    let (tx, rx) = std::sync::mpsc::channel();
    let signal = ShutdownHandle::new(move || tx.send(()).map_err(io::Error::other));
    signal.clone().request_shutdown()?;
    rx.try_recv().unwrap();
    Ok(())
}

#[test]
fn packet_errors_are_recoverable_except_fatal_and_closed() -> io::Result<()> {
    let (mut d, peer) = FakeDevice::new(1400)?;
    assert_eq!(d.read_packet().unwrap_err().kind(), WouldBlock);
    for bad in [vec![], vec![0; 20], packet(1401)] {
        peer.enqueue(bad.clone())?;
        assert_eq!(d.read_packet().unwrap_err().kind(), InvalidData);
        assert_eq!(d.write_packet(&bad).unwrap_err().kind(), InvalidInput);
    }
    d.write_packet(&packet(32))?;
    assert_eq!(d.write_packet(&packet(33)).unwrap_err().kind(), WouldBlock);
    assert_eq!(peer.take_written(), Some(packet(32)));
    d.write_packet(&packet(33))?;
    assert_eq!(peer.take_written(), Some(packet(33)));
    peer.fail_read(Other)?;
    assert_eq!(d.read_packet().unwrap_err().kind(), Other);
    peer.fail_read(BrokenPipe)?;
    assert_eq!(d.read_packet().unwrap_err().kind(), BrokenPipe);
    Ok(())
}

#[test]
fn smaller_mtu_discards_queued_oversize_and_preserves_next_packet() -> io::Result<()> {
    let (mut d, peer) = FakeDevice::new(1400)?;
    peer.enqueue(packet(1400))?;
    peer.enqueue(packet(1182))?;
    d.change_mtu(1182, true, true)?;
    assert_eq!(d.mtu(), 1182);
    assert_eq!(d.read_packet().unwrap_err().kind(), InvalidData);
    assert_eq!(d.read_packet()?, packet(1182));
    assert_eq!(
        d.write_packet(&packet(1183)).unwrap_err().kind(),
        InvalidInput
    );
    Ok(())
}

#[test]
fn failed_change_requires_verified_rollback_or_close() -> io::Result<()> {
    let (mut d, _) = FakeDevice::new(1400)?;
    assert!(d.change_mtu(1200, false, true).is_err());
    assert_eq!(d.mtu(), 1400);
    assert!(d.write_packet(&packet(1200)).is_err());
    d.change_mtu(1200, true, true)?;
    assert_eq!(d.mtu(), 1200);
    assert!(d.change_mtu(1100, false, false).is_err());
    assert_eq!(d.wait(&[], None)?, WakeReason::Shutdown);
    assert_eq!(d.read_packet().unwrap_err().kind(), BrokenPipe);
    Ok(())
}
