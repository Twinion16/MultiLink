#![no_main]
use libfuzzer_sys::fuzz_target;
use multilink_proto::{Body, InnerPacket, TransportSession};
fuzz_target!(|data: &[u8]| {
    if data.len() < 24 {
        return;
    }
    let (client, server) = multilink_fuzz::establish(data);
    let mut sender = TransportSession::from_established(client);
    let mut receiver = TransportSession::from_established(server);
    let _ = receiver.receive(data);
    let mut rest = data;
    let mut seq = 0;
    while let Some(&byte) = rest.first() {
        let len = (usize::from(byte % 16) + 1).min(rest.len());
        let (payload, tail) = rest.split_at(len);
        let packet = InnerPacket::new(0, seq, Body::Data(payload.to_vec()));
        let datagram = sender.send(&packet).unwrap();
        assert_eq!(receiver.receive(&datagram).unwrap().packet, packet);
        rest = tail;
        seq += 1;
    }
});
