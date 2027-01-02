//! Fixed v1 plaintext examples, transcribed from docs/PROTOCOL.md.
//! The expected bytes must stay independent of the production encoders.
use multilink_proto::{
    Body, Capabilities, InitPayload, InnerPacket, ResponsePayload, decode_handshake_init_payload,
    decode_handshake_response_payload, encode_handshake_init_payload,
    encode_handshake_response_payload,
};

#[test]
fn client_payload_matches_v1_layout() {
    // The label length counts UTF-8 bytes, not characters.
    let wire = [
        1, 2, 3, 4, 5, 6, 7, 8, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 0, 1, 0, 0,
        0, 1, 3, b'M', 0xc3, 0xa9,
    ];
    let init = InitPayload {
        timestamp_us: 0x0102_0304_0506_0708,
        client_nonce: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
        proto_version: 1,
        capabilities: Capabilities(Capabilities::IPV4),
        client_label: "Mé".into(),
    };
    assert_eq!(decode_handshake_init_payload(&wire).unwrap(), init);
    assert_eq!(encode_handshake_init_payload(&init).unwrap(), wire);
}

#[test]
fn server_payload_matches_v1_layout() {
    let wire = [
        8, 7, 6, 5, 4, 3, 2, 1, 1, 2, 3, 4, 5, 6, 7, 8, 0x05, 0x78, 0, 0, 0, 3, 0,
    ];
    let response = ResponsePayload {
        session_id: 0x0807_0605_0403_0201,
        server_time_us: 0x0102_0304_0506_0708,
        accepted_mtu: 1400,
        server_capabilities: Capabilities(Capabilities::IPV4 | Capabilities::IPV6),
        server_label: String::new(),
    };
    assert_eq!(decode_handshake_response_payload(&wire).unwrap(), response);
    assert_eq!(encode_handshake_response_payload(&response).unwrap(), wire);
}

#[test]
fn path_close_matches_v1_layout() {
    // PATH_CLOSE on path 2 with flags zero and an empty body.
    let wire = [5, 2, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 0, 0];
    let packet = InnerPacket::new(2, 0x0102_0304_0506_0708, Body::PathClose);
    assert_eq!(InnerPacket::decode(&wire).unwrap(), packet);
    assert_eq!(packet.encode().unwrap(), wire);
}
