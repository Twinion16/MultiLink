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

pub(super) fn verify_image(
    file: impl Read,
    size: u64,
    pin: [u8; 32],
    trust: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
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
