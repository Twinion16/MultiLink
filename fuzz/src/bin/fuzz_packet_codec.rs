#![no_main]
use libfuzzer_sys::fuzz_target;
use multilink_proto::{
    EncryptedFrame, MAX_UDP_DATAGRAM, OuterFrame, OuterType, decode_outer_frame, encode_outer_frame,
};

fuzz_target!(|data: &[u8]| {
    if data.len() > MAX_UDP_DATAGRAM {
        assert!(decode_outer_frame(data).is_err());
        return;
    }
    if let Ok(frame) = decode_outer_frame(data) {
        let encoded = encode_outer_frame(&frame).unwrap();
        assert_eq!(decode_outer_frame(&encoded).unwrap(), frame);
    }
    if data.len() >= 28 {
        let frame = OuterFrame::Encrypted(EncryptedFrame {
            outer_type: OuterType::Data,
            session_id: u64::from_le_bytes(data[..8].try_into().unwrap()),
            seq: u64::from_le_bytes(data[8..16].try_into().unwrap()),
            ciphertext: data[16..].to_vec(),
        });
        let _ = encode_outer_frame(&frame);
    }
});
