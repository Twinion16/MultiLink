#![no_main]
use libfuzzer_sys::fuzz_target;
use multilink_proto::codec::{decode_handshake_init_payload, decode_handshake_response_payload};
use multilink_proto::handshake::{generate_static_keypair, InitiatorConfig, ResponderConfig, start_handshake, accept_handshake};
use multilink_proto::{Psk, Capabilities, DEFAULT_INNER_MTU};

fuzz_target!(|data: &[u8]| {
    // Decode handshake payloads with arbitrary bytes (including short/truncated inputs)
    let _ = decode_handshake_init_payload(data);
    let _ = decode_handshake_response_payload(data);

    if data.len() < 32 {
        return;
    }

    // Generate synthetic keypairs for both sides.
    let client = generate_static_keypair().unwrap();
    let server = generate_static_keypair().unwrap();
    let psk = Psk::from_bytes([0x42u8; 32]);

    // Create matching configs for both sides.
    let initiator = InitiatorConfig::new(&client.client, server.server, psk.clone());
    let responder_config = ResponderConfig::new(&server.server, vec![client.client.public], psk);

    // Build a valid client HANDSHAKE_INIT payload.
    let payload = multilink_proto::codec::InitPayload {
        timestamp_us: 0,
        client_nonce: [0u8; 16],
        proto_version: 1,
        capabilities: Capabilities::V1_CLIENT,
        client_label: String::new(),
    };

    // Start the handshake on the client side.
    let (hello, initiator_state) = match start_handshake(&initiator, &payload) {
        Ok(h) => h,
        Err(_) => return,
    };

    // Pass the actual generated hello.frame to accept_handshake.
    let responder = match accept_handshake(&responder_config, &hello.frame, 0) {
        Ok(r) => r,
        Err(_) => return,
    };

    // Server responds with a valid ResponsePayload.
    let (server_hello, server_established) = match responder.respond(multilink_proto::codec::ResponsePayload {
        session_id: 1,
        server_time_us: 0,
        accepted_mtu: DEFAULT_INNER_MTU,
        server_capabilities: Capabilities::V1_CLIENT,
        server_label: String::new(),
    }) {
        Ok(r) => r,
        Err(_) => return,
    };

    // Client finishes with the authentic server response frame.
    let client_established = match initiator_state.finish(&server_hello.frame, 0) {
        Ok(e) => e,
        Err(_) => return,
    };

    // Verify both resulting Established objects have expected session info and opposite roles.
    assert_eq!(client_established.session_id, server_established.session_id);
    assert_eq!(client_established.session_id, 1);
    assert_eq!(client_established.accepted_mtu, DEFAULT_INNER_MTU);
    assert_eq!(server_established.accepted_mtu, DEFAULT_INNER_MTU);
    assert!(client_established.is_initiator);
    assert!(!server_established.is_initiator);

    // Independent arbitrary-input fuzz: malformed PATH_HELLO on server side.
    let mut init_buf = [0u8; 512];
    let init_len = data.len().min(init_buf.len());
    init_buf[..init_len].copy_from_slice(&data[..init_len]);
    let init_frame = multilink_proto::codec::OuterFrame::HandshakeInit {
        key_id: [0u8; 4],
        noise_message: init_buf[..init_len].to_vec(),
    };
    let _ = accept_handshake(&responder_config, &init_frame, 0);

    // Independent arbitrary-input fuzz: malformed PATH_RESP on client side.
    let mut resp_buf = [0u8; 512];
    let resp_len = data.len().min(resp_buf.len());
    resp_buf[..resp_len].copy_from_slice(&data[..resp_len]);
    let resp_frame = multilink_proto::codec::OuterFrame::HandshakeResp {
        key_id: [0u8; 4],
        noise_message: resp_buf[..resp_len].to_vec(),
    };
    let _ = initiator_state.finish(&resp_frame, 0);
});