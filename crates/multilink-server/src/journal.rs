//! Structured log: one JSON object per line.
//!
//! Anyone can send packets to the server, so events that strangers can cause
//! are only counted and summarised. No key, PSK or payload reaches this module.

use std::io::Write;

use multilink_engine::{CoreEvent, ServerEvent, ServerMetrics};
use serde_json::{Map, Value, json};

use crate::status::{health_name, session_name};

const SUMMARY_INTERVAL_US: u64 = 10_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warning,
    Error,
}

impl Level {
    fn name(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}

/// Things that were refused or lost, summarised instead of logged one by one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Refused {
    malformed: u64,
    unknown_session: u64,
    handshakes: u64,
    rate_limited: u64,
    session_limit: u64,
}

pub struct Journal<W> {
    out: W,
    summarised: Refused,
    next_summary_us: u64,
    last_reason: Option<String>,
}

impl<W: Write> Journal<W> {
    pub fn new(out: W) -> Self {
        Self {
            out,
            summarised: Refused::default(),
            next_summary_us: 0,
            last_reason: None,
        }
    }

    /// Write one line. A log that cannot be written must not stop the tunnel.
    pub fn write(&mut self, now_us: u64, level: Level, event: &str, details: Value) {
        let mut line = Map::new();
        line.insert("unix_ms".to_owned(), json!(now_us / 1_000));
        line.insert("level".to_owned(), json!(level.name()));
        line.insert("event".to_owned(), json!(event));
        if let Value::Object(details) = details {
            line.extend(details);
        }
        let _ = writeln!(self.out, "{}", Value::Object(line));
        let _ = self.out.flush();
    }

    pub fn server_event(&mut self, now_us: u64, event: ServerEvent) {
        let mut session = |level, name, session_id: u64| {
            let details = json!({ "session": session_name(session_id) });
            self.write(now_us, level, name, details);
        };
        match event {
            ServerEvent::SessionEstablished { session_id } => {
                session(Level::Info, "session_opened", session_id);
            }
            ServerEvent::SessionClosed { session_id } => {
                session(Level::Info, "session_closed", session_id);
            }
            ServerEvent::SessionExpired { session_id } => {
                session(Level::Info, "session_expired", session_id);
            }
            ServerEvent::SessionReplaced { session_id } => {
                session(Level::Info, "session_replaced", session_id);
            }
            ServerEvent::SessionFailed { session_id, reason } => {
                let details = json!({ "session": session_name(session_id), "reason": reason });
                self.write(now_us, Level::Error, "session_failed", details);
            }
            ServerEvent::Core { session_id, event } => self.core_event(now_us, session_id, event),
            ServerEvent::HandshakeRejected { reason } => self.last_reason = Some(reason),
            ServerEvent::RateLimited { .. }
            | ServerEvent::SessionLimitReached
            | ServerEvent::MalformedDatagram
            | ServerEvent::UnknownSession { .. } => {}
        }
    }

    fn core_event(&mut self, now_us: u64, session_id: u64, event: CoreEvent) {
        let session = session_name(session_id);
        let (level, name, details) = match event {
            CoreEvent::PathRegistered { path_id, mtu } => (
                Level::Info,
                "path_registered",
                json!({ "session": session, "path": path_id, "mtu": mtu }),
            ),
            CoreEvent::PathClose { path_id } => (
                Level::Info,
                "path_closed",
                json!({ "session": session, "path": path_id }),
            ),
            CoreEvent::HealthChanged { path_id, from, to } => (
                Level::Info,
                "path_health",
                json!({
                    "session": session,
                    "path": path_id,
                    "from": health_name(from),
                    "to": health_name(to),
                }),
            ),
            CoreEvent::MtuChanged { mtu } => (
                Level::Info,
                "session_mtu",
                json!({ "session": session, "mtu": mtu }),
            ),
            CoreEvent::SessionClose { reason, .. } => (
                Level::Info,
                "client_goodbye",
                json!({ "session": session, "reason": format!("{reason:?}") }),
            ),
            CoreEvent::RemoteError { code, .. } => (
                Level::Warning,
                "client_error",
                json!({ "session": session, "code": format!("{code:?}") }),
            ),
            CoreEvent::PathAck { .. }
            | CoreEvent::PingReceived { .. }
            | CoreEvent::PongReceived { .. } => return,
        };
        self.write(now_us, level, name, details);
    }

    /// Log what was refused since the last summary, at most every 10 seconds.
    pub fn summarise(&mut self, now_us: u64, metrics: &ServerMetrics) {
        let total = Refused {
            malformed: metrics.malformed_datagrams,
            unknown_session: metrics.unknown_session_drops,
            handshakes: metrics.handshake_rejections,
            rate_limited: metrics.rate_limited,
            session_limit: metrics.session_limit_hits,
        };
        if total == self.summarised || now_us < self.next_summary_us {
            return;
        }
        let old = std::mem::replace(&mut self.summarised, total.clone());
        self.next_summary_us = now_us.saturating_add(SUMMARY_INTERVAL_US);
        let details = json!({
            "malformed": total.malformed.saturating_sub(old.malformed),
            "unknown_session": total.unknown_session.saturating_sub(old.unknown_session),
            "handshakes": total.handshakes.saturating_sub(old.handshakes),
            "rate_limited": total.rate_limited.saturating_sub(old.rate_limited),
            "session_limit": total.session_limit.saturating_sub(old.session_limit),
            "last_handshake_reason": self.last_reason.take(),
        });
        self.write(now_us, Level::Warning, "refused", details);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: u64 = 1_000_000;

    fn lines(journal: Journal<Vec<u8>>) -> Vec<Value> {
        String::from_utf8(journal.out)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    #[test]
    fn events_become_json_lines() {
        let mut journal = Journal::new(Vec::new());
        let session_id = 0xABCD;
        journal.server_event(5_000, ServerEvent::SessionEstablished { session_id });
        journal.server_event(
            6_000,
            ServerEvent::SessionFailed {
                session_id,
                reason: "line\nbreak \"quoted\"".to_owned(),
            },
        );
        let lines = lines(journal);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["event"], "session_opened");
        assert_eq!(lines[0]["unix_ms"], 5);
        assert_eq!(lines[0]["session"], "000000000000abcd");
        assert_eq!(lines[1]["level"], "error");
    }

    #[test]
    fn strangers_cannot_fill_the_log() {
        let mut journal = Journal::new(Vec::new());
        let mut metrics = ServerMetrics::default();
        for step in 0..15_000 {
            journal.server_event(step, ServerEvent::MalformedDatagram);
            journal.server_event(step, ServerEvent::SessionLimitReached);
            journal.server_event(step, ServerEvent::UnknownSession { session_id: step });
            let source = std::net::Ipv4Addr::LOCALHOST.into();
            journal.server_event(step, ServerEvent::RateLimited { source });
            let reason = "bad key".to_owned();
            journal.server_event(step, ServerEvent::HandshakeRejected { reason });
            metrics.malformed_datagrams += 1;
            metrics.handshake_rejections += 1;
            journal.summarise(step * 1_000, &metrics);
        }
        let lines = lines(journal);
        assert_eq!(lines.len(), 2, "one at the start, one after 10 s");
        assert_eq!(lines[1]["malformed"], 10_000);
        assert_eq!(lines[1]["last_handshake_reason"], "bad key");
    }

    #[test]
    fn nothing_refused_gives_no_summary() {
        let mut journal = Journal::new(Vec::new());
        journal.summarise(100 * SECOND, &ServerMetrics::default());
        assert!(lines(journal).is_empty());
    }
}
