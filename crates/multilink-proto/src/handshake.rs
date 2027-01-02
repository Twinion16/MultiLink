//! Noise `IKpsk2` handshake wrapper for MultiLink v1.
//!
//! Uses `snow` with `Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s`, prologue
//! `"MultiLink v1"`, a pinned peer static key and a required 32-byte PSK.
//! Handshake and response payloads are authenticated inside the Noise message;
//! the 4-byte `key_id` is only a lookup hint and is always verified.
//!
//! # Key-handling boundary
//!
//! Our own [`PrivateKey`] and [`Psk`] values (and the config/keypair types that
//! contain them) zeroize on drop through `zeroize`. `snow` 0.10.3 owns the
//! internal handshake and transport cipher state and has no Drop/zeroize API,
//! so ephemeral/static/derived secrets copied into [`HandshakeState`] and
//! [`TransportState`] are not wiped by this crate. Do not describe key handling
//! as fully zeroized.

use std::fmt;

use sha2::{Digest, Sha256};
use snow::params::{DHChoice, NoiseParams};
use snow::resolvers::{CryptoResolver, DefaultResolver};
use snow::{Builder, HandshakeState, TransportState};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::codec::{
    Capabilities, InitPayload, OuterFrame, ResponsePayload, decode_handshake_init_payload,
    decode_handshake_response_payload, encode_handshake_init_payload,
    encode_handshake_response_payload,
};
use crate::error::HandshakeError;
use crate::{
    HANDSHAKE_TIMESTAMP_TOLERANCE_US, KEY_ID_LEN, KEY_LEN, NOISE_PROTOCOL, PROLOGUE,
    PROTOCOL_VERSION_U16, PSK_LEN,
};

const HANDSHAKE_PAYLOAD_BUF_LEN: usize = 512;

/// First 4 bytes of SHA-256 of a client static public key.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KeyId([u8; KEY_ID_LEN]);

impl KeyId {
    /// Construct from bytes.
    pub const fn from_bytes(bytes: [u8; KEY_ID_LEN]) -> Self {
        Self(bytes)
    }

    /// Raw bytes.
    pub const fn as_bytes(&self) -> &[u8; KEY_ID_LEN] {
        &self.0
    }

    /// Raw bytes by value.
    pub const fn to_bytes(self) -> [u8; KEY_ID_LEN] {
        self.0
    }
}

impl fmt::Debug for KeyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "KeyId({})", hex(&self.0))
    }
}

impl fmt::Display for KeyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex(&self.0))
    }
}

/// Static X25519 public key.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct PublicKey([u8; KEY_LEN]);

impl PublicKey {
    /// Construct from raw bytes.
    pub const fn from_bytes(bytes: [u8; KEY_LEN]) -> Self {
        Self(bytes)
    }

    /// Raw bytes.
    pub const fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }

    /// Raw bytes by value.
    pub const fn to_bytes(self) -> [u8; KEY_LEN] {
        self.0
    }
}

impl fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PublicKey({})", hex(&self.0))
    }
}

/// Static X25519 private key. Debug output is redacted; memory is zeroized on drop.
#[derive(Clone, PartialEq, Eq)]
pub struct PrivateKey([u8; KEY_LEN]);

impl PrivateKey {
    /// Construct from raw bytes.
    pub const fn from_bytes(bytes: [u8; KEY_LEN]) -> Self {
        Self(bytes)
    }

    /// Raw bytes.
    pub const fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }
}

impl Zeroize for PrivateKey {
    fn zeroize(&mut self) {
        self.0.zeroize();
    }
}

impl Drop for PrivateKey {
    fn drop(&mut self) {
        self.zeroize();
    }
}

impl ZeroizeOnDrop for PrivateKey {}

impl fmt::Debug for PrivateKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PrivateKey(<redacted>)")
    }
}

/// Required 32-byte pre-shared key. Debug output is redacted; memory is zeroized on drop.
#[derive(Clone, PartialEq, Eq)]
pub struct Psk([u8; PSK_LEN]);

impl Psk {
    /// Construct from 32 bytes.
    pub const fn from_bytes(bytes: [u8; PSK_LEN]) -> Self {
        Self(bytes)
    }

    /// Raw bytes.
    pub const fn as_bytes(&self) -> &[u8; PSK_LEN] {
        &self.0
    }

    /// Generate a random PSK from the system RNG.
    pub fn generate() -> Result<Self, HandshakeError> {
        let mut bytes = random_bytes()?;
        let psk = Self(bytes);
        bytes.zeroize();
        Ok(psk)
    }
}

impl Zeroize for Psk {
    fn zeroize(&mut self) {
        self.0.zeroize();
    }
}

impl Drop for Psk {
    fn drop(&mut self) {
        self.zeroize();
    }
}

impl ZeroizeOnDrop for Psk {}

impl fmt::Debug for Psk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Psk(<redacted>)")
    }
}

/// Matching X25519 static keypair.
///
/// The private half zeroizes when dropped; the public half is not secret.
#[derive(Clone, Debug)]
pub struct StaticKeypair {
    /// Private key (never logged; zeroized on drop).
    pub private: PrivateKey,
    /// Public key.
    pub public: PublicKey,
}

impl Zeroize for StaticKeypair {
    fn zeroize(&mut self) {
        self.private.zeroize();
    }
}

impl ZeroizeOnDrop for StaticKeypair {}

/// Client-side handshake configuration.
///
/// Secret fields (`local_private_key`, `psk`) zeroize on drop.
#[derive(Clone, Debug)]
pub struct InitiatorConfig {
    /// Client static private key.
    pub local_private_key: PrivateKey,
    /// Client static public key matching `local_private_key`.
    pub local_public_key: PublicKey,
    /// Pinned server static public key.
    pub remote_public_key: PublicKey,
    /// Required deployment PSK.
    pub psk: Psk,
}

impl StaticKeypair {
    /// Calculate the public key that belongs to a stored private key.
    pub fn from_private(private: PrivateKey) -> Result<Self, HandshakeError> {
        let mut dh = DefaultResolver
            .resolve_dh(&DHChoice::Curve25519)
            .ok_or_else(|| HandshakeError::Noise("X25519 is not available".to_owned()))?;
        dh.set(private.as_bytes());
        let public = dh.pubkey().try_into();
        // Replace the resolver's private key before either return path.
        dh.set(&[0; KEY_LEN]);
        let public =
            public.map_err(|_| HandshakeError::Noise("unexpected X25519 key length".to_owned()))?;
        Ok(Self {
            private,
            public: PublicKey(public),
        })
    }
}

impl InitiatorConfig {
    /// Build a client configuration from a keypair, pinned server key and PSK.
    pub fn new(local: &StaticKeypair, remote_public_key: PublicKey, psk: Psk) -> Self {
        Self {
            local_private_key: local.private.clone(),
            local_public_key: local.public,
            remote_public_key,
            psk,
        }
    }
}

impl Zeroize for InitiatorConfig {
    fn zeroize(&mut self) {
        self.local_private_key.zeroize();
        self.psk.zeroize();
    }
}

impl ZeroizeOnDrop for InitiatorConfig {}

/// Server-side handshake configuration.
///
/// Secret fields (`local_private_key`, `psk`) zeroize on drop.
#[derive(Clone, Debug)]
pub struct ResponderConfig {
    /// Server static private key.
    pub local_private_key: PrivateKey,
    /// Allowlisted client static public keys.
    pub allowed_clients: Vec<PublicKey>,
    /// Required deployment PSK.
    pub psk: Psk,
}

impl ResponderConfig {
    /// Build a server configuration; only the private half of `local` is needed.
    pub fn new(local: &StaticKeypair, allowed_clients: Vec<PublicKey>, psk: Psk) -> Self {
        Self {
            local_private_key: local.private.clone(),
            allowed_clients,
            psk,
        }
    }
}

impl Zeroize for ResponderConfig {
    fn zeroize(&mut self) {
        self.local_private_key.zeroize();
        self.psk.zeroize();
    }
}

impl ZeroizeOnDrop for ResponderConfig {}

/// Serialized `HANDSHAKE_INIT` produced by the client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientHello {
    /// Lookup hint: SHA-256(client static public key)[..4].
    pub key_id: KeyId,
    /// Noise handshake message 1.
    pub noise_message: Vec<u8>,
    /// Payload carried inside the handshake message.
    pub payload: InitPayload,
    /// Ready-to-send outer frame.
    pub frame: OuterFrame,
}

/// Serialized `HANDSHAKE_RESP` produced by the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerHello {
    /// Lookup hint copied from the client INIT.
    pub key_id: KeyId,
    /// Noise handshake message 2.
    pub noise_message: Vec<u8>,
    /// Payload carried inside the handshake message.
    pub payload: ResponsePayload,
    /// Ready-to-send outer frame.
    pub frame: OuterFrame,
}

/// Established Noise transport keys and negotiated metadata.
pub struct Established {
    /// Server-assigned session ID.
    pub session_id: u64,
    /// Server-accepted inner MTU.
    pub accepted_mtu: u16,
    /// Peer capability bitmask.
    pub peer_capabilities: Capabilities,
    /// Peer diagnostic label.
    pub peer_label: String,
    /// Peer handshake timestamp (client timestamp on server, server timestamp on client).
    pub peer_timestamp_us: u64,
    /// Noise handshake hash.
    pub handshake_hash: [u8; 32],
    pub(crate) transport: TransportState,
    pub(crate) is_initiator: bool,
}

impl fmt::Debug for Established {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Established")
            .field("session_id", &self.session_id)
            .field("accepted_mtu", &self.accepted_mtu)
            .field("peer_capabilities", &self.peer_capabilities)
            .field("peer_label", &self.peer_label)
            .field("peer_timestamp_us", &self.peer_timestamp_us)
            .field("is_initiator", &self.is_initiator)
            .finish_non_exhaustive()
    }
}

impl Established {
    /// Whether this side was the Noise initiator (client).
    pub const fn is_initiator(&self) -> bool {
        self.is_initiator
    }
}

/// Pending initiator handshake state after sending `HANDSHAKE_INIT`.
pub struct HandshakeInitiator {
    state: HandshakeState,
    expected_key_id: KeyId,
    expected_remote_static: PublicKey,
}

impl fmt::Debug for HandshakeInitiator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HandshakeInitiator")
            .field("expected_key_id", &self.expected_key_id)
            .finish_non_exhaustive()
    }
}

/// Pending responder handshake state after accepting `HANDSHAKE_INIT`.
pub struct HandshakeResponder {
    state: HandshakeState,
    key_id: KeyId,
    client_key: PublicKey,
    client_payload: InitPayload,
}

impl fmt::Debug for HandshakeResponder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HandshakeResponder")
            .field("key_id", &self.key_id)
            .finish_non_exhaustive()
    }
}

impl HandshakeResponder {
    /// Authenticated client INIT payload accepted by this responder.
    pub fn client_payload(&self) -> &InitPayload {
        &self.client_payload
    }

    /// Key ID copied from the accepted INIT.
    pub const fn key_id(&self) -> KeyId {
        self.key_id
    }
}

/// Compute `key_id = SHA-256(public_key)[..4]`.
pub fn key_id(public_key: &PublicKey) -> KeyId {
    let digest = Sha256::digest(public_key.as_bytes());
    let mut out = [0u8; KEY_ID_LEN];
    out.copy_from_slice(&digest[..KEY_ID_LEN]);
    KeyId(out)
}

/// Draw `N` bytes from the operating-system CSPRNG.
pub fn random_bytes<const N: usize>() -> Result<[u8; N], HandshakeError> {
    let mut out = [0u8; N];
    if let Err(err) = getrandom::fill(&mut out) {
        out.zeroize();
        return Err(HandshakeError::RandomSource(err.to_string()));
    }
    Ok(out)
}

/// Generate a fresh X25519 static keypair using the operating-system RNG.
pub fn generate_static_keypair() -> Result<StaticKeypair, HandshakeError> {
    let params = noise_params()?;
    let mut keypair = Builder::new(params)
        .generate_keypair()
        .map_err(noise_error)?;
    if keypair.private.len() != KEY_LEN || keypair.public.len() != KEY_LEN {
        keypair.private.zeroize();
        return Err(HandshakeError::Noise(
            "unexpected X25519 key length".to_owned(),
        ));
    }
    let mut private = [0u8; KEY_LEN];
    let mut public = [0u8; KEY_LEN];
    private.copy_from_slice(&keypair.private);
    public.copy_from_slice(&keypair.public);
    // `snow::Keypair` stores the private key in a Vec; wipe that temporary copy.
    keypair.private.zeroize();
    let result = StaticKeypair {
        private: PrivateKey(private),
        public: PublicKey(public),
    };
    private.zeroize();
    Ok(result)
}

/// Begin the client handshake and encode `HANDSHAKE_INIT`.
pub fn start_handshake(
    config: &InitiatorConfig,
    payload: &InitPayload,
) -> Result<(ClientHello, HandshakeInitiator), HandshakeError> {
    start_handshake_with_ephemeral(config, payload, None)
}

fn start_handshake_with_ephemeral(
    config: &InitiatorConfig,
    payload: &InitPayload,
    ephemeral_override: Option<&[u8; KEY_LEN]>,
) -> Result<(ClientHello, HandshakeInitiator), HandshakeError> {
    let encoded_payload = encode_handshake_init_payload(payload)?;
    let mut state = build_handshake(
        &config.local_private_key,
        &config.remote_public_key,
        &config.psk,
        true,
        ephemeral_override,
    )?;
    let mut buffer = [0u8; HANDSHAKE_PAYLOAD_BUF_LEN];
    let written = state
        .write_message(&encoded_payload, &mut buffer)
        .map_err(noise_error)?;
    let noise_message = buffer[..written].to_vec();
    let key_id_value = key_id(&config.local_public_key);
    let frame = OuterFrame::HandshakeInit {
        key_id: key_id_value.to_bytes(),
        noise_message: noise_message.clone(),
    };
    let hello = ClientHello {
        key_id: key_id_value,
        noise_message,
        payload: payload.clone(),
        frame,
    };
    let pending = HandshakeInitiator {
        state,
        expected_key_id: key_id_value,
        expected_remote_static: config.remote_public_key,
    };
    Ok((hello, pending))
}

/// A `HANDSHAKE_RESP` that did not complete the handshake.
#[derive(Debug)]
pub struct RejectedReply {
    pub error: HandshakeError,
    /// Set when the reply was not authentic. Anyone can send such a reply, so
    /// the caller should keep waiting for the genuine one.
    pub pending: Option<Box<HandshakeInitiator>>,
}

impl HandshakeInitiator {
    /// Consume `HANDSHAKE_RESP`, authenticate the server and derive transport keys.
    pub fn finish(self, response: &OuterFrame, now_us: u64) -> Result<Established, HandshakeError> {
        Box::new(self)
            .try_finish(response, now_us)
            .map_err(|rejected| rejected.error)
    }

    /// Like [`Self::finish`], but a reply that is not authentic gives the
    /// pending handshake back.
    pub fn try_finish(
        mut self: Box<Self>,
        response: &OuterFrame,
        now_us: u64,
    ) -> Result<Established, RejectedReply> {
        match self.authenticate(response) {
            Ok(payload) => self
                .complete(&payload, now_us)
                .map_err(|error| RejectedReply {
                    error,
                    pending: None,
                }),
            Err(error) => Err(RejectedReply {
                error,
                pending: Some(self),
            }),
        }
    }

    /// Decrypt a reply. `snow` restores its state when this fails.
    fn authenticate(&mut self, response: &OuterFrame) -> Result<Vec<u8>, HandshakeError> {
        let (key_id_value, noise_message) = match response {
            OuterFrame::HandshakeResp {
                key_id,
                noise_message,
            } => (KeyId(*key_id), noise_message.as_slice()),
            other => {
                return Err(HandshakeError::WrongMessageType {
                    expected: "HANDSHAKE_RESP",
                    actual: frame_name(other),
                });
            }
        };
        if key_id_value != self.expected_key_id {
            return Err(HandshakeError::KeyIdMismatch {
                expected: self.expected_key_id.to_bytes(),
                actual: key_id_value.to_bytes(),
            });
        }
        let mut payload_buf = [0u8; HANDSHAKE_PAYLOAD_BUF_LEN];
        let payload_len = self
            .state
            .read_message(noise_message, &mut payload_buf)
            .map_err(noise_error)?;
        Ok(payload_buf[..payload_len].to_vec())
    }

    fn complete(self, payload: &[u8], now_us: u64) -> Result<Established, HandshakeError> {
        verify_remote_static(&self.state, &self.expected_remote_static)?;
        let payload = decode_handshake_response_payload(payload)?;
        if payload.session_id == 0 {
            return Err(HandshakeError::InvalidSessionId);
        }
        validate_timestamp(payload.server_time_us, now_us)?;
        if !self.state.is_handshake_finished() {
            return Err(HandshakeError::IncompleteHandshake);
        }
        let handshake_hash = handshake_hash(&self.state)?;
        let transport = self.state.into_transport_mode().map_err(noise_error)?;
        Ok(Established {
            session_id: payload.session_id,
            accepted_mtu: payload.accepted_mtu,
            peer_capabilities: payload.server_capabilities,
            peer_label: payload.server_label,
            peer_timestamp_us: payload.server_time_us,
            handshake_hash,
            transport,
            is_initiator: true,
        })
    }
}

/// Authenticate and accept a client `HANDSHAKE_INIT` frame.
pub fn accept_handshake(
    config: &ResponderConfig,
    init: &OuterFrame,
    now_us: u64,
) -> Result<HandshakeResponder, HandshakeError> {
    let (frame_key_id, noise_message) = match init {
        OuterFrame::HandshakeInit {
            key_id,
            noise_message,
        } => (KeyId(*key_id), noise_message.as_slice()),
        other => {
            return Err(HandshakeError::WrongMessageType {
                expected: "HANDSHAKE_INIT",
                actual: frame_name(other),
            });
        }
    };
    let allowed = config
        .allowed_clients
        .iter()
        .copied()
        .find(|candidate| key_id(candidate) == frame_key_id)
        .ok_or(HandshakeError::ClientNotAllowed)?;
    let mut state = build_handshake(
        &config.local_private_key,
        &allowed,
        &config.psk,
        false,
        None,
    )?;
    let mut payload_buf = [0u8; HANDSHAKE_PAYLOAD_BUF_LEN];
    let payload_len = state
        .read_message(noise_message, &mut payload_buf)
        .map_err(noise_error)?;
    verify_remote_static(&state, &allowed)?;
    let payload = decode_handshake_init_payload(&payload_buf[..payload_len])?;
    if payload.proto_version != PROTOCOL_VERSION_U16 {
        return Err(HandshakeError::UnsupportedProtocolVersion(
            payload.proto_version,
        ));
    }
    validate_timestamp(payload.timestamp_us, now_us)?;
    Ok(HandshakeResponder {
        state,
        key_id: frame_key_id,
        client_key: allowed,
        client_payload: payload,
    })
}

impl HandshakeResponder {
    /// Authenticated static key of the client.
    pub const fn client_key(&self) -> PublicKey {
        self.client_key
    }

    /// Time at which the client created its handshake.
    pub const fn client_timestamp_us(&self) -> u64 {
        self.client_payload.timestamp_us
    }

    /// Encode `HANDSHAKE_RESP` and derive both the server's and client's transport state.
    pub fn respond(
        mut self,
        payload: ResponsePayload,
    ) -> Result<(ServerHello, Established), HandshakeError> {
        if payload.session_id == 0 {
            return Err(HandshakeError::InvalidSessionId);
        }
        let encoded_payload = encode_handshake_response_payload(&payload)?;
        let mut buffer = [0u8; HANDSHAKE_PAYLOAD_BUF_LEN];
        let written = self
            .state
            .write_message(&encoded_payload, &mut buffer)
            .map_err(noise_error)?;
        if !self.state.is_handshake_finished() {
            return Err(HandshakeError::IncompleteHandshake);
        }
        let handshake_hash = handshake_hash(&self.state)?;
        let transport = self.state.into_transport_mode().map_err(noise_error)?;
        let noise_message = buffer[..written].to_vec();
        let hello = ServerHello {
            key_id: self.key_id,
            noise_message: noise_message.clone(),
            payload: payload.clone(),
            frame: OuterFrame::HandshakeResp {
                key_id: self.key_id.to_bytes(),
                noise_message,
            },
        };
        let established = Established {
            session_id: payload.session_id,
            accepted_mtu: payload.accepted_mtu,
            peer_capabilities: self.client_payload.capabilities,
            peer_label: self.client_payload.client_label,
            peer_timestamp_us: self.client_payload.timestamp_us,
            handshake_hash,
            transport,
            is_initiator: false,
        };
        Ok((hello, established))
    }
}

fn noise_params() -> Result<NoiseParams, HandshakeError> {
    NOISE_PROTOCOL
        .parse::<NoiseParams>()
        .map_err(|err| HandshakeError::Noise(format!("invalid Noise parameters: {err}")))
}

/// Noise modifier index of the required v1 PSK (`IKpsk2`).
///
/// `snow::Builder::psk` indexes the PSK lookup table by the numeric suffix of
/// the `psk` handshake modifier, so `IKpsk2` requires location `2`.
pub const PSK_MODIFIER_LOCATION: u8 = 2;

fn build_handshake(
    local_private_key: &PrivateKey,
    remote_public_key: &PublicKey,
    psk: &Psk,
    initiator: bool,
    ephemeral_override: Option<&[u8; KEY_LEN]>,
) -> Result<HandshakeState, HandshakeError> {
    let params = noise_params()?;
    let mut builder = Builder::new(params)
        .prologue(PROLOGUE)
        .map_err(noise_error)?
        .psk(PSK_MODIFIER_LOCATION, psk.as_bytes())
        .map_err(noise_error)?
        .local_private_key(local_private_key.as_bytes())
        .map_err(noise_error)?
        .remote_public_key(remote_public_key.as_bytes())
        .map_err(noise_error)?;
    if let Some(ephemeral) = ephemeral_override {
        builder = builder.fixed_ephemeral_key_for_testing_only(ephemeral);
    }
    if initiator {
        builder.build_initiator()
    } else {
        builder.build_responder()
    }
    .map_err(noise_error)
}

fn verify_remote_static(
    state: &HandshakeState,
    expected: &PublicKey,
) -> Result<(), HandshakeError> {
    let remote = state
        .get_remote_static()
        .ok_or(HandshakeError::MissingRemoteStatic)?;
    if remote != expected.as_bytes() {
        return Err(HandshakeError::RemoteStaticMismatch);
    }
    Ok(())
}

fn handshake_hash(state: &HandshakeState) -> Result<[u8; 32], HandshakeError> {
    state
        .get_handshake_hash()
        .try_into()
        .map_err(|_| HandshakeError::Noise("unexpected handshake hash length".to_owned()))
}

fn validate_timestamp(timestamp_us: u64, now_us: u64) -> Result<(), HandshakeError> {
    let skew_us = timestamp_us.abs_diff(now_us);
    if skew_us > HANDSHAKE_TIMESTAMP_TOLERANCE_US {
        Err(HandshakeError::TimestampOutOfRange { skew_us })
    } else {
        Ok(())
    }
}

fn frame_name(frame: &OuterFrame) -> &'static str {
    match frame {
        OuterFrame::HandshakeInit { .. } => "HANDSHAKE_INIT",
        OuterFrame::HandshakeResp { .. } => "HANDSHAKE_RESP",
        OuterFrame::Encrypted(frame) => frame.outer_type.name(),
    }
}

fn noise_error(err: snow::Error) -> HandshakeError {
    HandshakeError::Noise(err.to_string())
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DEFAULT_INNER_MTU, SessionCloseReason, decode_outer_frame, encode_outer_frame};

    const NOW: u64 = 1_800_000_000_000_000;

    struct Fixture {
        client: StaticKeypair,
        server: StaticKeypair,
        initiator_config: InitiatorConfig,
        responder_config: ResponderConfig,
        psk: Psk,
    }

    fn fixture() -> Fixture {
        let client = generate_static_keypair().expect("client keypair");
        let server = generate_static_keypair().expect("server keypair");
        let psk = Psk::from_bytes([0x5Au8; 32]);
        let initiator_config = InitiatorConfig::new(&client, server.public, psk.clone());
        let responder_config = ResponderConfig::new(&server, vec![client.public], psk.clone());
        Fixture {
            client,
            server,
            initiator_config,
            responder_config,
            psk,
        }
    }

    fn init_payload(timestamp_us: u64) -> InitPayload {
        InitPayload {
            timestamp_us,
            client_nonce: [0x11u8; 16],
            proto_version: PROTOCOL_VERSION_U16,
            capabilities: Capabilities::V1_CLIENT,
            client_label: "test-laptop".to_owned(),
        }
    }

    fn response_payload(session_id: u64, server_time_us: u64) -> ResponsePayload {
        ResponsePayload {
            session_id,
            server_time_us,
            accepted_mtu: DEFAULT_INNER_MTU,
            server_capabilities: Capabilities(Capabilities::IPV4 | Capabilities::IPV6),
            server_label: "test-server".to_owned(),
        }
    }

    fn complete(
        fixture: &Fixture,
        init_time: u64,
        server_now: u64,
        client_now: u64,
    ) -> Result<(Established, Established), HandshakeError> {
        let (hello, initiator) =
            start_handshake(&fixture.initiator_config, &init_payload(init_time))?;
        let json = encode_outer_frame(&hello.frame).unwrap();
        let decoded = decode_outer_frame(&json).unwrap();
        let responder = accept_handshake(&fixture.responder_config, &decoded, server_now)?;
        let (server_hello, server_est) =
            responder.respond(response_payload(0x1122_3344_5566_7788, server_now))?;
        let client_json = encode_outer_frame(&server_hello.frame).unwrap();
        let client_decoded = decode_outer_frame(&client_json).unwrap();
        let client_est = initiator.finish(&client_decoded, client_now)?;
        Ok((client_est, server_est))
    }

    #[test]
    fn valid_handshake_establishes_matching_session_metadata() {
        let fixture = fixture();
        let (client, server) = complete(&fixture, NOW, NOW, NOW).expect("handshake");
        assert!(client.is_initiator());
        assert!(!server.is_initiator());
        assert_eq!(client.session_id, server.session_id);
        assert_eq!(client.accepted_mtu, DEFAULT_INNER_MTU);
        assert_eq!(client.peer_label, "test-server");
        assert_eq!(server.peer_label, "test-laptop");
        assert_eq!(client.handshake_hash, server.handshake_hash);
        assert_eq!(
            client.peer_capabilities.bits(),
            Capabilities::IPV4 | Capabilities::IPV6
        );
        assert!(server.peer_capabilities.ipv4());
    }

    #[test]
    fn generated_public_key_matches_key_id_prefix() {
        let fixture = fixture();
        let id = key_id(&fixture.client.public);
        let digest = Sha256::digest(fixture.client.public.as_bytes());
        assert_eq!(id.as_bytes(), &digest[..4]);
    }

    #[test]
    fn rejects_unknown_client_allowlist() {
        let fixture = fixture();
        let stranger = generate_static_keypair().unwrap();
        let mut config = fixture.responder_config.clone();
        config.allowed_clients = vec![stranger.public];
        let (hello, _) = start_handshake(&fixture.initiator_config, &init_payload(NOW)).unwrap();
        assert_eq!(
            accept_handshake(&config, &hello.frame, NOW).unwrap_err(),
            HandshakeError::ClientNotAllowed
        );
    }

    #[test]
    fn rejects_wrong_server_key() {
        let fixture = fixture();
        let wrong_server = generate_static_keypair().unwrap();

        // A client pinned to the wrong server key encrypts its INIT to a key
        // the real server does not hold; the real server fails closed.
        let wrong_client_config =
            InitiatorConfig::new(&fixture.client, wrong_server.public, fixture.psk.clone());
        let (hello, _) = start_handshake(&wrong_client_config, &init_payload(NOW)).unwrap();
        assert!(matches!(
            accept_handshake(&fixture.responder_config, &hello.frame, NOW),
            Err(HandshakeError::Noise(_))
        ));

        // Conversely, a server holding an unpinned static key cannot decrypt a
        // client INIT pinned to the legitimate server key.
        let wrong_responder = ResponderConfig::new(
            &wrong_server,
            vec![fixture.client.public],
            fixture.psk.clone(),
        );
        let (right_hello, _) =
            start_handshake(&fixture.initiator_config, &init_payload(NOW)).unwrap();
        assert!(matches!(
            accept_handshake(&wrong_responder, &right_hello.frame, NOW),
            Err(HandshakeError::Noise(_))
        ));
    }

    #[test]
    fn rejects_wrong_psk() {
        let fixture = fixture();
        let wrong_psk = Psk::from_bytes([0xA5u8; 32]);
        let (hello, initiator) =
            start_handshake(&fixture.initiator_config, &init_payload(NOW)).unwrap();
        let mut server_config = fixture.responder_config.clone();
        server_config.psk = wrong_psk;
        // IKpsk2 mixes the PSK into response message 2, so the responder can
        // decrypt INIT message 1 but the initiator rejects the response that
        // was produced with a different PSK. No transport session is usable.
        let responder = accept_handshake(&server_config, &hello.frame, NOW).unwrap();
        let (response, _serverside) = responder.respond(response_payload(5, NOW)).unwrap();
        assert!(matches!(
            initiator.finish(&response.frame, NOW),
            Err(HandshakeError::Noise(_))
        ));
    }

    #[test]
    fn rejects_wrong_client_key_on_server_side() {
        let fixture = fixture();
        // Allowlist contains client key; initiator actually uses a different key.
        let other = generate_static_keypair().unwrap();
        let wrong_init = InitiatorConfig::new(&other, fixture.server.public, fixture.psk.clone());
        let (hello, _) = start_handshake(&wrong_init, &init_payload(NOW)).unwrap();
        assert_eq!(
            accept_handshake(&fixture.responder_config, &hello.frame, NOW).unwrap_err(),
            HandshakeError::ClientNotAllowed
        );
        // Even if key_id points at the allowlisted client key, the Noise
        // message carries the wrong static key and fails closed.
        let mut forged_hello = hello.clone();
        forged_hello.frame = OuterFrame::HandshakeInit {
            key_id: key_id(&fixture.client.public).to_bytes(),
            noise_message: hello.noise_message.clone(),
        };
        assert_eq!(
            accept_handshake(&fixture.responder_config, &forged_hello.frame, NOW).unwrap_err(),
            HandshakeError::RemoteStaticMismatch
        );
    }

    #[test]
    fn rejects_timestamps_outside_120_seconds() {
        let fixture = fixture();
        let tolerance = HANDSHAKE_TIMESTAMP_TOLERANCE_US;
        for (init_time, server_now) in [
            (NOW - tolerance - 1, NOW),
            (NOW + tolerance + 1, NOW),
            (NOW, NOW + tolerance + 1),
            (NOW, NOW.saturating_sub(tolerance + 1)),
        ] {
            assert!(matches!(
                complete(&fixture, init_time, server_now, NOW),
                Err(HandshakeError::TimestampOutOfRange { .. })
            ));
        }
        // Exact boundary is accepted end to end.
        let payload = init_payload(NOW - tolerance);
        let (hello, initiator) = start_handshake(&fixture.initiator_config, &payload).unwrap();
        let responder = accept_handshake(&fixture.responder_config, &hello.frame, NOW).unwrap();
        let (response, _) = responder.respond(response_payload(7, NOW)).unwrap();
        let established = initiator
            .finish(&response.frame, NOW)
            .expect("boundary timestamp accepted");
        assert_eq!(established.session_id, 7);
    }

    #[test]
    fn boundary_tolerance_is_checked_on_both_sides() {
        let fixture = fixture();
        let tolerance = HANDSHAKE_TIMESTAMP_TOLERANCE_US;

        // Server accepts INIT exactly at -tolerance.
        let (hello, initiator) =
            start_handshake(&fixture.initiator_config, &init_payload(NOW - tolerance)).unwrap();
        let responder = accept_handshake(&fixture.responder_config, &hello.frame, NOW).unwrap();
        let (response, _) = responder.respond(response_payload(42, NOW)).unwrap();
        initiator
            .finish(&response.frame, NOW)
            .expect("client accepts fresh response");

        // Client rejects RESP whose server_time is outside tolerance.
        let (hello, initiator) =
            start_handshake(&fixture.initiator_config, &init_payload(NOW)).unwrap();
        let responder = accept_handshake(&fixture.responder_config, &hello.frame, NOW).unwrap();
        let (response, _) = responder
            .respond(response_payload(43, NOW + tolerance + 1))
            .unwrap();
        assert_eq!(
            initiator.finish(&response.frame, NOW).unwrap_err(),
            HandshakeError::TimestampOutOfRange {
                skew_us: tolerance + 1
            }
        );
    }

    #[test]
    fn rejects_tampered_handshake_messages_and_key_id_mismatch() {
        let fixture = fixture();
        let (hello, initiator) =
            start_handshake(&fixture.initiator_config, &init_payload(NOW)).unwrap();
        let mut tampered = match hello.frame.clone() {
            OuterFrame::HandshakeInit {
                key_id,
                noise_message,
            } => {
                let mut bytes = noise_message;
                let last = bytes.len() - 1;
                bytes[last] ^= 0x80;
                OuterFrame::HandshakeInit {
                    key_id,
                    noise_message: bytes,
                }
            }
            _ => unreachable!(),
        };
        assert!(matches!(
            accept_handshake(&fixture.responder_config, &tampered, NOW),
            Err(HandshakeError::Noise(_))
        ));
        // Restore and obtain a valid response.
        tampered = hello.frame.clone();
        let responder = accept_handshake(&fixture.responder_config, &tampered, NOW).unwrap();
        let (response, _) = responder.respond(response_payload(9, NOW)).unwrap();
        let mut bad_key_id = response.frame.clone();
        if let OuterFrame::HandshakeResp { key_id, .. } = &mut bad_key_id {
            key_id[0] ^= 0xff;
        }
        assert!(matches!(
            initiator.finish(&bad_key_id, NOW),
            Err(HandshakeError::KeyIdMismatch { .. })
        ));
    }

    #[test]
    fn rejects_zero_session_id_and_wrong_message_types() {
        let fixture = fixture();
        let (hello, initiator) =
            start_handshake(&fixture.initiator_config, &init_payload(NOW)).unwrap();
        assert!(matches!(
            accept_handshake(&fixture.responder_config, &hello.frame.clone(), NOW)
                .and_then(|responder| responder.respond(response_payload(0, NOW)).map(|(h, _)| h)),
            Err(HandshakeError::InvalidSessionId)
        ));
        let wrong = OuterFrame::Encrypted(crate::EncryptedFrame {
            outer_type: crate::OuterType::Data,
            session_id: 1,
            seq: 0,
            ciphertext: vec![0u8; 40],
        });
        assert_eq!(
            initiator.finish(&wrong, NOW).unwrap_err(),
            HandshakeError::WrongMessageType {
                expected: "HANDSHAKE_RESP",
                actual: "DATA"
            }
        );
        let responder = accept_handshake(&fixture.responder_config, &hello.frame, NOW).unwrap();
        assert_eq!(
            accept_handshake(&fixture.responder_config, &wrong, NOW).unwrap_err(),
            HandshakeError::WrongMessageType {
                expected: "HANDSHAKE_INIT",
                actual: "DATA"
            }
        );
        assert_eq!(
            responder
                .respond(response_payload(1, NOW))
                .unwrap()
                .1
                .session_id,
            1
        );
    }

    #[test]
    fn rejects_unsupported_protocol_version() {
        let fixture = fixture();
        let mut payload = init_payload(NOW);
        payload.proto_version = PROTOCOL_VERSION_U16 + 1;
        let (hello, _) = start_handshake(&fixture.initiator_config, &payload).unwrap();
        assert_eq!(
            accept_handshake(&fixture.responder_config, &hello.frame, NOW).unwrap_err(),
            HandshakeError::UnsupportedProtocolVersion(PROTOCOL_VERSION_U16 + 1)
        );
    }

    #[test]
    fn sensitive_types_redact_debug_output() {
        let fixture = fixture();
        let secret = hex(fixture.psk.as_bytes());
        let private = hex(fixture.client.private.as_bytes());
        assert!(!format!("{:?}", fixture.psk).contains(&secret));
        assert!(!format!("{:?}", fixture.client.private).contains(&private));
        assert!(!format!("{:?}", fixture.initiator_config).contains(&secret));
        assert!(!format!("{:?}", fixture.responder_config).contains(&secret));
        assert!(format!("{:?}", fixture.psk).contains("redacted"));
    }

    #[test]
    fn own_secret_types_zeroize_and_mark_zeroize_on_drop() {
        fn assert_zeroize_on_drop<T: zeroize::ZeroizeOnDrop>() {}
        assert_zeroize_on_drop::<PrivateKey>();
        assert_zeroize_on_drop::<Psk>();
        assert_zeroize_on_drop::<StaticKeypair>();
        assert_zeroize_on_drop::<InitiatorConfig>();
        assert_zeroize_on_drop::<ResponderConfig>();

        let mut private = PrivateKey::from_bytes([0x11u8; KEY_LEN]);
        zeroize::Zeroize::zeroize(&mut private);
        assert_eq!(private.as_bytes(), &[0u8; KEY_LEN]);

        let mut psk = Psk::from_bytes([0x22u8; PSK_LEN]);
        zeroize::Zeroize::zeroize(&mut psk);
        assert_eq!(psk.as_bytes(), &[0u8; PSK_LEN]);

        let mut pair = StaticKeypair {
            private: PrivateKey::from_bytes([0x33u8; KEY_LEN]),
            public: PublicKey::from_bytes([0x44u8; KEY_LEN]),
        };
        zeroize::Zeroize::zeroize(&mut pair);
        assert_eq!(pair.private.as_bytes(), &[0u8; KEY_LEN]);
        assert_eq!(pair.public.as_bytes(), &[0x44u8; KEY_LEN]);

        let fixture = fixture();
        let mut initiator = fixture.initiator_config.clone();
        let mut responder = fixture.responder_config.clone();
        zeroize::Zeroize::zeroize(&mut initiator);
        zeroize::Zeroize::zeroize(&mut responder);
        assert_eq!(initiator.local_private_key.as_bytes(), &[0u8; KEY_LEN]);
        assert_eq!(initiator.psk.as_bytes(), &[0u8; PSK_LEN]);
        assert_eq!(responder.local_private_key.as_bytes(), &[0u8; KEY_LEN]);
        assert_eq!(responder.psk.as_bytes(), &[0u8; PSK_LEN]);
    }

    #[test]
    fn fixed_ephemeral_handshake_is_deterministic() {
        let fixture = fixture();
        let payload = init_payload(NOW);
        let ephemeral = [0x42u8; 32];
        let (first, _) =
            start_handshake_with_ephemeral(&fixture.initiator_config, &payload, Some(&ephemeral))
                .unwrap();
        let (second, _) =
            start_handshake_with_ephemeral(&fixture.initiator_config, &payload, Some(&ephemeral))
                .unwrap();
        assert_eq!(first, second);
        // IK message 1: 32-byte ephemeral + 48-byte encrypted static +
        // (42-byte payload + 16-byte tag).
        assert_eq!(first.noise_message.len(), 138);
    }

    #[test]
    fn full_handshake_works_with_fresh_random_keys_and_psk() {
        let client = generate_static_keypair().unwrap();
        let server = generate_static_keypair().unwrap();
        let psk = Psk::generate().unwrap();
        let initiator_config = InitiatorConfig::new(&client, server.public, psk.clone());
        let responder_config = ResponderConfig::new(&server, vec![client.public], psk);
        let (hello, initiator) = start_handshake(&initiator_config, &init_payload(NOW)).unwrap();
        let responder = accept_handshake(&responder_config, &hello.frame, NOW).unwrap();
        let (response, server_est) = responder
            .respond(response_payload(0xA1B2_C3D4_E5F6_0718, NOW))
            .unwrap();
        let client_est = initiator.finish(&response.frame, NOW).unwrap();
        assert_eq!(client_est.handshake_hash, server_est.handshake_hash);
        assert_eq!(server_est.session_id, 0xA1B2_C3D4_E5F6_0718);
    }

    #[test]
    fn timestamp_boundary_exact_120s_accepts_both_directions() {
        let fixture = fixture();
        let tolerance = HANDSHAKE_TIMESTAMP_TOLERANCE_US;
        let (hello, initiator) =
            start_handshake(&fixture.initiator_config, &init_payload(NOW + tolerance)).unwrap();
        let responder = accept_handshake(&fixture.responder_config, &hello.frame, NOW).unwrap();
        let (response, _) = responder
            .respond(response_payload(77, NOW - tolerance))
            .unwrap();
        let est = initiator.finish(&response.frame, NOW).expect("boundary");
        assert_eq!(est.session_id, 77);
    }

    #[test]
    fn config_constructors_keep_client_keypair_public_key() {
        let fixture = fixture();
        let id = key_id(&fixture.client.public);
        assert_eq!(key_id(&fixture.initiator_config.local_public_key), id);
        assert_eq!(
            fixture.initiator_config.remote_public_key,
            fixture.server.public
        );
        let _ = SessionCloseReason::Normal;
    }

    #[test]
    fn the_public_key_follows_from_the_private_key() {
        let pair = generate_static_keypair().unwrap();
        let derived = StaticKeypair::from_private(pair.private.clone()).unwrap();
        assert_eq!(derived.public, pair.public);
    }
}
