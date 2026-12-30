//! Portable server aggregation engine state machine.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use multilink_proto::handshake::accept_handshake;
use multilink_proto::{
    OuterFrame, PathSnapshot, PublicKey, ReorderStats, ResponsePayload, SchedulerStats,
    SessionCloseReason, TransportStats, decode_outer_frame, encode_outer_frame, random_bytes,
};

use crate::addressing::ipv4_endpoints;
use crate::config::ServerConfig;
use crate::error::EngineError;
use crate::session::{Arrival, CoreEvent, CoreOutput, SessionCore, SessionSettings};

const RATE_WINDOW_US: u64 = 1_000_000;
const MAX_TRACKED_RATE_IPS: usize = 4096;
/// How long a login may stay without its first packet.
const UNCONFIRMED_TIMEOUT_US: u64 = 10_000_000;

/// Outbound datagram addressed to a peer endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerOutbound {
    pub destination: SocketAddr,
    pub path_id: Option<u8>,
    pub datagram: Vec<u8>,
}

/// In-order inner packet delivered from one session to the OS tunnel device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerDelivery {
    pub session_id: u64,
    pub payload: Vec<u8>,
}

/// Server event emitted by engine operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerEvent {
    SessionEstablished {
        session_id: u64,
    },
    SessionClosed {
        session_id: u64,
    },
    SessionExpired {
        session_id: u64,
    },
    /// The same client logged in again and uses a newer session.
    SessionReplaced {
        session_id: u64,
    },
    /// An internal error ended this session.
    SessionFailed {
        session_id: u64,
        reason: String,
    },
    HandshakeRejected {
        reason: String,
    },
    RateLimited {
        source: IpAddr,
    },
    SessionLimitReached,
    MalformedDatagram,
    UnknownSession {
        session_id: u64,
    },
    Core {
        session_id: u64,
        event: CoreEvent,
    },
}

/// Output of one server engine operation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerOutput {
    pub outbound: Vec<ServerOutbound>,
    pub delivered: Vec<ServerDelivery>,
    pub events: Vec<ServerEvent>,
}

/// Per-session diagnostics snapshot.
#[derive(Debug, Clone)]
pub struct SessionMetrics {
    pub session_id: u64,
    /// The client's address inside the tunnel, if addresses are assigned.
    pub inner_address: Option<Ipv4Addr>,
    /// Largest inner packet that fits every path in use.
    pub mtu: u16,
    /// Packets dropped because the client does not own their source address.
    pub invalid_source_drops: u64,
    /// Packets not sent because they were larger than the MTU.
    pub oversized_drops: u64,
    pub paths: Vec<PathSnapshot>,
    pub scheduler: SchedulerStats,
    pub reorder: ReorderStats,
    pub transport: TransportStats,
    pub last_activity_us: u64,
}

/// Server diagnostics snapshot.
#[derive(Debug, Clone, Default)]
pub struct ServerMetrics {
    pub sessions: Vec<SessionMetrics>,
    pub malformed_datagrams: u64,
    pub handshake_accepts: u64,
    pub handshake_rejections: u64,
    pub rate_limited: u64,
    pub session_limit_hits: u64,
    pub unknown_session_drops: u64,
    /// Packets for an inner address without a session.
    pub no_route_drops: u64,
}

/// Latest accepted login of one client.
struct Login {
    timestamp_us: u64,
    init: Vec<u8>,
    response: Vec<u8>,
    session_id: u64,
}

struct ServerSession {
    core: SessionCore,
    client_key: PublicKey,
    /// The only source address the client may use. `None` means unchecked.
    inner_address: Option<Ipv4Addr>,
    invalid_source_drops: u64,
    /// The client has used this session.
    confirmed: bool,
    last_activity_us: u64,
}

#[derive(Default)]
struct HandshakeRateLimiter {
    global: VecDeque<u64>,
    per_ip: HashMap<IpAddr, VecDeque<u64>>,
}

impl HandshakeRateLimiter {
    fn prune(queue: &mut VecDeque<u64>, cutoff_us: Option<u64>) {
        let Some(cutoff_us) = cutoff_us else {
            return;
        };
        while queue
            .front()
            .is_some_and(|timestamp| *timestamp <= cutoff_us)
        {
            queue.pop_front();
        }
    }

    fn allow(&mut self, ip: IpAddr, now_us: u64, per_ip_limit: u32, global_limit: u32) -> bool {
        let cutoff_us = now_us.checked_sub(RATE_WINDOW_US);
        Self::prune(&mut self.global, cutoff_us);
        if self.per_ip.len() >= MAX_TRACKED_RATE_IPS && !self.per_ip.contains_key(&ip) {
            self.per_ip.retain(|_, queue| {
                Self::prune(queue, cutoff_us);
                !queue.is_empty()
            });
            if self.per_ip.len() >= MAX_TRACKED_RATE_IPS {
                return false;
            }
        }
        let (per_ip_ok, global_ok) = {
            let queue = self.per_ip.entry(ip).or_default();
            Self::prune(queue, cutoff_us);
            (
                (queue.len() as u64) < u64::from(per_ip_limit),
                (self.global.len() as u64) < u64::from(global_limit),
            )
        };
        let allowed = per_ip_ok && global_ok;
        if allowed {
            self.per_ip.entry(ip).or_default().push_back(now_us);
            self.global.push_back(now_us);
        } else if self.per_ip.get(&ip).is_some_and(VecDeque::is_empty) {
            self.per_ip.remove(&ip);
        }
        allowed
    }
}

/// Portable MultiLink aggregation server engine.
pub struct ServerEngine {
    config: ServerConfig,
    sessions: BTreeMap<u64, ServerSession>,
    /// One entry per allowlisted client at most.
    logins: HashMap<PublicKey, Login>,
    /// Session last used by the owner of an inner address. It may have ended.
    routes: HashMap<Ipv4Addr, u64>,
    rate_limiter: HandshakeRateLimiter,
    malformed_datagrams: u64,
    handshake_accepts: u64,
    handshake_rejections: u64,
    rate_limited: u64,
    session_limit_hits: u64,
    unknown_session_drops: u64,
    no_route_drops: u64,
}

impl ServerEngine {
    /// Construct a server engine after validating configuration.
    pub fn new(config: ServerConfig) -> Result<Self, EngineError> {
        config.validate()?;
        Ok(Self {
            config,
            sessions: BTreeMap::new(),
            logins: HashMap::new(),
            routes: HashMap::new(),
            rate_limiter: HandshakeRateLimiter::default(),
            malformed_datagrams: 0,
            handshake_accepts: 0,
            handshake_rejections: 0,
            rate_limited: 0,
            session_limit_hits: 0,
            unknown_session_drops: 0,
            no_route_drops: 0,
        })
    }

    /// Active session IDs in ascending order.
    pub fn session_ids(&self) -> Vec<u64> {
        self.sessions.keys().copied().collect()
    }

    /// Number of active sessions.
    pub fn session_count(&self) -> usize {
        self.sessions.len()
    }

    /// Handle one UDP datagram received from `source`.
    pub fn handle_datagram(
        &mut self,
        source: SocketAddr,
        datagram: &[u8],
        now_us: u64,
    ) -> Result<ServerOutput, EngineError> {
        let mut output = ServerOutput::default();
        let frame = match decode_outer_frame(datagram) {
            Ok(frame) => frame,
            Err(_) => {
                self.malformed_datagrams = self.malformed_datagrams.saturating_add(1);
                output.events.push(ServerEvent::MalformedDatagram);
                return Ok(output);
            }
        };
        match frame {
            OuterFrame::HandshakeInit { .. } => {
                self.handle_handshake(source, &frame, datagram, now_us, &mut output)?;
            }
            OuterFrame::HandshakeResp { .. } => {
                self.handshake_rejections = self.handshake_rejections.saturating_add(1);
                output.events.push(ServerEvent::HandshakeRejected {
                    reason: "unexpected HANDSHAKE_RESP".to_owned(),
                });
            }
            OuterFrame::Encrypted(encrypted) => {
                let session_id = encrypted.session_id;
                let Some(session) = self.sessions.get_mut(&session_id) else {
                    self.unknown_session_drops = self.unknown_session_drops.saturating_add(1);
                    output
                        .events
                        .push(ServerEvent::UnknownSession { session_id });
                    return Ok(output);
                };
                // A reply at the deadline cannot beat the expiry timer.
                if !session.confirmed
                    && now_us.saturating_sub(session.last_activity_us)
                        >= session_timeout_us(&self.config, false)
                {
                    return Ok(output);
                }
                let result =
                    session
                        .core
                        .handle_datagram(Arrival::Address(source), datagram, now_us);
                let core_output = match result {
                    Ok(core_output) => core_output,
                    Err(error) => {
                        self.fail_session(session_id, &error, &mut output);
                        return Ok(output);
                    }
                };
                let mut first_use = None;
                if core_output.peer_active {
                    session.last_activity_us = now_us;
                    if !session.confirmed {
                        session.confirmed = true;
                        first_use = Some(session.client_key);
                        if let Some(address) = session.inner_address {
                            self.routes.insert(address, session_id);
                        }
                    }
                }
                let closed = append_core_output(session_id, session, core_output, &mut output);
                if let Some(client_key) = first_use {
                    self.replace_sessions(client_key, session_id, &mut output);
                }
                if closed {
                    self.sessions.remove(&session_id);
                    output
                        .events
                        .push(ServerEvent::SessionClosed { session_id });
                }
            }
        }
        Ok(output)
    }

    fn fail_session(&mut self, session_id: u64, error: &EngineError, output: &mut ServerOutput) {
        self.sessions.remove(&session_id);
        output.events.push(ServerEvent::SessionFailed {
            session_id,
            reason: error.to_string(),
        });
    }

    /// Remove every session of a client except `keep`.
    fn replace_sessions(&mut self, client_key: PublicKey, keep: u64, output: &mut ServerOutput) {
        self.sessions.retain(|&session_id, session| {
            let replaced = session.client_key == client_key && session_id != keep;
            if replaced {
                output
                    .events
                    .push(ServerEvent::SessionReplaced { session_id });
            }
            !replaced
        });
    }

    /// Whether a client without a session may still get one.
    fn has_free_slot(&self, client_key: PublicKey) -> bool {
        let clients: HashSet<PublicKey> = self.sessions.values().map(|s| s.client_key).collect();
        clients.contains(&client_key) || clients.len() < self.config.max_sessions
    }

    fn reject_handshake(&mut self, reason: String, output: &mut ServerOutput) {
        self.handshake_rejections = self.handshake_rejections.saturating_add(1);
        output
            .events
            .push(ServerEvent::HandshakeRejected { reason });
    }

    fn handle_handshake(
        &mut self,
        source: SocketAddr,
        frame: &OuterFrame,
        datagram: &[u8],
        now_us: u64,
        output: &mut ServerOutput,
    ) -> Result<(), EngineError> {
        if !self.rate_limiter.allow(
            source.ip(),
            now_us,
            self.config.handshake_rate_per_ip_per_sec,
            self.config.handshake_rate_global_per_sec,
        ) {
            self.rate_limited = self.rate_limited.saturating_add(1);
            output.events.push(ServerEvent::RateLimited {
                source: source.ip(),
            });
            return Ok(());
        }
        // The client repeats one INIT until it gets a reply, possibly on
        // several paths. All copies get the same answer.
        if let Some(login) = self.logins.values().find(|login| login.init == datagram) {
            if self.sessions.contains_key(&login.session_id) {
                output.outbound.push(ServerOutbound {
                    destination: source,
                    path_id: None,
                    datagram: login.response.clone(),
                });
            }
            return Ok(());
        }
        let responder = match accept_handshake(&self.config.responder, frame, now_us) {
            Ok(responder) => responder,
            Err(error) => {
                self.handshake_rejections = self.handshake_rejections.saturating_add(1);
                output.events.push(ServerEvent::HandshakeRejected {
                    reason: error.to_string(),
                });
                return Ok(());
            }
        };
        if !responder
            .client_payload()
            .capabilities
            .contains(multilink_proto::Capabilities::PATH_VALIDATION)
        {
            self.reject_handshake(
                "client lacks PATH_VALIDATION; upgrade the client".to_owned(),
                output,
            );
            return Ok(());
        }
        let client_key = responder.client_key();
        let timestamp_us = responder.client_timestamp_us();
        if self
            .logins
            .get(&client_key)
            .is_some_and(|login| timestamp_us <= login.timestamp_us)
        {
            self.reject_handshake("older than the last login".to_owned(), output);
            return Ok(());
        }
        if !self.has_free_slot(client_key) {
            self.session_limit_hits = self.session_limit_hits.saturating_add(1);
            output.events.push(ServerEvent::SessionLimitReached);
            return Ok(());
        }
        let session_id = self.generate_session_id()?;
        let payload = ResponsePayload {
            session_id,
            server_time_us: now_us,
            accepted_mtu: self.config.accepted_mtu,
            server_capabilities: self.config.capabilities,
            server_label: self.config.server_label.clone(),
        };
        let (server_hello, established) = match responder.respond(payload) {
            Ok(result) => result,
            Err(error) => {
                self.handshake_rejections = self.handshake_rejections.saturating_add(1);
                output.events.push(ServerEvent::HandshakeRejected {
                    reason: error.to_string(),
                });
                return Ok(());
            }
        };
        let settings = SessionSettings::for_server(&self.config);
        let core = SessionCore::new(established, settings, now_us)?;
        // Keep a session in use until the new one has been used, but only one
        // login at a time that has not.
        self.sessions
            .retain(|_, session| session.confirmed || session.client_key != client_key);
        self.sessions.insert(
            session_id,
            ServerSession {
                core,
                client_key,
                inner_address: self.config.addressing.client(&client_key),
                invalid_source_drops: 0,
                confirmed: false,
                last_activity_us: now_us,
            },
        );
        self.handshake_accepts = self.handshake_accepts.saturating_add(1);
        let response = encode_outer_frame(&server_hello.frame)?;
        self.logins.insert(
            client_key,
            Login {
                timestamp_us,
                init: datagram.to_vec(),
                response: response.clone(),
                session_id,
            },
        );
        output.outbound.push(ServerOutbound {
            destination: source,
            path_id: None,
            datagram: response,
        });
        output
            .events
            .push(ServerEvent::SessionEstablished { session_id });
        Ok(())
    }

    fn generate_session_id(&self) -> Result<u64, EngineError> {
        for _ in 0..16 {
            let bytes =
                random_bytes::<8>().map_err(|error| EngineError::Random(error.to_string()))?;
            let session_id = u64::from_be_bytes(bytes);
            if session_id != 0 && !self.sessions.contains_key(&session_id) {
                return Ok(session_id);
            }
        }
        Err(EngineError::Random(
            "unable to generate a unique non-zero session id".to_owned(),
        ))
    }

    /// Submit return-path inner IP data for one session.
    pub fn send_data(
        &mut self,
        session_id: u64,
        payload: Vec<u8>,
        now_us: u64,
    ) -> Result<ServerOutput, EngineError> {
        let Some(session) = self.sessions.get_mut(&session_id) else {
            return Err(EngineError::UnknownSession(session_id));
        };
        let core_output = session.core.submit_data(payload, now_us)?;
        let mut output = ServerOutput::default();
        let closed = append_core_output(session_id, session, core_output, &mut output);
        if closed {
            self.sessions.remove(&session_id);
            output
                .events
                .push(ServerEvent::SessionClosed { session_id });
        }
        Ok(output)
    }

    /// Send an inner IPv4 packet to the client that owns its destination.
    /// Packets that no connected client owns, or that are larger than the
    /// client's MTU, are dropped and counted.
    pub fn route_packet(
        &mut self,
        packet: Vec<u8>,
        now_us: u64,
    ) -> Result<ServerOutput, EngineError> {
        let session_id = ipv4_endpoints(&packet)
            .and_then(|(_, destination)| self.routes.get(&destination).copied())
            .filter(|session_id| self.sessions.contains_key(session_id));
        let Some(session_id) = session_id else {
            self.no_route_drops = self.no_route_drops.saturating_add(1);
            return Ok(ServerOutput::default());
        };
        match self.send_data(session_id, packet, now_us) {
            Err(EngineError::PayloadTooLarge { .. }) => Ok(ServerOutput::default()),
            Err(error) => {
                let mut output = ServerOutput::default();
                self.fail_session(session_id, &error, &mut output);
                Ok(output)
            }
            sent => sent,
        }
    }

    /// Advance timers, heartbeats, reorder buffers and scheduler queues for all sessions.
    pub fn tick(&mut self, now_us: u64) -> Result<ServerOutput, EngineError> {
        let ids: Vec<u64> = self.sessions.keys().copied().collect();
        let mut output = ServerOutput::default();
        let mut closed = Vec::new();
        let mut expired = Vec::new();
        for session_id in ids {
            let Some(session) = self.sessions.get_mut(&session_id) else {
                continue;
            };
            let core_output = match session.core.tick(now_us) {
                Ok(core_output) => core_output,
                Err(error) => {
                    self.fail_session(session_id, &error, &mut output);
                    continue;
                }
            };
            let timeout_us = session_timeout_us(&self.config, session.confirmed);
            let session_closed = append_core_output(session_id, session, core_output, &mut output);
            if session_closed {
                closed.push(session_id);
            } else if now_us.saturating_sub(session.last_activity_us) >= timeout_us {
                expired.push(session_id);
            }
        }
        for session_id in closed {
            self.sessions.remove(&session_id);
            output
                .events
                .push(ServerEvent::SessionClosed { session_id });
        }
        for session_id in expired {
            self.sessions.remove(&session_id);
            output
                .events
                .push(ServerEvent::SessionExpired { session_id });
        }
        Ok(output)
    }

    /// When `tick` has work to do next. `None` without sessions.
    pub fn next_timer_us(&self) -> Option<u64> {
        self.sessions
            .values()
            .flat_map(|session| {
                let expiry = session
                    .last_activity_us
                    .saturating_add(session_timeout_us(&self.config, session.confirmed));
                [session.core.next_timer_us(), Some(expiry)]
            })
            .flatten()
            .min()
    }

    /// Say goodbye to every client and end all sessions.
    pub fn shutdown(&mut self, now_us: u64) -> ServerOutput {
        let mut output = ServerOutput::default();
        for (session_id, mut session) in std::mem::take(&mut self.sessions) {
            let outbound = session.core.close_session(
                SessionCloseReason::ServerShutdown,
                "server shutdown",
                now_us,
            );
            let core_output = CoreOutput {
                outbound,
                ..CoreOutput::default()
            };
            append_core_output(session_id, &mut session, core_output, &mut output);
            output
                .events
                .push(ServerEvent::SessionClosed { session_id });
        }
        output
    }

    /// Snapshot current server/session diagnostics.
    pub fn metrics(&mut self, now_us: u64) -> ServerMetrics {
        let mut sessions = Vec::with_capacity(self.sessions.len());
        for (&session_id, session) in &mut self.sessions {
            sessions.push(SessionMetrics {
                session_id,
                inner_address: session.inner_address,
                mtu: session.core.mtu(),
                oversized_drops: session.core.oversized_drops(),
                invalid_source_drops: session.invalid_source_drops,
                paths: session.core.snapshots(now_us),
                scheduler: session.core.scheduler_stats().clone(),
                reorder: session.core.reorder_stats().clone(),
                transport: session.core.transport_stats().clone(),
                last_activity_us: session.last_activity_us,
            });
        }
        ServerMetrics {
            sessions,
            malformed_datagrams: self.malformed_datagrams,
            handshake_accepts: self.handshake_accepts,
            handshake_rejections: self.handshake_rejections,
            rate_limited: self.rate_limited,
            session_limit_hits: self.session_limit_hits,
            unknown_session_drops: self.unknown_session_drops,
            no_route_drops: self.no_route_drops,
        }
    }
}

fn session_timeout_us(config: &ServerConfig, confirmed: bool) -> u64 {
    if confirmed {
        config.idle_timeout_us
    } else {
        config.idle_timeout_us.min(UNCONFIRMED_TIMEOUT_US)
    }
}

fn append_core_output(
    session_id: u64,
    session: &mut ServerSession,
    core_output: CoreOutput,
    output: &mut ServerOutput,
) -> bool {
    let mut closed = false;
    for outbound in core_output.outbound {
        if let Some(destination) = outbound.destination {
            output.outbound.push(ServerOutbound {
                destination,
                path_id: Some(outbound.path_id),
                datagram: outbound.datagram,
            });
        }
    }
    for payload in core_output.delivered {
        if let Some(owned) = session.inner_address
            && ipv4_endpoints(&payload).is_none_or(|(source, _)| source != owned)
        {
            session.invalid_source_drops = session.invalid_source_drops.saturating_add(1);
            continue;
        }
        output.delivered.push(ServerDelivery {
            session_id,
            payload,
        });
    }
    for event in core_output.events {
        if matches!(event, CoreEvent::SessionClose { .. }) {
            closed = true;
        }
        output.events.push(ServerEvent::Core { session_id, event });
    }
    closed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClientConfig, ClientEngine, ClientPathConfig, InnerAddressing};
    use multilink_proto::{InitiatorConfig, Psk, ResponderConfig, generate_static_keypair};

    #[test]
    fn error_in_one_session_does_not_stop_the_others() {
        let server_key = generate_static_keypair().unwrap();
        let clients: Vec<_> = (0..3).map(|_| generate_static_keypair().unwrap()).collect();
        let psk = Psk::from_bytes([7; 32]);
        let allowed = clients.iter().map(|key| key.public).collect();
        let responder = ResponderConfig::new(&server_key, allowed, psk.clone());
        let mut server = ServerEngine::new(ServerConfig::new(
            responder,
            InnerAddressing::Unchecked,
            "server",
        ))
        .unwrap();
        let now = 1_000_000_000;
        for (index, key) in clients.iter().enumerate() {
            let initiator = InitiatorConfig::new(key, server_key.public, psk.clone());
            let path = ClientPathConfig::new(0, 1_000_000, 10_000);
            let mut client =
                ClientEngine::new(ClientConfig::new(initiator, "client", vec![path])).unwrap();
            let source = SocketAddr::from(([10, 0, 0, 1], 1_000 + index as u16));
            let init = client.start(now).unwrap().outbound.remove(0).datagram;
            let reply = server.handle_datagram(source, &init, now).unwrap();
            let hello = client
                .handle_datagram(0, &reply.outbound[0].datagram, now)
                .unwrap()
                .outbound
                .remove(0);
            let challenge = server
                .handle_datagram(source, &hello.datagram, now)
                .unwrap()
                .outbound
                .remove(0);
            let proof = client
                .handle_datagram(0, &challenge.datagram, now)
                .unwrap()
                .outbound
                .remove(0);
            let ack = server
                .handle_datagram(source, &proof.datagram, now)
                .unwrap()
                .outbound
                .remove(0);
            client.handle_datagram(0, &ack.datagram, now).unwrap();
        }
        let failing = server.session_ids()[0];
        server.sessions.get_mut(&failing).unwrap().core.fail_tick = true;
        let output = server.tick(now + 1_000_000).unwrap();
        assert_eq!(output.outbound.len(), 2, "heartbeats of the others");
        assert_eq!(server.session_count(), 2);
        assert!(output.events.iter().any(|event| matches!(
            event,
            ServerEvent::SessionFailed { session_id, .. } if *session_id == failing
        )));
    }
}
