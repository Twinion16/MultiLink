mod journal;
#[cfg(test)]
mod recovery;
#[cfg(test)]
mod tests;
use crate::{FakeDevice, PacketDevice};
use journal::Journal;

use crate::plan::{Change, Key, Plan, Snapshot, Value};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Before(usize),
    After(usize),
    Undo(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Apply(usize),
    Rollback,
    Journal,
    RecoveryRequired,
}

/// Simulated OS only. Each mutation has a distinct ownership generation.
/// A real backend must provide equivalent evidence or decline cleanup.
#[derive(Clone, Default)]
pub struct FakeSystem {
    state: Snapshot,
    owners: BTreeMap<Key, u64>,
    generation: u64,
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

    fn fails(&mut self, fault: Fault) -> bool {
        if let Some(i) = self.failures.iter().position(|f| *f == fault) {
            self.failures.remove(i);
            return true;
        }
        false
    }

    fn write(&mut self, change: Change, owner: Option<u64>) {
        self.user_set(change.key, change.after.clone());
        if let Some(id) = owner {
            self.owners.insert(change.key, id);
        }
        self.writes.push(change);
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct Entry {
    change: Change,
    prior_owner: Option<u64>,
    owner: u64,
}

/// A connection may have multiple increments (e.g. endpoint and MTU
/// changes). Failed increments roll back to their own starting point.
pub struct Session {
    system: FakeSystem,
    entries: Vec<Entry>,
    needs_recovery: bool,
    journal: Option<Journal>,
}

impl Session {
    pub fn new(system: FakeSystem) -> Self {
        Self {
            system,
            entries: Vec::new(),
            needs_recovery: false,
            journal: None,
        }
    }

    /// Recover a simulated network before admitting a new plan. Requires
    /// exclusive access to an existing private journal directory.
    pub fn open(system: FakeSystem, dir: &std::path::Path) -> Result<Self, Failure> {
        let (journal, entries) = Journal::load(dir)?;
        let mut session = Self {
            system,
            entries,
            needs_recovery: true,
            journal: Some(journal),
        };
        session.cleanup()?;
        Ok(session)
    }

    /// Coordinate simulated readback with packet I/O. A verified rollback
    /// stays paused until the caller reconciles the engine's MTU.
    pub fn change_mtu(
        &mut self,
        device: &mut FakeDevice,
        id: u64,
        requested: u16,
    ) -> Result<(), Failure> {
        let plan = Plan::change_mtu(id, self.system.snapshot(), requested)
            .map_err(|_| Failure::Apply(0))?;
        let old = device.mtu();
        if self.system.state.get(&Key::Mtu(id)) != Some(&Value::Mtu(old)) {
            device.shutdown().map_err(|_| Failure::Rollback)?;
            return Err(Failure::RecoveryRequired);
        }
        device.pause()?;
        let result = self.apply(&plan);
        let verified =
            result.is_ok() && self.system.state.get(&Key::Mtu(id)) == Some(&Value::Mtu(requested));
        let restored =
            !self.needs_recovery && self.system.state.get(&Key::Mtu(id)) == Some(&Value::Mtu(old));
        let resume = device.change_mtu(requested, verified, restored);
        result?;
        resume.map_err(|_| Failure::Rollback)
    }

    pub fn system(&self) -> &FakeSystem {
        &self.system
    }
    pub fn pending(&self) -> usize {
        self.entries.len()
    }

    pub fn apply(&mut self, plan: &Plan) -> Result<(), Failure> {
        if self.needs_recovery {
            return Err(Failure::RecoveryRequired);
        }
        let base = self.pending();
        for (i, step) in plan.steps().iter().enumerate() {
            if let Err(e) = self.apply_step(i, step) {
                self.rollback(base)?;
                return Err(e);
            }
        }
        Ok(())
    }

    fn apply_step(&mut self, i: usize, step: &Change) -> Result<(), Failure> {
        let intent = self.prepare(i, step)?;
        self.system.write(step.clone(), Some(intent.owner));
        if self.system.fails(Fault::After(i))
            || self.system.state.get(&step.key) != step.after.as_ref()
        {
            return Err(Failure::Apply(i));
        }
        Ok(())
    }

    fn prepare(&mut self, i: usize, step: &Change) -> Result<Entry, Failure> {
        let prior_owner = self.system.owners.get(&step.key).copied();
        if self.system.state.get(&step.key) != step.before.as_ref()
            || (step.after.is_none() && prior_owner.is_none())
            || self.system.fails(Fault::Before(i))
        {
            return Err(Failure::Apply(i));
        }
        self.system.generation = self
            .system
            .generation
            .checked_add(1)
            .ok_or(Failure::Apply(i))?;
        let owner = self.system.generation;
        let entry = Entry {
            change: step.clone(),
            prior_owner,
            owner,
        };
        if let Some(journal) = &self.journal {
            journal.save(&entry)?;
        }
        self.entries.push(entry.clone());
        Ok(entry)
    }

    /// Undo remaining owned entries. Continue independent cleanup on error
    /// and keep failed entries for a later retry.
    pub fn cleanup(&mut self) -> Result<(), Failure> {
        self.rollback(0)
    }

    fn rollback(&mut self, base: usize) -> Result<(), Failure> {
        let mut failed = std::collections::BTreeSet::new();
        for i in (base..self.pending()).rev() {
            let entry = &self.entries[i];
            let key = entry.change.key;
            if failed.contains(&key) {
                continue;
            }
            if self.system.owners.get(&key) == Some(&entry.owner)
                && self.system.state.get(&key) == entry.change.after.as_ref()
            {
                if self.system.fails(Fault::Undo(i)) {
                    failed.insert(key);
                    continue;
                }
                self.system.write(entry.change.undo(), entry.prior_owner);
            }
            if let Some(journal) = &self.journal
                && journal.retire(entry.owner).is_err()
            {
                failed.insert(key);
                continue;
            }
            self.entries.remove(i);
        }
        self.needs_recovery = !failed.is_empty();
        if self.needs_recovery {
            Err(Failure::Rollback)
        } else {
            Ok(())
        }
    }
}
