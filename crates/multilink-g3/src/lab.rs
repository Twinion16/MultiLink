//! What the harness needs from the virtual machine and from the person who
//! runs it. Tests replace both.

use std::io;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use multilink_windows::PrivateFolder;
use multilink_windows::apply::{Entry, Failure, Origin, System};
use multilink_windows::plan::{Change, Key, Path, Snapshot, Value};

pub const CLIENT: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 13);
/// The harness itself answers pings to this address.
pub const PEER: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 1);
pub const PREFIX: u8 = 24;
pub const MTU: u16 = 1_400;
/// Nobody answers there. The routes to them are what matters.
pub const SERVERS: [Ipv4Addr; 2] = [
    Ipv4Addr::new(203, 0, 113, 90),
    Ipv4Addr::new(203, 0, 113, 91),
];

#[cfg(any(windows, target_os = "linux"))]
pub trait Lab: Sync {
    type System: System + 'static;
    type Adapter: multilink_windows::connection::Adapter<Device: Send>;

    fn system(&self) -> Self::System;
    /// Network settings without the filters. Read only.
    fn snapshot(&self) -> io::Result<Snapshot>;
    /// Lab-A and Lab-B, if they are connected. Read only.
    fn paths(&self) -> io::Result<[Option<Path>; 2]>;
    /// The folder of the journal, or a second one that has no record.
    fn journal(&self, without_record: bool) -> io::Result<Arc<PrivateFolder>>;
    fn create(
        &self,
        journal: &PrivateFolder,
        warn: &mut dyn FnMut(&str),
    ) -> io::Result<Self::Adapter>;
    fn sleep(&self, time: Duration);
    fn now_unix(&self) -> u64;
    /// When Windows was started.
    fn started_unix(&self) -> u64;
    /// End this process at once, without any cleanup. In tests it returns.
    fn halt(&self);
    /// Whether a test has ended the process.
    fn is_halted(&self) -> bool {
        false
    }
}

/// The person at the console.
pub trait Owner {
    fn show(&mut self, text: &str);
    /// Show the text and return what was typed.
    fn ask(&mut self, text: &str) -> io::Result<String>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Event {
    /// The change fails.
    Fail,
    /// The process ends with the intent in the journal, but without the change.
    EndBefore,
    /// The process ends right after the change.
    EndAfter,
}

/// Lets something happen at one chosen change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Point {
    /// The first change has number 1.
    pub number: usize,
    pub event: Event,
}

/// Passes everything on, except at the chosen point.
pub struct Interrupted<S> {
    system: S,
    point: Option<Point>,
    changes: Arc<AtomicUsize>,
    halt: Box<dyn Fn() + Send>,
}

impl<S> Interrupted<S> {
    pub fn new(
        system: S,
        point: Option<Point>,
        changes: Arc<AtomicUsize>,
        halt: impl Fn() + Send + 'static,
    ) -> Self {
        Self {
            system,
            point,
            changes,
            halt: Box::new(halt),
        }
    }
}

impl<S: System> System for Interrupted<S> {
    fn read(&self, key: Key) -> io::Result<Option<Value>> {
        self.system.read(key)
    }

    fn write(&mut self, change: &Change, owner: Option<u64>) -> io::Result<()> {
        let number = self.changes.fetch_add(1, Ordering::SeqCst) + 1;
        let event = self
            .point
            .filter(|point| point.number == number)
            .map(|point| point.event);
        match event {
            None => self.system.write(change, owner),
            Some(Event::Fail) => Err(io::Error::other("a failure for the test")),
            Some(Event::EndBefore) => {
                (self.halt)();
                Err(io::Error::other("ended before the change"))
            }
            Some(Event::EndAfter) => {
                let result = self.system.write(change, owner);
                (self.halt)();
                result
            }
        }
    }

    fn origin(&self, key: Key) -> io::Result<Origin> {
        self.system.origin(key)
    }

    fn check(&self, entries: &[Entry]) -> Result<(), Failure> {
        self.system.check(entries)
    }

    fn owner(&self, key: Key, entries: &[Entry]) -> Result<Option<u64>, Failure> {
        self.system.owner(key, entries)
    }

    fn next_owner(&mut self, entries: &[Entry]) -> Option<u64> {
        self.system.next_owner(entries)
    }

    fn adapter_missing(&self, key: Key) -> io::Result<bool> {
        self.system.adapter_missing(key)
    }

    fn journaled(&mut self, entry: &Entry) -> Result<(), Failure> {
        self.system.journaled(entry)
    }

    fn retired(&mut self, owner: u64) {
        self.system.retired(owner);
    }
}
