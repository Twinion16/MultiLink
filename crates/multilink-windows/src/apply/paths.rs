//! Keeps the routes to the server while phones come and go.
use super::{Failure, Session, System};
use crate::plan::{Key, Path, Plan};
use std::{collections::BTreeSet, net::Ipv4Addr};

impl<S: System> Session<S> {
    /// Give every connected network a route to the server if it has none, for
    /// example because the phone was unplugged. Our own route through an
    /// earlier gateway of the same network goes. Routes of the user stay.
    ///
    /// Returns for every path whether a route was added. After an error, the
    /// caller tries again later.
    pub fn follow_paths(&mut self, server: Ipv4Addr, paths: &[Path]) -> Vec<Result<bool, Failure>> {
        paths
            .iter()
            .map(|path| self.follow_path(server, *path))
            .collect()
    }

    fn follow_path(&mut self, server: Ipv4Addr, path: Path) -> Result<bool, Failure> {
        if self.needs_recovery {
            return Err(Failure::RecoveryRequired);
        }
        let current = Key::Route(path.interface, server, 32, path.gateway);
        let is_old = |key: &Key| {
            matches!(key, Key::Route(interface, to, 32, _)
                if (*interface, *to) == (path.interface, server) && *key != current)
        };
        let keys = self.entries.iter().map(|entry| entry.change.key);
        for old in keys.filter(is_old).collect::<BTreeSet<_>>() {
            self.release(old)?;
        }
        let found = self
            .system
            .read(current)
            .map_err(|_| Failure::RecoveryRequired)?;
        if found.is_some() {
            return Ok(false);
        }
        // The old intents describe a route that no longer exists. Without
        // this, the journal would grow with every reconnection.
        self.release(current)?;
        self.apply(&Plan::server_route(server, path)).map(|()| true)
    }

    /// Undo all changes to one resource. An error keeps the remaining intents.
    fn release(&mut self, key: Key) -> Result<(), Failure> {
        for i in (0..self.pending()).rev() {
            if self.entries[i].change.key == key {
                self.retire(i)?;
            }
        }
        Ok(())
    }
}
