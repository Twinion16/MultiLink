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

fn trusted(evidence: TrustCheck) -> Pass {
    Pass {
        signature: 0,
        evidence,
        closed: 0,
    }
}

fn failed(signature: u32) -> Pass {
    Pass {
        signature: signature as i32,
        evidence: TrustCheck::Invalid,
        closed: 0,
    }
}

const NO_CHECK: u32 = 0x8009_2012;
const OFFLINE: u32 = 0x8009_2013;
const REVOCATION_FAILURE: u32 = 0x800B_010E;

#[test]
fn a_checked_certificate_loads_without_a_warning() {
    let passes = Cell::new(0);
    let warning = check_trust(|check_revocation| {
        assert!(check_revocation);
        passes.set(passes.get() + 1);
        trusted(TrustCheck::Current)
    });
    assert_eq!(warning.unwrap(), None);
    assert_eq!(passes.get(), 1);
}

#[test]
fn missing_revocation_data_loads_with_a_warning() {
    let warning = check_trust(|_| trusted(TrustCheck::Unavailable));
    assert!(warning.unwrap().unwrap().contains("revo"));

    // Windows itself can stop at the missing data. The signature then has to
    // pass a second time without that check.
    for code in [NO_CHECK, OFFLINE, REVOCATION_FAILURE] {
        let warning = check_trust(|check_revocation| match check_revocation {
            true => failed(code),
            false => trusted(TrustCheck::Current),
        });
        assert!(warning.unwrap().is_some(), "{code:#x}");
    }
}

#[test]
fn missing_revocation_data_does_not_hide_another_problem() {
    let second = |pass: fn() -> Pass| {
        check_trust(move |check_revocation| match check_revocation {
            true => failed(OFFLINE),
            false => pass(),
        })
    };
    for pass in [
        || failed(0x800B_0100),
        || failed(OFFLINE),
        || trusted(TrustCheck::Revoked),
        || trusted(TrustCheck::Invalid),
        || Pass {
            closed: 1,
            ..trusted(TrustCheck::Current)
        },
    ] {
        assert_eq!(second(pass).unwrap_err().kind(), PermissionDenied);
    }
}

#[test]
fn every_other_trust_problem_blocks_loading_at_once() {
    let once = |pass: fn() -> Pass| {
        check_trust(move |check_revocation| {
            assert!(check_revocation, "no second try");
            pass()
        })
    };
    for pass in [
        || failed(1),
        || failed(u32::MAX),
        || failed(0x8009_2010), // revoked
        || failed(0x800B_010C), // revoked
        || failed(0x800B_0109), // untrusted root
        || trusted(TrustCheck::Revoked),
        || trusted(TrustCheck::Invalid),
        || Pass {
            closed: 1,
            ..trusted(TrustCheck::Current)
        },
        || Pass {
            closed: 1,
            ..failed(OFFLINE)
        },
    ] {
        assert_eq!(once(pass).unwrap_err().kind(), PermissionDenied);
    }
}

#[test]
fn only_missing_data_counts_as_unavailable() {
    assert_eq!(TrustCheck::from_status(true, 0), TrustCheck::Current);
    assert_eq!(
        TrustCheck::from_status(false, NO_CHECK),
        TrustCheck::Unavailable
    );
    assert_eq!(
        TrustCheck::from_status(false, OFFLINE),
        TrustCheck::Unavailable
    );
    for ok in [true, false] {
        assert_eq!(
            TrustCheck::from_status(ok, 0x8009_2010),
            TrustCheck::Revoked
        );
    }
    for error in [0, 5, 0x8009_2011, 0x8009_2014, REVOCATION_FAILURE] {
        assert_eq!(TrustCheck::from_status(false, error), TrustCheck::Invalid);
    }
}

#[test]
fn a_revoked_certificate_wins_over_missing_data_for_another() {
    use TrustCheck::*;
    assert_eq!(
        [Current, Unavailable, Revoked, Current].into_iter().max(),
        Some(Revoked)
    );
    assert_eq!([Invalid, Unavailable].into_iter().max(), Some(Invalid));
    assert_eq!([Current, Unavailable].into_iter().max(), Some(Unavailable));
}

#[test]
fn the_verification_state_is_always_closed() {
    for signature in [0, OFFLINE as i32] {
        let closed = Cell::new(false);
        let pass = Pass::run(
            signature,
            || {
                assert_eq!(signature, 0, "no signer after a failure");
                assert!(!closed.get(), "evidence needs the open state");
                TrustCheck::Unavailable
            },
            || {
                closed.set(true);
                0
            },
        );
        assert!(closed.get());
        assert_eq!(pass.signature, signature);
    }
}
