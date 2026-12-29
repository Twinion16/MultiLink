#[cfg(test)]
mod tests;

use crate::check_packet;
use sha2::{Digest, Sha256};
use std::io::{self, ErrorKind, Read};

/// One owned lookahead. No driver memory remains borrowed when waiting.
/// A malformed frame is reported through read so the packet drop is counted.
#[derive(Default)]
pub(super) struct Pending(Option<io::Result<Vec<u8>>>);

impl Pending {
    pub fn probe(&mut self, receive: impl FnOnce() -> io::Result<Vec<u8>>) -> io::Result<bool> {
        if self.0.is_none() {
            match receive() {
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(false),
                Err(e) if e.kind() != ErrorKind::InvalidData => return Err(e),
                packet => self.0 = Some(packet),
            }
        }
        Ok(true)
    }

    pub fn read(
        &mut self,
        mtu: u16,
        receive: impl FnOnce() -> io::Result<Vec<u8>>,
    ) -> io::Result<Vec<u8>> {
        let packet = self.0.take().unwrap_or_else(receive)?;
        check_packet(&packet, mtu, ErrorKind::InvalidData)?;
        Ok(packet)
    }
}

pub(super) fn verify_image<T>(
    file: impl Read,
    size: u64,
    pin: [u8; 32],
    trust: impl FnOnce() -> io::Result<T>,
) -> io::Result<T> {
    let mut bytes = Vec::new();
    file.take(size + 1).read_to_end(&mut bytes)?;
    let actual: [u8; 32] = Sha256::digest(&bytes).into();
    if bytes.len() as u64 != size || actual != pin {
        return Err(io::Error::new(
            ErrorKind::PermissionDenied,
            "unexpected Wintun image",
        ));
    }
    trust()
}

const CRYPT_E_REVOKED: u32 = 0x8009_2010;
const CRYPT_E_NO_REVOCATION_CHECK: u32 = 0x8009_2012;
const CRYPT_E_REVOCATION_OFFLINE: u32 = 0x8009_2013;
const CERT_E_REVOCATION_FAILURE: u32 = 0x800B_010E;

/// Evidence about the certificates, in rising order of weight: the worst
/// certificate decides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum TrustCheck {
    /// Not revoked, according to current data.
    Current,
    /// There is no current revocation data. The only tolerated gap.
    Unavailable,
    /// The chain, the timestamp or the check itself is not usable.
    Invalid,
    Revoked,
}

impl TrustCheck {
    /// Result of a revocation check for one certificate.
    pub fn from_status(ok: bool, error: u32) -> Self {
        match error {
            0 if ok => Self::Current,
            CRYPT_E_REVOKED => Self::Revoked,
            CRYPT_E_NO_REVOCATION_CHECK | CRYPT_E_REVOCATION_OFFLINE => Self::Unavailable,
            _ => Self::Invalid,
        }
    }
}

/// One complete signature verification, including its cleanup.
pub(super) struct Pass {
    pub signature: i32,
    pub evidence: TrustCheck,
    pub closed: i32,
}

impl Pass {
    /// `evidence` runs only for a valid signature, before `close`.
    pub fn run(
        signature: i32,
        evidence: impl FnOnce() -> TrustCheck,
        close: impl FnOnce() -> i32,
    ) -> Self {
        let evidence = match signature {
            0 => evidence(),
            _ => TrustCheck::Invalid,
        };
        Self {
            signature,
            evidence,
            closed: close(),
        }
    }
}

/// Decide whether the pinned image may load (ADR-0002). `Ok(Some(_))` is a
/// warning that the caller must log.
///
/// `verify` gets `true` to include the revocation check of Windows. If only
/// revocation data is missing, the signature must pass again without it.
pub(super) fn check_trust(
    mut verify: impl FnMut(bool) -> Pass,
) -> io::Result<Option<&'static str>> {
    let deny = |reason: String| Err(io::Error::new(ErrorKind::PermissionDenied, reason));
    let mut pass = verify(true);
    let no_data = pass.closed == 0
        && matches!(
            pass.signature as u32,
            CRYPT_E_NO_REVOCATION_CHECK | CRYPT_E_REVOCATION_OFFLINE | CERT_E_REVOCATION_FAILURE
        );
    if no_data {
        pass = verify(false);
    }
    if pass.signature != 0 {
        return deny(format!(
            "Wintun signature check failed ({:#010x})",
            pass.signature
        ));
    }
    if pass.closed != 0 {
        return deny("Wintun signature check could not finish".into());
    }
    match pass.evidence {
        TrustCheck::Revoked => deny("Wintun certificate is revoked".into()),
        TrustCheck::Invalid => deny("Wintun certificate chain is not usable".into()),
        TrustCheck::Current if !no_data => Ok(None),
        _ => Ok(Some(
            "Windows has no current revocation data for the Wintun certificate, so it is \
             unknown whether the certificate was revoked. Loading continues because the \
             file matches the pinned hash and its signature is valid.",
        )),
    }
}
