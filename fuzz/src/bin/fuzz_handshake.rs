#![no_main]
use libfuzzer_sys::fuzz_target;
use multilink_proto::codec::{decode_handshake_init_payload, decode_handshake_response_payload};
use multilink_proto::handshake::{generate_static_keypair, InitiatorConfig, ResponderConfig, start_handshake, accept_handshake};
use multilink_proto::{Psk, Capabilities, DEFAULT_INNER_MTU};

fuzz_target!(|data: &[u8]| {
    if data.len() < 32 {
        return;
    }

    // Fuzz the handshake INIT payload decoder with arbitrary bytes.
    let _ = decode_handshake_init_payload(data);

    // Fuzz the handshake RESP payload decoder with arbitrary bytes.
    let _ = decode_handshake_response_payload(data);

    // Full handshake: random keys, arbitrary payload bytes as Noise message.
    let client = generate_static_keypair().unwrap();
    let server = generate_static_keypair().unwrap();
    let psk = Psk::from_bytes([0x42u8; 32]);

    let initiator = InitiatorConfig::new(&client, server.public, psk.clone());
    let responder = ResponderConfig::new(&server, vec![client.public], psk);

    let payload = multilink_proto::codec::InitPayload {
        timestamp_us: 0,
        client_nonce: [0u8; 16],
        proto_version: 1,
        capabilities: Capabilities::V1_CLIENT,
        client_label: String::new(),
    };
    let (hello, initiator_state) = match start_handshake(&initiator, &payload) {
        Ok(h) => h,
        Err(_) => return,
    };

    // Use arbitrary bytes as the server's response Noise message.
    let resp_payload = &data[31.min(data.len())..data.len().min(31 + 200)];
    let mut resp_buf = [0u8; 512];
    let resp_len = resp_payload.len().min(resp_buf.len());
    resp_buf[..resp_len].copy_from_slice(resp_payload);
    let resp_frame = multilink_proto::codec::OuterFrame::HandshakeResp {
        key_id: hello.key_id.to_bytes(),
        noise_message: resp_buf[..resp_len].to_vec(),
    };

    // Server side: accept the client's HANDSHAKE_INIT and produce a HANDSHAKE_RESP.
    let responder = match accept_handshake(&responder, &hello.frame, 0) {
        Ok(r) => r,
        Err(_) => return,
    };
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

    // Client side: finish handshake with server's RESP.
    let _ = initiator_state.finish(&resp_frame, 0);

    // Server side: finish responder with arbitrary initiator handshake message.
    // Use arbitrary bytes as the client's HANDSHAKE_INIT Noise message.
    let mut init_buf = [0u8; 512];
    let init_len = data.len().min(init_buf.len());
    init_buf[..init_len].copy_from_slice(&data[..init_len]);
    let init_frame = multilink_proto::codec::OuterFrame::HandshakeInit {
        key_id: [0u8; 4],
        noise_message: init_buf[..init_len].to_vec(),
    };
    let _ = accept_handshake(&responder_state, &init_frame, 0);
});