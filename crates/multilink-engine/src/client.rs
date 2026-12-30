//! Portable client engine state machine.

use std::collections::{BTreeMap, BTreeSet};

use multilink_proto::handshake::start_handshake;
use multilink_proto::{
    HandshakeInitiator, InitPayload, OuterFrame, PROTOCOL_VERSION_U16, PathSnapshot, RejectedReply,
    ReorderStats, SchedulerStats, SessionCloseReason, TransportStats, decode_outer_frame,
    encode_outer_frame, random_bytes,
};

use crate::config::{ClientConfig, ClientPathConfig};
use crate::error::EngineError;
use crate::session::{Arrival, CoreEvent, CoreOutput, SessionCore, SessionSettings};

const HANDSHAKE_RETRY_MAX_US: u64 = 4_000_000;

/// Coarse client connection state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    /// Not started or explicitly stopped.
    Idle,
    /// Handshake INIT/RESP in progress.
    Handshaking,
    /// Encrypted session established.
    Connected,
    /// Waiting before the next reconnect handshake attempt.
    Reconnecting,
}

/// Outbound datagram tagged with the local path socket to send it from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientOutbound {
    pub path_id: u8,
    pub datagram: Vec<u8>,
}

/// Client event emitted by engine operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientEvent {
    /// A handshake attempt started.
    HandshakeStarted { reconnect: bool },
    /// A handshake INIT retransmission was emitted.
    HandshakeRetry { attempt: u32 },
    /// Handshake failed or timed out.
    HandshakeFailed { reason: String },
    /// Session established with the server.
    Established { session_id: u64 },
    /// Reconnect attempt emitted.
    ReconnectAttempt,
    /// Existing session was lost and reconnect was scheduled.
    SessionLost,
    /// An internal error ended the session.
    SessionFailed { reason: String },
    /// Reconnect backoff scheduled.
    Reconnecting { backoff_us: u64 },
    /// Client was explicitly stopped.
    Stopped,
    /// Core session event.
    Core(CoreEvent),
}

/// Output of one client engine operation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientOutput {
    pub outbound: Vec<ClientOutbound>,
    pub delivered: Vec<Vec<u8>>,
    pub events: Vec<ClientEvent>,
}

/// Snapshot of client state for diagnostics/tests.
#[derive(Debug, Clone)]
pub struct ClientMetrics {
    pub state: ConnectionState,
    pub session_id: Option<u64>,
    pub paths: Vec<PathSnapshot>,
    pub scheduler: Option<SchedulerStats>,
    pub reorder: Option<ReorderStats>,
    pub transport: Option<TransportStats>,
    /// `PATH_ACK` frames received per configured path.
    pub path_acks_received: BTreeMap<u8, u64>,
    /// `PATH_HELLO` frames sent per configured path.
    pub path_hellos_sent: BTreeMap<u8, u64>,
    /// Packets of this session not sent because they were larger than the MTU.
    pub oversized_drops: u64,
    pub reconnect_attempts: u64,
    pub handshake_failures: u64,
}

/// A login that waits for the server's reply.
struct Login {
    pending: Box<HandshakeInitiator>,
    init: Vec<u8>,
    attempts_sent: u32,
    retry_delay_us: u64,
    next_retry_at_us: u64,
    reconnect_backoff_us: Option<u64>,
    /// Why the last reply was ignored.
    rejection: Option<String>,
}

enum ClientState {
    Idle,
    Handshaking(Login),
    Connected(Box<SessionCore>),
    Reconnecting {
        backoff_us: u64,
        next_attempt_at_us: u64,
    },
}

/// Portable MultiLink client engine.
pub struct ClientEngine {
    config: ClientConfig,
    state: ClientState,
    closed_paths: BTreeSet<u8>,
    reconnect_attempts: u64,
    handshake_failures: u64,
}

impl ClientEngine {
    /// Construct a client engine after validating configuration.
    pub fn new(config: ClientConfig) -> Result<Self, EngineError> {
        config.validate()?;
        Ok(Self {
            config,
            state: ClientState::Idle,
            closed_paths: BTreeSet::new(),
            reconnect_attempts: 0,
            handshake_failures: 0,
        })
    }

    /// Begin the initial handshake on the first open path. Retries use every
    /// open path.
    pub fn start(&mut self, now_us: u64) -> Result<ClientOutput, EngineError> {
        if !matches!(self.state, ClientState::Idle) {
            return Ok(ClientOutput::default());
        }
        let login = self.begin_login(now_us, None)?;
        let mut output = ClientOutput::default();
        output.outbound.push(ClientOutbound {
            path_id: self.first_path(),
            datagram: login.init.clone(),
        });
        self.state = ClientState::Handshaking(login);
        output
            .events
            .push(ClientEvent::HandshakeStarted { reconnect: false });
        Ok(output)
    }

    fn begin_login(
        &self,
        now_us: u64,
        reconnect_backoff_us: Option<u64>,
    ) -> Result<Login, EngineError> {
        let nonce = random_bytes::<16>().map_err(|error| EngineError::Random(error.to_string()))?;
        let payload = InitPayload {
            timestamp_us: now_us,
            client_nonce: nonce,
            proto_version: PROTOCOL_VERSION_U16,
            capabilities: self.config.capabilities,
            client_label: self.config.client_label.clone(),
        };
        let (hello, pending) = start_handshake(&self.config.initiator, &payload)?;
        let retry_delay_us = self.config.handshake_retry_initial_us;
        Ok(Login {
            pending: Box::new(pending),
            init: encode_outer_frame(&hello.frame)?,
            attempts_sent: 1,
            retry_delay_us,
            next_retry_at_us: now_us.saturating_add(retry_delay_us),
            reconnect_backoff_us,
            rejection: None,
        })
    }

    fn install_session(
        &self,
        established: multilink_proto::Established,
        now_us: u64,
    ) -> Result<(SessionCore, ClientOutput), EngineError> {
        let settings = SessionSettings::for_client(&self.config, established.accepted_mtu);
        let mut core = SessionCore::new(established, settings, now_us)?;
        let mut output = ClientOutput::default();
        let session_id = core.session_id();
        for path in self.open_paths() {
            core.configure_path(path.clone(), now_us);
        }
        let tick = core.tick(now_us)?;
        append_core_output(tick, &mut output);
        output.events.push(ClientEvent::Established { session_id });
        Ok((core, output))
    }

    fn open_paths(&self) -> impl Iterator<Item = &ClientPathConfig> {
        self.config
            .paths
            .iter()
            .filter(|path| !self.closed_paths.contains(&path.path_id))
    }

    fn first_path(&self) -> u8 {
        self.open_paths().next().map_or(0, |path| path.path_id)
    }

    fn configured_path(&self, path_id: u8) -> Result<&ClientPathConfig, EngineError> {
        self.config
            .paths
            .iter()
            .find(|path| path.path_id == path_id)
            .ok_or(EngineError::UnknownPath(path_id))
    }

    /// Stop using a path, for example because its adapter was removed. It
    /// stays closed across reconnects until `open_path`. The last open path
    /// cannot be closed; use `disconnect` instead.
    pub fn close_path(&mut self, path_id: u8, now_us: u64) -> Result<ClientOutput, EngineError> {
        self.configured_path(path_id)?;
        if self.open_paths().all(|path| path.path_id == path_id) {
            return Err(EngineError::LastPath(path_id));
        }
        self.closed_paths.insert(path_id);
        let mut output = ClientOutput::default();
        if let ClientState::Connected(core) = &mut self.state {
            append_core_output(core.close_path(path_id, now_us)?, &mut output);
        }
        Ok(output)
    }

    /// Report that the local socket of a path failed. The path stops carrying
    /// data until heartbeats succeed again.
    pub fn path_failed(&mut self, path_id: u8, now_us: u64) -> Result<(), EngineError> {
        self.configured_path(path_id)?;
        if let ClientState::Connected(core) = &mut self.state {
            core.path_failed(path_id, now_us);
        }
        Ok(())
    }

    /// Use a closed path again. The next `tick` introduces it to the server.
    pub fn open_path(&mut self, path_id: u8, now_us: u64) -> Result<(), EngineError> {
        let path = self.configured_path(path_id)?.clone();
        if self.closed_paths.remove(&path_id)
            && let ClientState::Connected(core) = &mut self.state
        {
            core.configure_path(path, now_us);
        }
        Ok(())
    }

    /// The socket of a path was replaced: tell the server about the new
    /// address. The path carries no data until the server has answered. A
    /// closed path is opened. The session continues on the other paths.
    pub fn move_path(
        &mut self,
        path_id: u8,
        if_index: u32,
        local_ip: [u8; 16],
        mtu: u16,
        now_us: u64,
    ) -> Result<(), EngineError> {
        let mut path = self.configured_path(path_id)?.clone();
        path.if_index = if_index;
        path.local_ip = local_ip;
        path.mtu = mtu;
        path.validate()?;
        if let Some(old) = self.config.paths.iter_mut().find(|p| p.path_id == path_id) {
            *old = path.clone();
        }
        self.closed_paths.remove(&path_id);
        if let ClientState::Connected(core) = &mut self.state {
            core.configure_path(path, now_us);
        }
        Ok(())
    }

    /// Feed one datagram received on the local socket for `ingress_path`.
    pub fn handle_datagram(
        &mut self,
        ingress_path: u8,
        datagram: &[u8],
        now_us: u64,
    ) -> Result<ClientOutput, EngineError> {
        let state = std::mem::replace(&mut self.state, ClientState::Idle);
        let mut output = ClientOutput::default();
        match state {
            ClientState::Idle | ClientState::Reconnecting { .. } => {
                self.state = state;
            }
            ClientState::Handshaking(login) => {
                self.handle_login_reply(login, datagram, now_us, &mut output);
            }
            ClientState::Connected(mut core) => {
                if core.setup_expired(now_us) {
                    self.on_session_lost(now_us, &mut output);
                    return Ok(output);
                }
                let result = core.handle_datagram(Arrival::Path(ingress_path), datagram, now_us);
                let core_output = match result {
                    Ok(core_output) => core_output,
                    Err(error) => {
                        self.on_session_error(&error, now_us, &mut output);
                        return Ok(output);
                    }
                };
                let closed = core_output
                    .events
                    .iter()
                    .any(|event| matches!(event, CoreEvent::SessionClose { .. }));
                append_core_output(core_output, &mut output);
                if closed {
                    self.on_session_lost(now_us, &mut output);
                } else {
                    self.state = ClientState::Connected(core);
                }
            }
        }
        Ok(output)
    }

    fn handle_login_reply(
        &mut self,
        mut login: Login,
        datagram: &[u8],
        now_us: u64,
        output: &mut ClientOutput,
    ) {
        let Ok(response @ OuterFrame::HandshakeResp { .. }) = decode_outer_frame(datagram) else {
            self.state = ClientState::Handshaking(login);
            return;
        };
        let error = match login.pending.try_finish(&response, now_us) {
            Ok(session)
                if !session
                    .peer_capabilities
                    .contains(multilink_proto::Capabilities::PATH_VALIDATION) =>
            {
                "server lacks PATH_VALIDATION; upgrade the server".to_owned()
            }
            Ok(established) => match self.install_session(established, now_us) {
                Ok((core, installed)) => {
                    self.state = ClientState::Connected(Box::new(core));
                    *output = installed;
                    return;
                }
                Err(error) => error.to_string(),
            },
            Err(RejectedReply {
                error,
                pending: Some(pending),
            }) => {
                login.pending = pending;
                login.rejection = Some(error.to_string());
                self.state = ClientState::Handshaking(login);
                return;
            }
            Err(rejected) => rejected.error.to_string(),
        };
        self.login_failed(error, now_us, login.reconnect_backoff_us, output);
    }

    fn login_failed(
        &mut self,
        reason: String,
        now_us: u64,
        reconnect_backoff_us: Option<u64>,
        output: &mut ClientOutput,
    ) {
        self.handshake_failures = self.handshake_failures.saturating_add(1);
        output.events.push(ClientEvent::HandshakeFailed { reason });
        if !self.config.reconnect_enabled {
            self.state = ClientState::Idle;
            return;
        }
        let backoff_us = match reconnect_backoff_us {
            Some(previous) => previous
                .saturating_mul(2)
                .min(self.config.reconnect_max_backoff_us)
                .max(self.config.reconnect_initial_backoff_us),
            None => self.config.reconnect_initial_backoff_us,
        };
        self.state = ClientState::Reconnecting {
            backoff_us,
            next_attempt_at_us: now_us.saturating_add(backoff_us),
        };
        output.events.push(ClientEvent::Reconnecting { backoff_us });
    }

    fn on_session_error(&mut self, error: &EngineError, now_us: u64, output: &mut ClientOutput) {
        output.events.push(ClientEvent::SessionFailed {
            reason: error.to_string(),
        });
        self.on_session_lost(now_us, output);
    }

    fn on_session_lost(&mut self, now_us: u64, output: &mut ClientOutput) {
        output.events.push(ClientEvent::SessionLost);
        if self.config.reconnect_enabled {
            let backoff_us = self.config.reconnect_initial_backoff_us;
            self.state = ClientState::Reconnecting {
                backoff_us,
                next_attempt_at_us: now_us.saturating_add(backoff_us),
            };
            output.events.push(ClientEvent::Reconnecting { backoff_us });
        } else {
            self.state = ClientState::Idle;
        }
    }

    /// Advance handshake timers, heartbeats, reorder timers and scheduler queues.
    pub fn tick(&mut self, now_us: u64) -> Result<ClientOutput, EngineError> {
        let state = std::mem::replace(&mut self.state, ClientState::Idle);
        let mut output = ClientOutput::default();
        match state {
            ClientState::Idle => {
                self.state = ClientState::Idle;
            }
            ClientState::Handshaking(mut login) => {
                if now_us < login.next_retry_at_us {
                    self.state = ClientState::Handshaking(login);
                } else if login.attempts_sent < self.config.handshake_max_attempts {
                    login.attempts_sent = login.attempts_sent.saturating_add(1);
                    login.retry_delay_us = login
                        .retry_delay_us
                        .saturating_mul(2)
                        .min(HANDSHAKE_RETRY_MAX_US);
                    login.next_retry_at_us = now_us.saturating_add(login.retry_delay_us);
                    // The first path may be the broken one.
                    for path in self.open_paths() {
                        output.outbound.push(ClientOutbound {
                            path_id: path.path_id,
                            datagram: login.init.clone(),
                        });
                    }
                    output.events.push(ClientEvent::HandshakeRetry {
                        attempt: login.attempts_sent,
                    });
                    self.state = ClientState::Handshaking(login);
                } else {
                    let reason = match login.rejection {
                        Some(rejection) => {
                            format!("handshake attempts exhausted, reply rejected: {rejection}")
                        }
                        None => "handshake attempts exhausted".to_owned(),
                    };
                    self.login_failed(reason, now_us, login.reconnect_backoff_us, &mut output);
                }
            }
            ClientState::Connected(mut core) => {
                if core.setup_expired(now_us) {
                    self.on_session_lost(now_us, &mut output);
                    return Ok(output);
                }
                let core_output = match core.tick(now_us) {
                    Ok(core_output) => core_output,
                    Err(error) => {
                        self.on_session_error(&error, now_us, &mut output);
                        return Ok(output);
                    }
                };
                let session_lost = self.config.reconnect_enabled && core.has_no_usable_path(now_us);
                append_core_output(core_output, &mut output);
                if session_lost {
                    self.on_session_lost(now_us, &mut output);
                } else {
                    self.state = ClientState::Connected(core);
                }
            }
            ClientState::Reconnecting {
                backoff_us,
                next_attempt_at_us,
            } => {
                if now_us >= next_attempt_at_us {
                    let login = match self.begin_login(now_us, Some(backoff_us)) {
                        Ok(login) => login,
                        Err(error) => {
                            let reason = error.to_string();
                            self.login_failed(reason, now_us, Some(backoff_us), &mut output);
                            return Ok(output);
                        }
                    };
                    self.reconnect_attempts = self.reconnect_attempts.saturating_add(1);
                    output.outbound.push(ClientOutbound {
                        path_id: self.first_path(),
                        datagram: login.init.clone(),
                    });
                    output.events.push(ClientEvent::ReconnectAttempt);
                    output
                        .events
                        .push(ClientEvent::HandshakeStarted { reconnect: true });
                    self.state = ClientState::Handshaking(login);
                } else {
                    self.state = ClientState::Reconnecting {
                        backoff_us,
                        next_attempt_at_us,
                    };
                }
            }
        }
        Ok(output)
    }

    /// Submit an inner IP packet to the scheduler for encrypted transmission.
    pub fn send_data(
        &mut self,
        payload: Vec<u8>,
        now_us: u64,
    ) -> Result<ClientOutput, EngineError> {
        let state = std::mem::replace(&mut self.state, ClientState::Idle);
        match state {
            ClientState::Connected(mut core) => {
                let core_output = match core.submit_data(payload, now_us) {
                    Ok(core_output) => core_output,
                    Err(error) => {
                        self.state = ClientState::Connected(core);
                        return Err(error);
                    }
                };
                let mut output = ClientOutput::default();
                let closed = core_output
                    .events
                    .iter()
                    .any(|event| matches!(event, CoreEvent::SessionClose { .. }));
                append_core_output(core_output, &mut output);
                if closed {
                    self.on_session_lost(now_us, &mut output);
                } else {
                    self.state = ClientState::Connected(core);
                }
                Ok(output)
            }
            other => {
                self.state = other;
                Err(EngineError::NotConnected)
            }
        }
    }

    /// Send `SESSION_CLOSE` if connected, then stop the client engine.
    pub fn disconnect(&mut self, now_us: u64) -> Result<ClientOutput, EngineError> {
        let state = std::mem::replace(&mut self.state, ClientState::Idle);
        let mut output = ClientOutput::default();
        if let ClientState::Connected(mut core) = state
            && let Some(path_id) = core.best_path()
            && let Ok(outbound) = core.send_session_close(
                path_id,
                SessionCloseReason::ClientShutdown,
                "disconnect",
                now_us,
            )
        {
            output.outbound.push(ClientOutbound {
                path_id: outbound.path_id,
                datagram: outbound.datagram,
            });
        }
        output.events.push(ClientEvent::Stopped);
        Ok(output)
    }

    /// Configured local path IDs in configuration order.
    pub fn configured_path_ids(&self) -> Vec<u8> {
        self.config.paths.iter().map(|path| path.path_id).collect()
    }

    /// Current connection state.
    pub fn connection_state(&self) -> ConnectionState {
        match self.state {
            ClientState::Idle => ConnectionState::Idle,
            ClientState::Handshaking(_) => ConnectionState::Handshaking,
            ClientState::Connected(_) => ConnectionState::Connected,
            ClientState::Reconnecting { .. } => ConnectionState::Reconnecting,
        }
    }

    /// Next timer deadline the caller should service with `tick`, if any.
    pub fn next_timer_us(&self) -> Option<u64> {
        match &self.state {
            ClientState::Idle => None,
            ClientState::Handshaking(login) => Some(login.next_retry_at_us),
            ClientState::Connected(core) => core.next_timer_us(),
            ClientState::Reconnecting {
                next_attempt_at_us, ..
            } => Some(*next_attempt_at_us),
        }
    }

    /// Largest inner packet that fits every path in use, while connected.
    pub fn mtu(&self) -> Option<u16> {
        match &self.state {
            ClientState::Connected(core) => Some(core.mtu()),
            _ => None,
        }
    }

    /// Snapshot current client state and metrics.
    pub fn metrics(&mut self, now_us: u64) -> ClientMetrics {
        let state = self.connection_state();
        let mut path_acks_received = BTreeMap::new();
        let mut path_hellos_sent = BTreeMap::new();
        for path in &self.config.paths {
            path_acks_received.insert(path.path_id, 0);
            path_hellos_sent.insert(path.path_id, 0);
        }
        let mut metrics = ClientMetrics {
            state,
            session_id: None,
            paths: Vec::new(),
            scheduler: None,
            reorder: None,
            transport: None,
            path_acks_received,
            path_hellos_sent,
            oversized_drops: 0,
            reconnect_attempts: self.reconnect_attempts,
            handshake_failures: self.handshake_failures,
        };
        if let ClientState::Connected(core) = &mut self.state {
            metrics.session_id = Some(core.session_id());
            metrics.oversized_drops = core.oversized_drops();
            metrics.paths = core.snapshots(now_us);
            metrics.scheduler = Some(core.scheduler_stats().clone());
            metrics.reorder = Some(core.reorder_stats().clone());
            metrics.transport = Some(core.transport_stats().clone());
            for path in &self.config.paths {
                metrics
                    .path_acks_received
                    .insert(path.path_id, core.path_ack_count(path.path_id));
                metrics
                    .path_hellos_sent
                    .insert(path.path_id, core.path_hello_count(path.path_id));
            }
        }
        metrics
    }
}

fn append_core_output(core_output: CoreOutput, output: &mut ClientOutput) {
    for outbound in core_output.outbound {
        output.outbound.push(ClientOutbound {
            path_id: outbound.path_id,
            datagram: outbound.datagram,
        });
    }
    output.delivered.extend(core_output.delivered);
    output
        .events
        .extend(core_output.events.into_iter().map(ClientEvent::Core));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{InnerAddressing, ServerConfig, ServerEngine};
    use multilink_proto::{InitiatorConfig, Psk, ResponderConfig, generate_static_keypair};

    const NOW: u64 = 1_000_000_000;

    fn engines() -> (ClientEngine, ServerEngine) {
        let client = generate_static_keypair().unwrap();
        let server = generate_static_keypair().unwrap();
        let psk = Psk::from_bytes([7; 32]);
        let config = ClientConfig::new(
            InitiatorConfig::new(&client, server.public, psk.clone()),
            "client",
            vec![ClientPathConfig::new(0, 1_000_000, 10_000)],
        );
        let responder = ResponderConfig::new(&server, vec![client.public], psk);
        let server = ServerConfig::new(responder, InnerAddressing::Unchecked, "server");
        (
            ClientEngine::new(config).unwrap(),
            ServerEngine::new(server).unwrap(),
        )
    }

    #[test]
    fn failing_to_build_a_login_is_retried() {
        let (mut client, _) = engines();
        client.state = ClientState::Reconnecting {
            backoff_us: 1_000,
            next_attempt_at_us: NOW,
        };
        let label = std::mem::replace(&mut client.config.client_label, "x".repeat(1_000));
        let output = client.tick(NOW).unwrap();
        assert!(matches!(
            output.events[0],
            ClientEvent::HandshakeFailed { .. }
        ));
        assert_eq!(client.connection_state(), ConnectionState::Reconnecting);

        client.config.client_label = label;
        client.tick(client.next_timer_us().unwrap()).unwrap();
        assert_eq!(client.connection_state(), ConnectionState::Handshaking);
    }

    #[test]
    fn failing_to_set_up_a_session_is_retried() {
        let (mut client, mut server) = engines();
        let init = client.start(NOW).unwrap().outbound.remove(0).datagram;
        let source = std::net::SocketAddr::from(([10, 0, 0, 1], 1));
        let reply = server.handle_datagram(source, &init, NOW).unwrap();
        client.config.reorder.max_packets = 0;
        let output = client
            .handle_datagram(0, &reply.outbound[0].datagram, NOW)
            .unwrap();
        assert!(matches!(
            output.events[0],
            ClientEvent::HandshakeFailed { .. }
        ));
        assert_eq!(client.connection_state(), ConnectionState::Reconnecting);
    }
}
