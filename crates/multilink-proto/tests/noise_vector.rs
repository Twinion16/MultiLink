//! Independent Noise test vector for the MultiLink cipher suite.
//!
//! Vector source: the `snow` crate test corpus (`tests/vectors/cacophony.txt`,
//! MIT OR Apache-2.0), entry `Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s` (originally
//! Cacophony Noise test vectors). This verifies that `snow` with the exact
//! handshake pattern/cipher/hash, PSK modifier location 2, fixed ephemeral keys
//! and prologue matches published ciphertexts and handshake hash. MultiLink's
//! own prologue/payload wrapper is covered separately by `handshake` tests.

use snow::params::NoiseParams;
use snow::{Builder, HandshakeState, TransportState};

fn hex_to_bytes(hex: &str) -> Vec<u8> {
    assert_eq!(hex.len() % 2, 0, "hex length must be even");
    let bytes = hex.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for index in (0..bytes.len()).step_by(2) {
        let high = hex_nibble(bytes[index]);
        let low = hex_nibble(bytes[index + 1]);
        out.push((high << 4) | low);
    }
    out
}

fn hex_nibble(byte: u8) -> u8 {
    match byte {
        b'0'..=b'9' => byte - b'0',
        b'a'..=b'f' => byte - b'a' + 10,
        b'A'..=b'F' => byte - b'A' + 10,
        _ => panic!("invalid hex digit"),
    }
}

fn message(state: &mut HandshakeState, payload: &[u8]) -> Vec<u8> {
    let mut buffer = vec![0u8; 65_535];
    let len = state
        .write_message(payload, &mut buffer)
        .expect("handshake write");
    buffer.truncate(len);
    buffer
}

fn open(state: &mut HandshakeState, ciphertext: &[u8]) -> Vec<u8> {
    let mut buffer = vec![0u8; 65_535];
    let len = state
        .read_message(ciphertext, &mut buffer)
        .expect("handshake read");
    buffer.truncate(len);
    buffer
}

#[test]
fn noise_ikpsk2_blake2s_matches_published_cacophony_vector() {
    let protocol = "Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s";
    let params: NoiseParams = protocol.parse().expect("valid Noise params");
    let prologue = hex_to_bytes("4a6f686e2047616c74"); // "John Galt"
    let psk = hex_to_bytes("54686973206973206d7920417573747269616e20706572737065637469766521");
    let psk: &[u8; 32] = psk.as_slice().try_into().expect("32-byte PSK");
    let init_static =
        hex_to_bytes("e61ef9919cde45dd5f82166404bd08e38bceb5dfdfded0a34c8df7ed542214d1");
    let init_ephemeral =
        hex_to_bytes("893e28b9dc6ca8d611ab664754b8ceb7bac5117349a4439a6b0569da977c464a");
    let init_remote_static =
        hex_to_bytes("31e0303fd6418d2f8c0e78b91f22e8caed0fbe48656dcf4767e4834f701b8f62");
    let resp_static =
        hex_to_bytes("4a3acbfdb163dec651dfa3194dece676d437029c62a408b4c5ea9114246e4893");
    let resp_ephemeral =
        hex_to_bytes("bbdb4cdbd309f1a1f2e1456967fe288cadd6f712d65dc7b7793d5e63da6b375b");
    let expected_hash =
        hex_to_bytes("f5191b875290abcd41347ac3622d9679688a7e980229cb937ef748336cfde0e5");

    let mut initiator = Builder::new(params.clone())
        .prologue(&prologue)
        .expect("prologue")
        .psk(2, psk)
        .expect("psk")
        .local_private_key(&init_static)
        .expect("init static")
        .remote_public_key(&init_remote_static)
        .expect("remote static")
        .fixed_ephemeral_key_for_testing_only(&init_ephemeral)
        .build_initiator()
        .expect("initiator");
    let mut responder = Builder::new(params)
        .prologue(&prologue)
        .expect("prologue")
        .psk(2, psk)
        .expect("psk")
        .local_private_key(&resp_static)
        .expect("resp static")
        .fixed_ephemeral_key_for_testing_only(&resp_ephemeral)
        .build_responder()
        .expect("responder");

    let expected = [
        (
            "4c756477696720766f6e204d69736573",
            "ca35def5ae56cec33dc2036731ab14896bc4c75dbb07a61f879f8e3afa4c7944001e21de9f98ddd8e2ad57527207feb56253c9c94a9e496782ecfcb2a75fbcaf1b52948cc48daefe660c62119ab5000980c84831215f2441eba616548e832985464cf17e51ee93109008399a21f7e13f",
        ),
        (
            "4d757272617920526f746862617264",
            "95ebc60d2b1fa672c1f46a8aa265ef51bfe38e7ccb39ec5be34069f144808843cb765f2caef0751b8f007572dab0322217755c0632f365717edbf34d33e87a",
        ),
    ];

    let payload0 = hex_to_bytes(expected[0].0);
    let cipher0 = message(&mut initiator, &payload0);
    assert_eq!(cipher0, hex_to_bytes(expected[0].1));
    assert_eq!(open(&mut responder, &cipher0), payload0);

    let payload1 = hex_to_bytes(expected[1].0);
    let cipher1 = message(&mut responder, &payload1);
    assert_eq!(cipher1, hex_to_bytes(expected[1].1));
    assert_eq!(open(&mut initiator, &cipher1), payload1);

    assert_eq!(initiator.get_handshake_hash(), expected_hash.as_slice());
    assert_eq!(responder.get_handshake_hash(), expected_hash.as_slice());

    let mut initiator: TransportState = initiator.into_transport_mode().expect("transport init");
    let mut responder: TransportState = responder.into_transport_mode().expect("transport resp");

    // Remaining vector messages alternate initiator -> responder -> initiator ->
    // responder and exercise the derived transport keys.
    let transport_vectors = [
        (
            "462e20412e20486179656b",
            "8153ca9833bc3c1b91a7e66e5f4d4f5b59bf9e64c2f20d15f0bba7",
        ),
        (
            "4361726c204d656e676572",
            "07af0c9c86e1b4e80f36b04ff7688d51141af3debd0332f0a705ef",
        ),
        (
            "4a65616e2d426170746973746520536179",
            "6ab1467c0448cc78394494abaaf23afce0e234315d6e2624dcbfa8a21c1c4d073d",
        ),
        (
            "457567656e2042f6686d20766f6e2042617765726b",
            "dfc346c0d2296ae6cf1acf6f12b8456a1dba228cf8d8b774aacf1c47fc53aa80ebc7a4c292",
        ),
    ];
    let mut buffer = vec![0u8; 65_535];
    for (index, (payload_hex, ciphertext_hex)) in transport_vectors.into_iter().enumerate() {
        let payload = hex_to_bytes(payload_hex);
        let expected_cipher = hex_to_bytes(ciphertext_hex);
        let (sender, receiver): (&mut TransportState, &mut TransportState) = if index % 2 == 0 {
            (&mut initiator, &mut responder)
        } else {
            (&mut responder, &mut initiator)
        };
        let len = sender
            .write_message(&payload, &mut buffer)
            .expect("transport write");
        assert_eq!(&buffer[..len], expected_cipher.as_slice());
        let mut opened = vec![0u8; 65_535];
        let opened_len = receiver
            .read_message(&expected_cipher, &mut opened)
            .expect("transport read");
        assert_eq!(&opened[..opened_len], payload.as_slice());
    }
}
