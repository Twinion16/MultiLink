//! Rules for a real system. It has no labels that say who made something, so
//! this compares what exists with the journal and with what this process did.
#[cfg(test)]
pub(crate) mod tests;

use super::{Entry, Failure, Origin, System, evidence::is_ours};
use crate::plan::{Change, Interface, Key, Value};
use std::{collections::BTreeMap, io, net::Ipv4Addr};

/// The few questions and actions that need the real system.
pub trait Os: Send {
    fn find(&self, key: Key) -> io::Result<Option<Found>>;

    /// The present moment and the adapter that this resource belongs to.
    fn origin(&self, key: Key) -> io::Result<Origin>;

    /// Whether the adapter is connected to the computer now. An error means
    /// that this is unclear.
    fn present(&self, interface: Interface) -> io::Result<bool>;

    /// Runs only after the intent is in the journal.
    fn act(&mut self, action: &Action) -> io::Result<()>;
}

/// One resource, and for routes its age in seconds.
pub struct Found {
    pub value: Value,
    pub age: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Route {
    pub interface: Interface,
    pub destination: Ipv4Addr,
    pub prefix: u8,
    /// Unspecified if the destination is directly reachable.
    pub gateway: Ipv4Addr,
}

impl Route {
    pub fn key(self) -> Key {
        Key::Route(self.interface, self.destination, self.prefix, self.gateway)
    }
}

/// Everything that MultiLink can ever change in Windows.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Action {
    AddAddress(Interface, Ipv4Addr, u8),
    RemoveAddress(Interface, Ipv4Addr),
    SetMtu(Interface, u16),
    AddRoute(Route, u32),
    RemoveRoute(Route),
    /// Without servers, the network assigns them.
    SetDns(Interface, Vec<Ipv4Addr>),
    /// Block IPv6, and DNS outside of the adapter, until this process ends.
    Block {
        adapter: Interface,
        dns: bool,
    },
    Unblock,
}

impl Action {
    /// Refuses whatever the plans never need. Adapters of the user only get
    /// or lose routes to a single address.
    fn new(change: &Change, on_our_adapter: bool) -> io::Result<Self> {
        let action = match (change.key, &change.before, &change.after) {
            (Key::Route(interface, destination, prefix, gateway), before, after) => {
                let capture = prefix == 1
                    && matches!(destination.octets(), [0 | 128, 0, 0, 0])
                    && gateway.is_unspecified();
                let host = prefix == 32 && !destination.is_unspecified();
                let route = Route {
                    interface,
                    destination,
                    prefix,
                    gateway,
                };
                match (before, after) {
                    _ if !(if on_our_adapter { capture } else { host }) => None,
                    (None, Some(Value::Metric(metric))) => Some(Self::AddRoute(route, *metric)),
                    (Some(_), None) => Some(Self::RemoveRoute(route)),
                    _ => None,
                }
            }
            _ if !on_our_adapter => None,
            (Key::Address(i, ip), None, Some(Value::Prefix(prefix @ 1..=32))) => {
                Some(Self::AddAddress(i, ip, *prefix))
            }
            (Key::Address(i, ip), Some(_), None) => Some(Self::RemoveAddress(i, ip)),
            (Key::Mtu(i), _, Some(Value::Mtu(mtu @ 576..))) => Some(Self::SetMtu(i, *mtu)),
            (Key::Dns(i), _, Some(Value::Automatic)) => Some(Self::SetDns(i, Vec::new())),
            (Key::Dns(i), _, Some(Value::Servers(servers))) if !servers.is_empty() => {
                Some(Self::SetDns(i, servers.clone()))
            }
            (Key::BlockIpv6(adapter), None, Some(Value::BlockOutboundIpv6)) => Some(Self::Block {
                adapter,
                dns: false,
            }),
            (Key::BlockIpv6(adapter), None, Some(Value::BlockOutboundIpv6AndDns)) => {
                Some(Self::Block { adapter, dns: true })
            }
            (Key::BlockIpv6(_), Some(_), None) => Some(Self::Unblock),
            _ => None,
        };
        action.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "MultiLink does not make this kind of change",
            )
        })
    }
}

/// The latest change of this process to one resource.
struct Written {
    owner: u64,
    at: Origin,
    present: bool,
}

pub struct Network<O> {
    os: O,
    /// GUID of the MultiLink adapter. Settings without an age count as ours
    /// only there.
    adapter: u128,
    /// The journal cannot say this: undoing a removed route makes a new one,
    /// which is younger than its intent.
    written: BTreeMap<Key, Written>,
}

impl<O: Os> Network<O> {
    pub fn new(os: O, adapter: u128) -> Self {
        Self {
            os,
            adapter,
            written: BTreeMap::new(),
        }
    }

    pub fn os(&self) -> &O {
        &self.os
    }

    /// The filters that this process made and has not removed. They belong to
    /// the process and stay when the adapter disappears, unlike anything on
    /// the adapter. Then only this memory can tell that they are ours.
    fn own_filters(&self, key: Key) -> Option<&Written> {
        let written = self.written.get(&key)?;
        (matches!(key, Key::BlockIpv6(_)) && written.present).then_some(written)
    }
}

impl<O: Os> System for Network<O> {
    fn read(&self, key: Key) -> io::Result<Option<Value>> {
        Ok(self.os.find(key)?.map(|found| found.value))
    }

    fn write(&mut self, change: &Change, owner: Option<u64>) -> io::Result<()> {
        let at = match self.own_filters(change.key) {
            Some(made) if change.after.is_none() => made.at,
            _ => self.os.origin(change.key)?,
        };
        let action = Action::new(change, at.interface == self.adapter)?;
        let done = self.os.act(&action);
        // A duplicate is definitive even if the other writer chose our metric.
        if matches!(action, Action::AddRoute(..))
            && done
                .as_ref()
                .is_err_and(|e| e.kind() == io::ErrorKind::AlreadyExists)
        {
            return done;
        }
        // Even a failed call can have had its effect.
        if done.is_err() && self.read(change.key)? != change.after {
            return done;
        }
        match owner {
            Some(owner) => {
                let present = change.after.is_some();
                let written = Written { owner, at, present };
                self.written.insert(change.key, written);
            }
            None => {
                self.written.remove(&change.key);
            }
        }
        done
    }

    fn origin(&self, key: Key) -> io::Result<Origin> {
        self.os.origin(key)
    }

    fn adapter_missing(&self, key: Key) -> io::Result<bool> {
        Ok(!self.os.present(key.interface())?)
    }

    /// Its number can be used again, so the memory of it must end too.
    fn retired(&mut self, owner: u64) {
        self.written.retain(|_, written| written.owner != owner);
    }

    fn check(&self, entries: &[Entry]) -> Result<(), Failure> {
        for entry in entries {
            self.owner(entry.change.key, entries)?;
        }
        Ok(())
    }

    fn owner(&self, key: Key, entries: &[Entry]) -> Result<Option<u64>, Failure> {
        let newest = entries.iter().rfind(|entry| entry.change.key == key);
        if newest.is_some_and(|entry| entry.foreign) {
            return Ok(None);
        }
        let unknown = |_| Failure::RecoveryRequired;
        let written = self
            .written
            .get(&key)
            .filter(|written| entries.iter().any(|entry| entry.owner == written.owner));
        let Some(found) = self.os.find(key).map_err(unknown)? else {
            // Only this process can know that it removed something.
            let removed = written.filter(|written| !written.present);
            return Ok(removed.map(|written| written.owner));
        };
        if let (Some(written), Some(_)) = (written, self.own_filters(key)) {
            return Ok(Some(written.owner));
        }
        let (owner, made) = match (written, newest) {
            (Some(written), _) if written.present => (written.owner, written.at),
            (None, Some(entry)) => (entry.owner, entry.origin),
            _ => return Ok(None),
        };
        let now = self.os.origin(key).map_err(unknown)?;
        // Windows tells no age for these. Nobody else configures our adapter
        // while it exists, and it does not outlive a restart.
        let age = match found.age {
            Some(age) => age,
            None if now.interface == self.adapter => now.uptime.saturating_sub(made.uptime),
            None => return Ok(None),
        };
        Ok(is_ours(made, now, age)?.then_some(owner))
    }

    fn next_owner(&mut self, entries: &[Entry]) -> Option<u64> {
        entries
            .iter()
            .map(|entry| entry.owner)
            .max()
            .unwrap_or(0)
            .checked_add(1)
    }
}
