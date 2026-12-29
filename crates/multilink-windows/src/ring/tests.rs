use super::*;
use std::cell::Cell;
use std::io::ErrorKind::*;

fn frame(size: u16) -> Vec<u8> {
    let mut p = vec![0; usize::from(size)];
    p[0] = 0x45;
    p[2..4].copy_from_slice(&size.to_be_bytes());
    p
}

#[test]
fn prefetched_ring_packet_stays_ready_and_obeys_smaller_mtu() {
    let mut ring = Pending::default();
    let calls = Cell::new(0);
    let receive = || {
        calls.set(calls.get() + 1);
        Ok(frame(1400))
    };
    assert!(ring.probe(receive).unwrap());
    assert!(ring.probe(receive).unwrap());
    assert_eq!(calls.get(), 1);
    assert_eq!(ring.read(1182, receive).unwrap_err().kind(), InvalidData);
    assert_eq!(ring.read(1400, receive).unwrap(), frame(1400));
    assert_eq!(calls.get(), 2);
}

#[test]
fn empty_ring_then_arrival_and_corrupt_ring() {
    let mut ring = Pending::default();
    assert!(!ring.probe(|| Err(WouldBlock.into())).unwrap());
    assert!(ring.probe(|| Err(InvalidData.into())).unwrap());
    assert_eq!(
        ring.read(1400, || panic!()).unwrap_err().kind(),
        InvalidData
    );
    assert!(ring.probe(|| Ok(frame(100))).unwrap());
    assert_eq!(ring.read(1400, || panic!()).unwrap(), frame(100));
    assert_eq!(
        ring.probe(|| Err(BrokenPipe.into())).unwrap_err().kind(),
        BrokenPipe
    );
}

#[test]
fn dll_verification_rejects_wrong_size_hash_and_trust_without_loading() {
    use std::io::Cursor;
    let file = b"synthetic bytes";
    let pin: [u8; 32] = sha2::Sha256::digest(file).into();
    let verify = |bytes: &[u8], trusted: bool| {
        verify_image(Cursor::new(bytes), file.len() as u64, pin, || {
            if trusted {
                Ok(())
            } else {
                Err(PermissionDenied.into())
            }
        })
    };
    assert!(verify(file, true).is_ok());
    assert!(verify(b"", true).is_err());
    assert!(verify(b"synthetic byte!", true).is_err());
    assert!(verify(file, false).is_err());
}

#[cfg(windows)]
#[test]
fn simulated_session_event_after_probe_wakes_native_wait() -> io::Result<()> {
    use crate::windows::{Signal, wait_handle};
    use crate::{Instant, WakeReason};
    let event = Signal::new()?;
    let stop = Signal::new()?;
    let borrowed = event.handle();
    let deadline = Some(Instant::now() + std::time::Duration::from_secs(3));
    assert_eq!(
        wait_handle(&stop, borrowed, &[], deadline, || event.set().unwrap())?,
        WakeReason::Activity
    );
    Ok(())
}

#[test]
fn offline_cache_gaps_and_all_nonzero_trust_results_block_loading() {
    use super::TrustCheck::*;
    let decide = |status, revocation, close| check_trust(status, || revocation, || close);
    assert!(decide(0, Current, 0).is_ok());
    for verdict in [Unavailable, Revoked] {
        let err = decide(0, verdict, 0).unwrap_err();
        assert_eq!(err.kind(), PermissionDenied);
        assert!(err.to_string().contains("revocation"));
    }
    for status in [1, -1, 0x80092013u32 as i32, 0x800B010Eu32 as i32] {
        assert!(check_trust(status, || panic!("no signer on failed trust"), || 0).is_err());
    }
    assert!(decide(0, Current, 1).is_err());
}

#[test]
fn missing_cache_still_closes_the_verification_state() {
    let closed = Cell::new(false);
    let e = check_trust(
        0,
        || TrustCheck::Unavailable,
        || {
            closed.set(true);
            0
        },
    )
    .unwrap_err();
    assert!(closed.get());
    assert!(e.to_string().contains("cache"));
}
