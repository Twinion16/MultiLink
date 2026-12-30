//! Structured log: one JSON object per line. No key, PSK, address or packet
//! reaches this module.

use std::io::Write;

use multilink_engine::{ClientEvent, CoreEvent};
use multilink_proto::PathAckStatus;
use serde_json::{Map, Value, json};

use crate::status::health_name;

#[derive(Debug, Clone, Copy)]
pub(crate) enum Level {
    Info,
    Warning,
    Error,
}

pub(crate) struct Journal<W>(pub W);

impl<W: Write> Journal<W> {
    /// Write one line. A log that cannot be written must not stop the tunnel.
    pub fn write(&mut self, now_us: u64, level: Level, event: &str, details: Value) {
        let level = match level {
            Level::Info => "info",
            Level::Warning => "warning",
            Level::Error => "error",
        };
        let mut line = Map::new();
        line.insert("unix_ms".to_owned(), json!(now_us / 1_000));
        line.insert("level".to_owned(), json!(level));
        line.insert("event".to_owned(), json!(event));
        if let Value::Object(details) = details {
            line.extend(details);
        }
        let _ = writeln!(self.0, "{}", Value::Object(line));
        let _ = self.0.flush();
    }

    pub fn client_event(&mut self, now_us: u64, event: &ClientEvent) {
        let (level, name, details) = match event {
            ClientEvent::Established { session_id } => (
                Level::Info,
                "connected",
                json!({ "session": format!("{session_id:016x}") }),
            ),
            ClientEvent::HandshakeFailed { reason } => {
                (Level::Warning, "login_failed", json!({ "reason": reason }))
            }
            ClientEvent::SessionLost => (Level::Warning, "session_lost", json!({})),
            ClientEvent::SessionFailed { reason } => {
                (Level::Error, "session_failed", json!({ "reason": reason }))
            }
            ClientEvent::Reconnecting { backoff_us } => (
                Level::Info,
                "reconnecting",
                json!({ "wait_ms": backoff_us / 1_000 }),
            ),
            ClientEvent::Core(CoreEvent::HealthChanged { path_id, from, to }) => (
                Level::Info,
                "path_health",
                json!({
                    "path": path_id,
                    "from": health_name(*from),
                    "to": health_name(*to),
                }),
            ),
            ClientEvent::Core(CoreEvent::PathAck {
                path_id, status, ..
            }) if *status != PathAckStatus::Accepted => (
                Level::Warning,
                "path_refused",
                json!({ "path": path_id, "reason": format!("{status:?}") }),
            ),
            ClientEvent::Core(CoreEvent::SessionClose { reason, .. }) => (
                Level::Info,
                "server_goodbye",
                json!({ "reason": format!("{reason:?}") }),
            ),
            ClientEvent::Core(CoreEvent::RemoteError { code, .. }) => (
                Level::Warning,
                "server_error",
                json!({ "code": format!("{code:?}") }),
            ),
            ClientEvent::HandshakeStarted { .. }
            | ClientEvent::HandshakeRetry { .. }
            | ClientEvent::ReconnectAttempt
            | ClientEvent::Stopped
            | ClientEvent::Core(_) => return,
        };
        self.write(now_us, level, name, details);
    }
}
