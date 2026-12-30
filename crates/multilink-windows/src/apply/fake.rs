use super::{Entry, Failure, Origin, System, journal};
use crate::plan::{Change, Key, Snapshot, Value};
use std::{collections::BTreeMap, io};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Before(usize),
    After(usize),
    Undo(usize),
}

/// Simulated OS only. Each mutation has a distinct ownership generation.
/// A real backend must provide equivalent evidence or decline cleanup.
#[derive(Clone, Default)]
pub struct FakeSystem {
    pub(super) state: Snapshot,
    pub(super) owners: BTreeMap<Key, u64>,
    // Independent evidence in this simulated OS, retained across a restart
    // with the fake network. Never reconstruct it from a resource value.
    proofs: BTreeMap<u64, [u8; 32]>,
    generation: u64,
    pub(super) origin: Origin,
    pub failures: Vec<Fault>,
    pub writes: Vec<Change>,
}

impl FakeSystem {
    pub fn new(state: Snapshot) -> Self {
        Self {
            state,
            ..Self::default()
        }
    }

    pub fn snapshot(&self) -> &Snapshot {
        &self.state
    }

    /// Even an identical user replacement loses our ownership marker.
    pub fn user_set(&mut self, key: Key, value: Option<Value>) {
        self.owners.remove(&key);
        if let Some(v) = value {
            self.state.insert(key, v);
        } else {
            self.state.remove(&key);
        }
    }
}

impl System for FakeSystem {
    fn read(&self, key: Key) -> io::Result<Option<Value>> {
        Ok(self.state.get(&key).cloned())
    }

    fn write(&mut self, change: &Change, owner: Option<u64>) -> io::Result<()> {
        self.user_set(change.key, change.after.clone());
        if let Some(id) = owner {
            self.owners.insert(change.key, id);
        }
        self.writes.push(change.clone());
        Ok(())
    }

    fn origin(&self, _: Key) -> io::Result<Origin> {
        Ok(self.origin)
    }

    /// Validate the entire undo chain before the first replay. Gaps between
    /// generations are normal after partial cleanup. A live ownership marker
    /// with no corresponding intent is a startup blocker, even for an empty log.
    fn check(&self, entries: &[Entry]) -> Result<(), Failure> {
        let by_owner: BTreeMap<_, _> = entries.iter().map(|e| (e.owner, e)).collect();
        for (&key, &owner) in &self.owners {
            let mut current = Some(owner);
            let mut value = self.state.get(&key);
            while let Some(id) = current {
                let entry = by_owner.get(&id).ok_or(Failure::MissingIntent)?;
                if entry.change.key != key
                    || entry.change.after.as_ref() != value
                    || self.proofs.get(&id) != Some(&journal::checksum(entry)?)
                {
                    return Err(Failure::Journal {
                        operation: "verify ownership",
                        os_code: None,
                    });
                }
                current = entry.prior_owner;
                value = entry.change.before.as_ref();
            }
        }
        Ok(())
    }

    fn owner(&self, key: Key, _: &[Entry]) -> Result<Option<u64>, Failure> {
        Ok(self.owners.get(&key).copied())
    }

    fn next_owner(&mut self, _: &[Entry]) -> Option<u64> {
        self.generation = self.generation.checked_add(1)?;
        Some(self.generation)
    }

    fn journaled(&mut self, entry: &Entry) -> Result<(), Failure> {
        self.proofs.insert(entry.owner, journal::checksum(entry)?);
        Ok(())
    }

    fn retired(&mut self, owner: u64) {
        self.proofs.remove(&owner);
    }

    fn fails(&mut self, fault: Fault) -> bool {
        if let Some(i) = self.failures.iter().position(|f| *f == fault) {
            self.failures.remove(i);
            return true;
        }
        false
    }
}
