//! Shared local protocol fixtures for round-trip checks.
use multilink_proto::{
    Capabilities, DEFAULT_INNER_MTU, Established, InitPayload, InitiatorConfig,
    PROTOCOL_VERSION_U16, Psk, ResponderConfig, ResponsePayload, generate_static_keypair,
    handshake::{accept_handshake, start_handshake},
};
use std::sync::OnceLock;
const NOW: u64 = 1_800_000_000_000_000;
struct HandshakeFixture {
    initiator: InitiatorConfig,
    responder: ResponderConfig,
}

fn handshake_fixture() -> &'static HandshakeFixture {
    static FIXTURE: OnceLock<HandshakeFixture> = OnceLock::new();
    FIXTURE.get_or_init(|| {
        let client = generate_static_keypair().expect("client keypair");
        let server = generate_static_keypair().expect("server keypair");
        let psk = Psk::from_bytes([0x3Cu8; 32]);
        HandshakeFixture {
            initiator: InitiatorConfig::new(&client, server.public, psk.clone()),
            responder: ResponderConfig::new(&server, vec![client.public], psk),
        }
    })
}

fn client_payload() -> InitPayload {
    InitPayload {
        timestamp_us: NOW,
        client_nonce: [0x11u8; 16],
        proto_version: PROTOCOL_VERSION_U16,
        capabilities: Capabilities::V1_CLIENT,
        client_label: "fuzz-client".to_owned(),
    }
}

fn server_payload(session_id: u64) -> ResponsePayload {
    ResponsePayload {
        session_id,
        server_time_us: NOW,
        accepted_mtu: DEFAULT_INNER_MTU,
        server_capabilities: Capabilities(Capabilities::IPV4 | Capabilities::IPV6),
        server_label: "fuzz-server".to_owned(),
    }
}

pub fn establish(data: &[u8]) -> (Established, Established) {
    let fixture = handshake_fixture();
    let mut payload = client_payload();
    if let Some(nonce) = data.get(..16) {
        payload.client_nonce.copy_from_slice(nonce);
    }
    let (hello, initiator) = start_handshake(&fixture.initiator, &payload).unwrap();
    let responder = accept_handshake(&fixture.responder, &hello.frame, NOW).unwrap();
    let (response, server) = responder.respond(server_payload(1)).unwrap();
    let client = initiator.finish(&response.frame, NOW).unwrap();
    (client, server)
}
