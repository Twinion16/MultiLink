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

    // Build client and server engines once per fuzz input.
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

    // Feed arbitrary datagrams to the server session.
    let _ = server_session.receive(data);

    // Client sends real encrypted datagrams through its own session.
    let mut seq: u64 = 0;
    let mut i = 0;
    while i < data.len() {
        let byte = data[i];
        let len = (byte as usize % 16) + 1;
        let payload: Vec<u8> = data[i..i.saturating_add(len).min(data.len())].to_vec();
        let packet = InnerPacket::new(
            0,
            seq,
            multilink_proto::codec::Body::Data(payload),
        );

        match client_session.send(&packet) {
            Ok(datagram) => {
                // Feed the client's encrypted datagram back into the server session.
                let _ = server_session.receive(&datagram);
            }
            Err(_) => break, // Session exhausted (seq >= 2^32).
        }

        i += len;
        seq = seq.saturating_add(1);
        if i >= data.len() {
            break;
        }
    }
});