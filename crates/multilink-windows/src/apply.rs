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
    MissingIntent,
    RecoveryRequired,
}

/// Simulated OS only. Each mutation has a distinct ownership generation.
/// A real backend must provide equivalent evidence or decline cleanup.
#[derive(Clone, Default)]
pub struct FakeSystem {
    state: Snapshot,
    owners: BTreeMap<Key, u64>,
    // Independent evidence in this simulated OS, retained across a restart
    // with the fake network. Never reconstruct it from a resource value.
    proofs: BTreeMap<u64, [u8; 32]>,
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
            needs_recovery: !system.owners.is_empty(),
            system,
            entries: Vec::new(),
            journal: None,
        }
    }

    /// Recover a simulated network before admitting a new plan. Requires
    /// exclusive access to an existing private journal directory.
    pub fn open(system: FakeSystem, dir: &std::path::Path) -> Result<Self, Failure> {
        let (journal, entries) = Journal::load(dir)?;
        validate_ownership(&system, &entries)?;
        let mut session = Self {
            system,
            entries,
            needs_recovery: true,
            journal: Some(journal),
        };
        session.cleanup()?;
        Ok(session)
    }

    /// Operator-only recovery for the fake backend. Leave the original
    /// directory and an independently preserved backup untouched. A failed
    /// copy leaves partial evidence in the target. Use a fresh target on
    /// retry. Never open the suspect directory as a new connection.
    pub fn repair_from_backup(
        system: FakeSystem,
        backup: &std::path::Path,
        target: &std::path::Path,
    ) -> Result<Self, Failure> {
        let (_, entries) = Journal::load(backup)?;
        if system.owners.is_empty() {
            // A value-only snapshot cannot prove this is the right backup.
            return Err(Failure::MissingIntent);
        }
        validate_ownership(&system, &entries)?;
        let journal = Journal::empty(target)?;
        for entry in &entries {
            journal.save(entry)?;
        }
        Self::open(system, target)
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
            self.system.proofs.insert(owner, journal::checksum(&entry)?);
        }
        self.entries.push(entry.clone());
        Ok(entry)
    }

    /// Undo remaining owned entries. Continue independent cleanup on error
    /// and keep failed entries for a later retry.
    pub fn cleanup(&mut self) -> Result<(), Failure> {
        if self.entries.is_empty() && !self.system.owners.is_empty() {
            return Err(Failure::MissingIntent);
        }
        self.rollback(0)
    }

    fn rollback(&mut self, base: usize) -> Result<(), Failure> {
        // Endpoint and MTU increments may have been recorded *after*
        // capture. Release both halves before unwinding any increment
        // they depend on. A failed increment only unwinds its own suffix.
        self.needs_recovery = true;
        self.undo_group(base, true)?;
        self.undo_group(base, false)?;
        self.needs_recovery = false;
        Ok(())
    }

    fn undo_group(&mut self, base: usize, captures: bool) -> Result<(), Failure> {
        let mut failed = std::collections::BTreeSet::new();
        for i in (base..self.pending()).rev() {
            let entry = &self.entries[i];
            let key = entry.change.key;
            if key.is_capture() != captures || failed.contains(&key) {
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
            // A foreign replacement on this adapter also needs the bypass
            // and leak controls. Keep the intent until the owner removes it.
            if captures && self.system.state.contains_key(&key) {
                failed.insert(key);
                continue;
            }
            if let Some(journal) = &self.journal
                && journal.retire(entry.owner).is_err()
            {
                failed.insert(key);
                continue;
            }
            self.system.proofs.remove(&entry.owner);
            self.entries.remove(i);
        }
        if !failed.is_empty() {
            Err(Failure::Rollback)
        } else {
            Ok(())
        }
    }
}

/// Validate the entire undo chain before the first replay. Gaps between
/// generations are normal after partial cleanup. A live ownership marker
/// with no corresponding intent is a startup blocker, even for an empty log.
fn validate_ownership(system: &FakeSystem, entries: &[Entry]) -> Result<(), Failure> {
    let by_owner: BTreeMap<_, _> = entries.iter().map(|e| (e.owner, e)).collect();
    for (&key, &owner) in &system.owners {
        let mut current = Some(owner);
        let mut value = system.state.get(&key);
        while let Some(id) = current {
            let entry = by_owner.get(&id).ok_or(Failure::MissingIntent)?;
            if entry.change.key != key
                || entry.change.after.as_ref() != value
                || system.proofs.get(&id) != Some(&journal::checksum(entry)?)
            {
                return Err(Failure::Journal);
            }
            current = entry.prior_owner;
            value = entry.change.before.as_ref();
        }
    }
    Ok(())
}
