#![no_main]
use libfuzzer_sys::fuzz_target;
use multilink_proto::codec::{decode_outer_frame, encode_outer_frame, OuterFrame};
use multilink_proto::handshake::{generate_static_keypair, InitiatorConfig, ResponderConfig, start_handshake, accept_handshake};
use multilink_proto::transport::TransportSession;
use multilink_proto::{Psk, Capabilities, DEFAULT_INNER_MTU};
use multilink_proto::InnerPacket;

fuzz_target!(|data: &[u8]| {
    if data.len() < 24 {
        return;
    }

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
    let (hello, initiator) = match start_handshake(&initiator, &payload) {
        Ok(h) => h,
        Err(_) => return,
    };
    let responder_state = match accept_handshake(&responder, &hello.frame, 0) {
        Ok(r) => r,
        Err(_) => return,
    };
    let (resp, server_established) = match responder.respond(multilink_proto::codec::ResponsePayload {
        session_id: 1,
        server_time_us: 0,
        accepted_mtu: DEFAULT_INNER_MTU,
        server_capabilities: Capabilities::V1_CLIENT,
        server_label: String::new(),
    }) {
        Ok(r) => r,
        Err(_) => return,
    };
    let client_established = match initiator.finish(&resp, 0) {
        Ok(e) => e,
        Err(_) => return,
    };

    let mut server_session = TransportSession::from_established(server_established);
    let mut client_session = TransportSession::from_established(client_established);

    // Feed arbitrary datagram bytes to the server session.
    let _ = server_session.receive(data);

    // Also test sending through the server session with arbitrary inner packet.
    if data.len() >= 20 {
        let packet = InnerPacket::new(
            0,
            0,
            multilink_proto::codec::Body::Data(data[..data.len().min(100)].to_vec()),
        );
        let _ = server_session.send(&packet);
    }
});