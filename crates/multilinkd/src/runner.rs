//! Carries out a connection: from the configuration over the network changes
//! to the client, and back.
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::io;
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anyhow::Result;
use multilink_client::Client;
use multilink_client::config::{PathSettings, Settings};
use multilink_client::networks::{Link, Networks};
use multilink_control::{ErrorCode, Refusal};
use multilink_engine::WaitableDevice;
use multilink_engine::clock::Clock;
use multilink_windows::apply::{Failure, Session, System};
use multilink_windows::connection::{self, Adapter, Cause, Shared, lock};
use multilink_windows::plan::{Config, DnsPolicy, Interface, Key, Path, Plan, Snapshot, Value};
use serde_json::json;

use crate::log::Log;
use crate::preview;
use crate::service::{Control, Draft, Platform, internal, outdated};

/// Stands for our adapter while it does not exist.
pub const FUTURE_ADAPTER: Interface = u64::MAX;

/// A configured network that is there now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Network {
    pub interface: Interface,
    pub link: Link,
    /// `None` if it has no way to the Internet, so no route can use it.
    pub path: Option<Path>,
}

/// Everything that a connection needs from the computer.
pub trait Machine: Send + Sync + 'static {
    type System: System + 'static;
    type Adapter: Adapter;

    fn is_simulated(&self) -> bool;

    /// The configuration file, and what it means together with the keys.
    fn settings(&self) -> Result<(String, Settings)>;

    /// One entry per path, in this order. Read only.
    fn networks(&self, paths: &[PathSettings]) -> Result<Vec<Option<Network>>>;

    /// The network settings before our adapter exists. Read only.
    fn before(&self) -> io::Result<Snapshot>;

    /// Undoes what is left in the journal.
    fn open(&self) -> Result<Session<Self::System>, Failure>;

    fn create(&self, warn: &mut dyn FnMut(&str)) -> io::Result<Self::Adapter>;

    /// The network settings with our adapter.
    fn snapshot(&self, system: &Self::System) -> io::Result<Snapshot>;
}

pub struct Runner<M: Machine> {
    machine: Arc<M>,
    log: Log,
    left: Mutex<Left<M::System>>,
}

/// What earlier connections may have left behind.
enum Left<S: System> {
    /// Not known yet, or the journal could not be used.
    Unknown,
    Nothing,
    /// Some changes could not be undone. This process can remember more about
    /// them than the journal.
    Changes(Shared<S>),
    /// A connection uses the journal, so nobody else may open it.
    InUse,
}

struct Prepared {
    draft: Draft,
    settings: Settings,
    config: Config,
}

impl<M: Machine> Runner<M> {
    pub fn new(machine: M, log: Log) -> Self {
        Self {
            machine: Arc::new(machine),
            log,
            left: Mutex::new(Left::Unknown),
        }
    }

    fn left(&self) -> MutexGuard<'_, Left<M::System>> {
        self.left.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Undo what is left and open the journal. The caller holds the lock from
    /// its own checks until it has stored what comes next.
    fn open(&self, left: &mut Left<M::System>) -> Result<Session<M::System>, Refusal> {
        match left {
            Left::InUse => {
                let why = "MultiLink is connected already. Disconnect first";
                return Err(Refusal::new(ErrorCode::ValidationError, why));
            }
            Left::Changes(session) => lock(session).cleanup().map_err(not_undone)?,
            Left::Unknown | Left::Nothing => {}
        }
        *left = Left::Unknown;
        let session = self.machine.open().map_err(not_undone)?;
        *left = Left::Nothing;
        Ok(session)
    }

    /// Everything about a connection that can be known without changing
    /// anything.
    fn prepare(&self) -> Result<Prepared, Refusal> {
        let config_error =
            |error: anyhow::Error| Refusal::new(ErrorCode::ConfigError, format!("{error:#}"));
        let unreadable =
            |error: String| internal(format!("cannot read the network settings: {error}"));
        let (text, settings) = self.machine.settings().map_err(config_error)?;
        let found = self
            .machine
            .networks(&settings.paths)
            .map_err(|error| unreadable(format!("{error:#}")))?;
        let networks: Vec<(String, Path)> = settings
            .paths
            .iter()
            .zip(&found)
            .filter_map(|(path, network)| Some((path.name.clone(), network.as_ref()?.path?)))
            .collect();
        if networks.is_empty() {
            let why = "none of the configured networks is connected to the Internet";
            return Err(Refusal::new(ErrorCode::ValidationError, why).retryable());
        }
        let config = Config {
            adapter: FUTURE_ADAPTER,
            client: settings.tunnel.address,
            prefix: settings.tunnel.prefix_len,
            mtu: settings.tunnel.mtu,
            server: *settings.server.ip(),
            paths: networks.iter().map(|(_, path)| *path).collect(),
            dns: DnsPolicy::Tunnel(settings.tunnel.dns),
            // The plan shows it, and only a confirmed plan is carried out.
            ipv6_consent: true,
        };
        let mut before = self
            .machine
            .before()
            .map_err(|error| unreadable(error.to_string()))?;
        before.extend(new_adapter(FUTURE_ADAPTER));
        let plan = Plan::connect(&config, &before).map_err(|error| {
            Refusal::new(ErrorCode::ValidationError, Cause::Plan(error).to_string()).retryable()
        })?;
        let draft = Draft {
            changes: preview::changes(&plan, &networks),
            warnings: preview::warnings(&settings, networks.len()),
            networks: networks.into_iter().map(|(name, _)| name).collect(),
            basis: format!("{:?} {:?} {text}", config.paths, settings.public_key()),
        };
        Ok(Prepared {
            draft,
            settings,
            config,
        })
    }

    fn connect(
        &self,
        prepared: Prepared,
        session: &Shared<M::System>,
        control: &Control,
    ) -> Result<(), Refusal> {
        let Prepared {
            settings, config, ..
        } = prepared;
        let mut warn = |message: &str| {
            let details = json!({ "message": message });
            self.log.event("warning", "adapter_warning", details);
        };
        let adapter = self
            .machine
            .create(&mut warn)
            .map_err(|error| internal(format!("cannot create the network adapter: {error}")))?;
        if control.is_stopped() {
            return adapter
                .close()
                .map_err(|error| internal(format!("cannot remove the network adapter: {error}")));
        }
        let own = adapter.interface();
        let tunnel = connection::connect(session, adapter, &config, |system| {
            self.machine.snapshot(system)
        })
        .map_err(|error| {
            let left = match error.is_clean {
                true => "",
                false => ". Some network changes are left and will be undone later",
            };
            internal(format!("{}{left}", error.cause))
        })?;
        let shutdown = tunnel.shutdown_handle();
        let networks = Followed {
            machine: Arc::clone(&self.machine),
            own,
            session: Arc::clone(session),
            paths: settings.paths.clone(),
            server: config.server,
            log: self.log.clone(),
            failed: BTreeMap::new(),
        };
        let now_us = Clock::start().now_us();
        let client = Client::new(settings, networks, tunnel, self.log.clone(), now_us);
        control
            .attach(client.status_handle(), shutdown)
            .map_err(|error| internal(format!("cannot stop the connection: {error}")))?;
        multilink_client::run(client)
            .map_err(|error| internal(format!("the connection ended: {error:#}")))
    }
}

impl<M: Machine> Platform for Runner<M> {
    fn is_simulated(&self) -> bool {
        self.machine.is_simulated()
    }

    fn recover(&self) -> Result<(), Refusal> {
        self.open(&mut self.left()).map(drop)
    }

    fn draft(&self) -> Result<Draft, Refusal> {
        // Our own old routes would look like those of another VPN.
        let mut left = self.left();
        if !matches!(*left, Left::Nothing) {
            self.open(&mut left)?;
        }
        drop(left);
        self.prepare().map(|prepared| prepared.draft)
    }

    fn run(&self, draft: &Draft, control: &Control) -> Result<(), Refusal> {
        let session = {
            let mut left = self.left();
            let session = Arc::new(Mutex::new(self.open(&mut left)?));
            *left = Left::InUse;
            session
        };
        // At the end, also after a panic. What is left must not be forgotten.
        let _in_use = InUse {
            session: Arc::clone(&session),
            left: &self.left,
        };
        let prepared = self.prepare()?;
        if prepared.draft != *draft {
            return Err(outdated());
        }
        if control.is_stopped() {
            return Ok(());
        }
        self.connect(prepared, &session, control)
    }
}

/// Gives the journal back at the end, and keeps the session if something could
/// not be undone.
struct InUse<'a, S: System> {
    session: Shared<S>,
    left: &'a Mutex<Left<S>>,
}

impl<S: System> Drop for InUse<'_, S> {
    fn drop(&mut self) {
        let mut left = self.left.lock().unwrap_or_else(PoisonError::into_inner);
        let is_clean = lock(&self.session).pending() == 0;
        *left = match is_clean {
            true => Left::Nothing,
            false => Left::Changes(Arc::clone(&self.session)),
        };
    }
}

fn not_undone(failure: Failure) -> Refusal {
    internal(Cause::Settings(failure).to_string()).retryable()
}

/// What Windows gives a new adapter.
pub fn new_adapter(interface: Interface) -> Snapshot {
    Snapshot::from([
        (Key::Mtu(interface), Value::Mtu(u16::MAX)),
        (Key::Dns(interface), Value::Automatic),
    ])
}

/// The networks of a running client. Before it uses one that came back, the
/// route to the server is added again.
struct Followed<M: Machine> {
    machine: Arc<M>,
    /// Our adapter, which would lead back into the tunnel.
    own: Interface,
    session: Shared<M::System>,
    paths: Vec<PathSettings>,
    server: Ipv4Addr,
    log: Log,
    /// Reported failures, to log a lasting one only once.
    failed: BTreeMap<usize, Failure>,
}

impl<M: Machine> Networks for Followed<M> {
    fn links(&mut self) -> io::Result<Vec<Option<Link>>> {
        let mut found = self
            .machine
            .networks(&self.paths)
            .map_err(|error| io::Error::other(format!("{error:#}")))?;
        for network in &mut found {
            network.take_if(|network| network.interface == self.own);
        }
        let (indexes, paths): (Vec<usize>, Vec<Path>) = found
            .iter()
            .enumerate()
            .filter_map(|(index, network)| Some((index, network.as_ref()?.path?)))
            .unzip();
        let results = lock(&self.session).follow_paths(self.server, &paths);
        for (path, result) in indexes.into_iter().zip(results) {
            match result {
                Ok(added) => {
                    self.failed.remove(&path);
                    if added {
                        self.log
                            .event("info", "server_route_added", json!({ "path": path }));
                    }
                }
                // The network can still work without it, so go on.
                Err(failure) => {
                    if self.failed.insert(path, failure) != Some(failure) {
                        let details = json!({ "path": path, "reason": format!("{failure:?}") });
                        self.log.event("warning", "server_route_failed", details);
                    }
                }
            }
        }
        Ok(found
            .into_iter()
            .map(|network| Some(network?.link))
            .collect())
    }
}
