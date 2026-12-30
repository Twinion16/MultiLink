//! Pure plans built from a snapshot. The caller resolves the endpoint,
//! supplies validated physical paths and checks the server's configured
//! assignment. Never infer a client's address from a local subnet.
#[cfg(test)]
pub(crate) mod tests;
use std::{
    collections::{BTreeMap, BTreeSet},
    net::Ipv4Addr,
};

/// Stable interface identity within this snapshot. A real backend must
/// also verify the adapter GUID before replaying a journal across boots.
pub type Interface = u64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Path {
    pub interface: Interface,
    /// Unspecified for an explicitly on-link path.
    pub gateway: Ipv4Addr,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DnsPolicy {
    /// Preserve system settings. Queries may use physical paths.
    System,
    /// Set only the owned adapter, and block DNS on all others.
    Tunnel(Ipv4Addr),
}

#[derive(Clone, Debug)]
pub struct Config {
    pub adapter: Interface,
    pub client: Ipv4Addr,
    pub prefix: u8,
    pub mtu: u16,
    pub server: Ipv4Addr,
    pub paths: Vec<Path>,
    pub dns: DnsPolicy,
    /// Consent for a session-scoped outbound IPv6 block. May disrupt
    /// IPv6-only applications. Never disable bindings on physical NICs.
    pub ipv6_consent: bool,
}

#[derive(
    Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, serde::Serialize, serde::Deserialize,
)]
pub enum Key {
    Address(Interface, Ipv4Addr),
    Mtu(Interface),
    /// Interface, destination, prefix length and next hop form the identity.
    Route(Interface, Ipv4Addr, u8, Ipv4Addr),
    Dns(Interface),
    BlockIpv6(Interface),
}

impl Key {
    pub fn interface(self) -> Interface {
        match self {
            Self::Address(id, _)
            | Self::Mtu(id)
            | Self::Route(id, ..)
            | Self::Dns(id)
            | Self::BlockIpv6(id) => id,
        }
    }

    pub(crate) fn is_capture(self) -> bool {
        matches!(self, Self::Route(_, _, 1, _))
    }
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Value {
    Prefix(u8),
    Mtu(u16),
    Metric(u32),
    Automatic,
    Servers(Vec<Ipv4Addr>),
    BlockOutboundIpv6,
    /// Also blocks DNS that does not go through our adapter.
    BlockOutboundIpv6AndDns,
}

pub type Snapshot = BTreeMap<Key, Value>;

/// None means the resource was absent. Compare both identity and value
/// before changing anything, including during rollback.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Change {
    pub key: Key,
    pub before: Option<Value>,
    pub after: Option<Value>,
}

impl Change {
    pub fn undo(&self) -> Self {
        Self {
            key: self.key,
            before: self.after.clone(),
            after: self.before.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    InvalidConfig,
    MissingConsent,
    /// A half-default can outrank either half of our capture. Include
    /// the exact row so the local caller can identify the conflict.
    CompetingCapture(Key),
    Conflict(Key),
}

#[derive(Clone, Debug, Default)]
pub struct Plan(Vec<Change>);

fn unicast(ip: Ipv4Addr) -> bool {
    !ip.is_loopback() && !ip.is_broadcast() && (1..224).contains(&ip.octets()[0])
}

impl Config {
    fn validate(&self) -> Result<(), PlanError> {
        if !self.ipv6_consent {
            return Err(PlanError::MissingConsent);
        }
        if self.adapter == 0
            || self.paths.is_empty()
            || !unicast(self.client)
            || !unicast(self.server)
            || self.client == self.server
            || !(1..=32).contains(&self.prefix)
            || self.mtu < 576
            || matches!(self.dns, DnsPolicy::Tunnel(d) if !unicast(d) || d == self.client || d == self.server)
        {
            return Err(PlanError::InvalidConfig);
        }
        let host_mask = u32::MAX >> self.prefix.min(31);
        let host = self.client.to_bits() & host_mask;
        if self.prefix < 31 && (host == 0 || host == host_mask) {
            return Err(PlanError::InvalidConfig);
        }
        let mut seen = BTreeSet::new();
        for path in &self.paths {
            if path.interface == 0
                || path.interface == self.adapter
                || !seen.insert(path.interface)
                || (!path.gateway.is_unspecified() && !unicast(path.gateway))
            {
                return Err(PlanError::InvalidConfig);
            }
        }
        Ok(())
    }
}

impl Plan {
    pub fn steps(&self) -> &[Change] {
        &self.0
    }

    /// Supply all interfaces' IPv4 routes, including other VPNs. No /1
    /// can be adopted during initial connection without prior ownership.
    /// Snapshot must cover all affected resources. Existing equal entries
    /// require no mutation and never become owned by this plan.
    pub fn connect(cfg: &Config, initial: &Snapshot) -> Result<Self, PlanError> {
        cfg.validate()?;
        if let Some(&key) = initial.keys().find(|key| key.is_capture()) {
            return Err(PlanError::CompetingCapture(key));
        }
        let mut plan = Self::default();
        let id = cfg.adapter;
        plan.add(
            initial,
            Key::Address(id, cfg.client),
            Value::Prefix(cfg.prefix),
        )?;
        plan.add(initial, Key::Mtu(id), Value::Mtu(cfg.mtu))?;
        plan.bypasses(cfg, initial)?;
        let block = match cfg.dns {
            DnsPolicy::System => Value::BlockOutboundIpv6,
            DnsPolicy::Tunnel(_) => Value::BlockOutboundIpv6AndDns,
        };
        plan.add(initial, Key::BlockIpv6(id), block)?;
        if let DnsPolicy::Tunnel(ip) = cfg.dns {
            plan.add(initial, Key::Dns(id), Value::Servers(vec![ip]))?;
        }
        for first in [0, 128] {
            plan.add(
                initial,
                Key::Route(id, Ipv4Addr::new(first, 0, 0, 0), 1, Ipv4Addr::UNSPECIFIED),
                Value::Metric(1),
            )?;
        }
        Ok(plan)
    }

    fn add(&mut self, snapshot: &Snapshot, key: Key, value: Value) -> Result<(), PlanError> {
        let current = snapshot.get(&key);
        if current == Some(&value) {
            return Ok(());
        }
        match (&key, current) {
            (_, None)
            | (Key::Mtu(_), Some(Value::Mtu(_)))
            | (Key::Dns(_), Some(Value::Servers(_) | Value::Automatic)) => {}
            _ => return Err(PlanError::Conflict(key)),
        }
        self.0.push(Change {
            key,
            before: current.cloned(),
            after: Some(value),
        });
        Ok(())
    }

    fn bypasses(&mut self, cfg: &Config, snapshot: &Snapshot) -> Result<(), PlanError> {
        for path in &cfg.paths {
            self.add(
                snapshot,
                Key::Route(path.interface, cfg.server, 32, path.gateway),
                Value::Metric(1),
            )?;
        }
        Ok(())
    }

    /// The route of one network that has none yet.
    pub(crate) fn server_route(server: Ipv4Addr, path: Path) -> Self {
        Self(vec![Change {
            key: Key::Route(path.interface, server, 32, path.gateway),
            before: None,
            after: Some(Value::Metric(1)),
        }])
    }

    /// Run while forwarding is paused. Supply the active owned plan so a
    /// user's pre-existing /32 cannot be retired. Resume after verification.
    pub fn replace_server(
        cfg: &Config,
        snapshot: &Snapshot,
        owned: &Self,
    ) -> Result<Self, PlanError> {
        cfg.validate()?;
        let mut plan = Self::default();
        plan.bypasses(cfg, snapshot)?;
        for step in owned.steps() {
            if let Key::Route(_, dst, 32, _) = step.key
                && dst != cfg.server
                && step.after.is_some()
            {
                if snapshot.get(&step.key) != step.after.as_ref() {
                    return Err(PlanError::Conflict(step.key));
                }
                plan.0.push(step.undo());
            }
        }
        Ok(plan)
    }

    /// Caller first pauses packet I/O. A verified result can then replace
    /// the device's effective MTU. A failed readback requires rollback.
    pub fn change_mtu(
        adapter: Interface,
        snapshot: &Snapshot,
        mtu: u16,
    ) -> Result<Self, PlanError> {
        if adapter == 0 || mtu < 576 || !snapshot.contains_key(&Key::Mtu(adapter)) {
            return Err(PlanError::InvalidConfig);
        }
        let mut plan = Self::default();
        plan.add(snapshot, Key::Mtu(adapter), Value::Mtu(mtu))?;
        Ok(plan)
    }
}

impl std::fmt::Display for Change {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let op = match (&self.before, &self.after) {
            (None, Some(_)) => "add",
            (Some(_), None) => "remove",
            _ => "set",
        };
        write!(f, "{op} ")?;
        match self.key {
            Key::Address(id, ip) => {
                let Some(Value::Prefix(bits)) = self.after.as_ref().or(self.before.as_ref()) else {
                    return Err(std::fmt::Error);
                };
                write!(f, "IPv4 {ip}/{bits} on interface {id}")?;
            }
            Key::Route(id, dst, prefix, gateway) => {
                write!(f, "IPv4 {dst}/{prefix} via {gateway} interface {id}")?
            }
            Key::Mtu(id) => write!(f, "IPv4 MTU on interface {id}")?,
            Key::Dns(id) => write!(f, "DNS on interface {id}")?,
            Key::BlockIpv6(id) => write!(f, "session {id} outbound IPv6 block on all interfaces")?,
        }
        write!(f, " from {:?} to {:?}", self.before, self.after)
    }
}

impl Plan {
    /// Print locally only. Contains configuration addresses. No calls
    /// to a backend, journal, resolver or discovery service are made.
    pub fn dry_run(&self, mut out: impl std::io::Write) -> std::io::Result<()> {
        writeln!(out, "DRY RUN (no changes, keep this output local)")?;
        for (index, change) in self.steps().iter().enumerate() {
            writeln!(out, "{}. {change}", index + 1)?;
        }
        writeln!(out, "UNDO (only if owned and still matching)")?;
        for (index, change) in self.steps().iter().rev().enumerate() {
            writeln!(out, "{}. {}", index + 1, change.undo())?;
        }
        Ok(())
    }
}
