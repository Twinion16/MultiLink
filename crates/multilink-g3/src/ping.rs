//! Answers pings, so that the test needs no server.

const ICMP: u8 = 1;
const REQUEST: u8 = 8;

/// The answer to a ping for `address`, and `None` for all other packets.
pub fn answer(packet: &[u8], address: [u8; 4]) -> Option<Vec<u8>> {
    let header = usize::from(packet.first()? & 15) * 4;
    let is_ping = packet[0] >> 4 == 4
        && header >= 20
        && packet.len() >= header + 8
        && packet[9] == ICMP
        && packet[16..20] == address
        // Not a part of a larger packet.
        && u16::from_be_bytes([packet[6], packet[7]]) & 0x3FFF == 0
        && packet[header] == REQUEST;
    if !is_ping {
        return None;
    }
    let mut answer = packet.to_vec();
    answer[12..16].copy_from_slice(&packet[16..20]);
    answer[16..20].copy_from_slice(&packet[12..16]);
    answer[header] = 0;
    // The checksum of the header stays right: only its order changed.
    answer[header + 2..header + 4].fill(0);
    let sum = checksum(&answer[header..]);
    answer[header + 2..header + 4].copy_from_slice(&sum.to_be_bytes());
    Some(answer)
}

fn checksum(bytes: &[u8]) -> u16 {
    let word = |pair: &[u8]| u32::from(pair[0]) << 8 | u32::from(*pair.get(1).unwrap_or(&0));
    let mut sum: u32 = bytes.chunks(2).map(word).sum();
    while sum > 0xFFFF {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn request(to: [u8; 4]) -> Vec<u8> {
        let mut packet = vec![0u8; 33];
        packet[0] = 0x45;
        packet[3] = 33;
        packet[8] = 128;
        packet[9] = ICMP;
        packet[12..16].copy_from_slice(&[192, 0, 2, 13]);
        packet[16..20].copy_from_slice(&to);
        packet[20] = REQUEST;
        packet[28..].copy_from_slice(b"hello");
        let sum = checksum(&packet[20..]);
        packet[22..24].copy_from_slice(&sum.to_be_bytes());
        packet
    }

    #[test]
    fn a_ping_gets_its_answer() {
        let to = [192, 0, 2, 1];
        let answer = answer(&request(to), to).unwrap();
        assert_eq!(answer[12..20], [192, 0, 2, 1, 192, 0, 2, 13]);
        assert_eq!(answer[20], 0);
        assert_eq!(&answer[28..], b"hello");
        // A right checksum makes the sum of everything zero.
        assert_eq!(checksum(&answer[20..]), 0);
    }

    #[test]
    fn everything_else_is_ignored() {
        let to = [192, 0, 2, 1];
        let good = request(to);
        assert_eq!(answer(&good, [192, 0, 2, 2]), None);
        for length in 0..28 {
            assert_eq!(answer(&good[..length], to), None);
        }
        for (at, value) in [(0, 0x65), (0, 0x44), (9, 17), (6, 0x20), (20, 0)] {
            let mut other = good.clone();
            other[at] = value;
            assert_eq!(answer(&other, to), None, "{at}");
        }
    }
}
