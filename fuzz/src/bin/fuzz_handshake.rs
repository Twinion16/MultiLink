#![no_main]
use libfuzzer_sys::fuzz_target;
use multilink_proto::{
    DEFAULT_INNER_MTU, decode_handshake_init_payload, decode_handshake_response_payload,
};
fuzz_target!(|data: &[u8]| {
    let _ = decode_handshake_init_payload(data);
    let _ = decode_handshake_response_payload(data);
    if data.len() >= 32 {
        let (client, server) = multilink_fuzz::establish(data);
        assert_eq!(client.session_id, server.session_id);
        assert_eq!(client.session_id, 1);
        assert_eq!(client.accepted_mtu, DEFAULT_INNER_MTU);
        assert_eq!(server.accepted_mtu, DEFAULT_INNER_MTU);
    }
});
