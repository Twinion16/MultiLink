#[cfg(any(test, all(windows, target_arch = "x86_64", feature = "wintun")))]
pub(crate) mod evidence;
mod fake;
pub(crate) mod journal;
#[cfg(any(test, all(windows, target_arch = "x86_64", feature = "wintun")))]
pub mod network;
mod paths;
#[cfg(test)]
mod recovery;
#[cfg(test)]
pub(crate) mod tests;
use crate::{
    FakeDevice, PacketDevice, PrivateFolder,
    plan::{Change, Key, Plan, Value},
};
pub use fake::{FakeSystem, Fault};
use journal::Journal;
use std::{collections::BTreeSet, io, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Apply(usize),
    Rollback,
    /// Fixed diagnostic label and numeric code only. Never retain raw error text.
    Journal {
        operation: &'static str,
        os_code: Option<i32>,
    },
    MissingIntent,
    RecoveryRequired,
}

/// Where and when an intent was written.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Origin {
    /// GUID of the network interface that the change belongs to.
    pub interface: u128,
    /// Changes with every start of the system. `None` if unknown.
    pub boot: Option<u32>,
    /// Seconds since the system started.
    pub uptime: u64,
}

/// What a [`Session`] needs from the network settings of a computer. The
/// simulated and the real Windows version implement it.
pub trait System: Send {
    /// The current value, or `None` if the resource does not exist.
    fn read(&self, key: Key) -> io::Result<Option<Value>>;

    /// Make one change for the intent `owner`, which is in the journal
    /// already. `None` gives the resource back to the user. The session reads
    /// the value again afterwards.
    fn write(&mut self, change: &Change, owner: Option<u64>) -> io::Result<()>;

    /// The present moment, to be stored with an intent for this resource.
    fn origin(&self, key: Key) -> io::Result<Origin>;

    /// Runs before the first undo of a restart. An error means that something
    /// cannot be explained by these intents. Nothing is changed then.
    fn check(&self, entries: &[Entry]) -> Result<(), Failure>;

    /// The intent that made what exists now. `None` if it was someone else.
    /// A value that merely looks the same proves nothing.
    fn owner(&self, key: Key, entries: &[Entry]) -> Result<Option<u64>, Failure>;

    /// A number above those of all intents so far.
    fn next_owner(&mut self, entries: &[Entry]) -> Option<u64>;

    /// Whether the adapter of this resource is certainly gone at the moment.
    /// An error means that this is unclear.
    fn adapter_missing(&self, _: Key) -> io::Result<bool> {
        Ok(false)
    }

    /// The intent is stored and its change comes next.
    fn journaled(&mut self, _: &Entry) -> Result<(), Failure> {
        Ok(())
    }

    /// The intent is gone from the journal.
    fn retired(&mut self, _: u64) {}

    /// Lets the simulation fail at a chosen step.
    fn fails(&mut self, _: Fault) -> bool {
        false
    }
}

/// The intent for one change, as the journal stores it.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Entry {
    /// Windows rejected this create. Retain capture dependencies without
    /// treating the other program's route as a candidate for undo.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) foreign: bool,
    pub(crate) change: Change,
    pub(crate) prior_owner: Option<u64>,
    pub(crate) owner: u64,
    pub(crate) origin: Origin,
}

/// A connection may have multiple increments (e.g. endpoint and MTU
/// changes). Failed increments roll back to their own starting point.
pub struct Session<S = FakeSystem> {
    system: S,
    entries: Vec<Entry>,
    needs_recovery: bool,
    journal: Option<Journal>,
}

impl<S: System> Session<S> {
    pub fn new(system: S) -> Self {
        Self {
            needs_recovery: system.check(&[]).is_err(),
            system,
            entries: Vec::new(),
            journal: None,
        }
    }

    /// Undo what an earlier process left behind before admitting a new plan.
    pub fn open(system: S, dir: &Arc<PrivateFolder>) -> Result<Self, Failure> {
        let (journal, entries) = Journal::load(dir)?;
        system.check(&entries)?;
        let mut session = Self {
            system,
            entries,
            needs_recovery: true,
            journal: Some(journal),
        };
        session.cleanup()?;
        Ok(session)
    }

    pub fn system(&self) -> &S {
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
        let result = self.system.write(step, Some(intent.owner));
        if matches!(step.key, Key::Route(..))
            && step.before.is_none()
            && result
                .as_ref()
                .is_err_and(|e| e.kind() == io::ErrorKind::AlreadyExists)
        {
            let rejected = self.entries.last_mut().expect("just prepared");
            rejected.foreign = true;
            if let Some(journal) = &self.journal {
                journal.reject(rejected)?;
            }
            return Err(Failure::Apply(i));
        }
        if result.is_err()
            || self.system.fails(Fault::After(i))
            || !self.reads(step.key, &step.after)
        {
            return Err(Failure::Apply(i));
        }
        Ok(())
    }

    fn reads(&self, key: Key, expected: &Option<Value>) -> bool {
        self.system.read(key).is_ok_and(|now| now == *expected)
    }

    fn prepare(&mut self, i: usize, step: &Change) -> Result<Entry, Failure> {
        let prior_owner = self.system.owner(step.key, &self.entries)?;
        if !self.reads(step.key, &step.before)
            || (step.after.is_none() && prior_owner.is_none())
            || self.system.fails(Fault::Before(i))
        {
            return Err(Failure::Apply(i));
        }
        let entry = Entry {
            foreign: false,
            change: step.clone(),
            prior_owner,
            origin: self
                .system
                .origin(step.key)
                .map_err(|_| Failure::Apply(i))?,
            owner: self
                .system
                .next_owner(&self.entries)
                .ok_or(Failure::Apply(i))?,
        };
        if let Some(journal) = &self.journal {
            journal.save(&entry)?;
            self.system.journaled(&entry)?;
        }
        self.entries.push(entry.clone());
        Ok(entry)
    }

    /// Undo remaining owned entries. Continue independent cleanup on error
    /// and keep failed entries for a later retry.
    pub fn cleanup(&mut self) -> Result<(), Failure> {
        if self.entries.is_empty() {
            self.system.check(&[])?;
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
        let mut failed = BTreeSet::new();
        for i in (base..self.pending()).rev() {
            let key = self.entries[i].change.key;
            if key.is_capture() != captures || failed.contains(&key) {
                continue;
            }
            if self.retire(i).is_err() {
                failed.insert(key);
            }
        }
        if !failed.is_empty() {
            Err(Failure::Rollback)
        } else {
            Ok(())
        }
    }

    /// Undo one change and forget its intent. An error keeps it.
    fn retire(&mut self, i: usize) -> Result<(), Failure> {
        let entry = self.entries[i].clone();
        self.undo(i, &entry)?;
        self.system.retired(entry.owner);
        self.entries.remove(i);
        Ok(())
    }

    fn undo(&mut self, i: usize, entry: &Entry) -> Result<(), Failure> {
        let key = entry.change.key;
        let read = |system: &S| system.read(key).map_err(|_| Failure::Rollback);
        if !entry.foreign
            && self.system.owner(key, &self.entries)? == Some(entry.owner)
            && read(&self.system)? == entry.change.after
        {
            if self.system.fails(Fault::Undo(i)) {
                return Err(Failure::Rollback);
            }
            if !self.cannot_return(&entry.change)? {
                self.system
                    .write(&entry.change.undo(), entry.prior_owner)
                    .map_err(|_| Failure::Rollback)?;
                if read(&self.system)? != entry.change.before {
                    return Err(Failure::Rollback);
                }
            }
        }
        // A foreign replacement on this adapter also needs the bypass
        // and leak controls. Keep the intent until the owner removes it.
        if key.is_capture() && read(&self.system)?.is_some() {
            return Err(Failure::Rollback);
        }
        match &self.journal {
            Some(journal) => journal.retire(entry.owner),
            None => Ok(()),
        }
    }

    /// We removed our own route to an old server, and its adapter is gone.
    /// Nobody misses this route, and Windows could not add it.
    fn cannot_return(&self, removed: &Change) -> Result<bool, Failure> {
        let (Key::Route(_, _, 32, _), None) = (removed.key, &removed.after) else {
            return Ok(false);
        };
        self.system
            .adapter_missing(removed.key)
            .map_err(|_| Failure::Rollback)
    }
}

impl Session<FakeSystem> {
    /// Operator-only recovery for the fake backend. Leave the original
    /// directory and an independently preserved backup untouched. A failed
    /// copy leaves partial evidence in the target. Use a fresh target on
    /// retry. Never open the suspect directory as a new connection.
    pub fn repair_from_backup(
        system: FakeSystem,
        backup: &Arc<PrivateFolder>,
        target: &Arc<PrivateFolder>,
    ) -> Result<Self, Failure> {
        let (_, entries) = Journal::load(backup)?;
        if system.owners.is_empty() {
            // A value-only snapshot cannot prove this is the right backup.
            return Err(Failure::MissingIntent);
        }
        system.check(&entries)?;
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
}
