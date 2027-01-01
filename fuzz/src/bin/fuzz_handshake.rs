#![no_main]
use libfuzzer_sys::fuzz_target;
use multilink_proto::codec::{decode_handshake_init_payload, decode_handshake_response_payload};
use multilink_proto::handshake::{InitiatorConfig, ResponderConfig, StaticKeypair, start_handshake, accept_handshake};
use multilink_proto::{Psk, generate_static_keypair};
use multilink_proto::{Capabilities, DEFAULT_INNER_MTU};

fuzz_target!(|data: &[u8]| {
    // Fuzz the handshake INIT payload decoder with arbitrary bytes.
    let _ = decode_handshake_init_payload(data);

    // Fuzz the handshake RESP payload decoder.
    let _ = decode_handshake_response_payload(data);

    // Fuzz full handshake: random keys, arbitrary payload bytes as the Noise message.
    if data.len() >= 48 {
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

        let _ = initiator_state.finish(&resp_frame, 0);
    }
});