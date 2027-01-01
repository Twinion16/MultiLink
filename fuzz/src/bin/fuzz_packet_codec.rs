#![no_main]
use libfuzzer_sys::fuzz_target;
use multilink_proto::codec::{decode_outer_frame, encode_outer_frame, OuterFrame};
use multilink_proto::MAX_UDP_DATAGRAM;

fuzz_target!(|data: &[u8]| {
    // Fuzz the outer frame decoder with arbitrary input.
    if let Ok(frame) = decode_outer_frame(data) {
        // Re-encode and decode again (round-trip property).
        if let Ok(reencoded) = encode_outer_frame(&frame) {
            if let Ok(reframed) = decode_outer_frame(&reencoded) {
                assert_eq!(format!("{:?}", frame), format!("{:?}", reframed));
            }
        }
    }

    // Also test encoding an arbitrary EncryptedFrame.
    if data.len() >= 28 {
        let session_id = u64::from_le_bytes([data[0], data[1], data[2], data[3], data[4], data[5], data[6], data[7]]);
        let seq = u64::from_le_bytes([data[8], data[9], data[10], data[11], data[12], data[13], data[14], data[15]]);
        let ciphertext = data[16..].to_vec();
        let frame = OuterFrame::Encrypted {
            outer_type: multilink_proto::codec::OuterType::Data,
            session_id,
            seq,
            ciphertext,
        };
        let _ = encode_outer_frame(&frame);
    }

    // Test decoding oversized datagrams (must reject without panic).
    if data.len() > MAX_UDP_DATAGRAM {
        let _ = decode_outer_frame(data);
    }
});

