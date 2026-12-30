//! Proof that MultiLink created an adapter and installed a driver.
use crate::{
    PrivateFolder,
    apply::journal::{read_checked, remove_if_present, write_checked},
};
use std::{
    fs::{self, OpenOptions},
    io::{self, ErrorKind},
};

/// Not `.json`: those files belong to the journal of the network settings.
const FILE: &str = "adapter.record";

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Record {
    /// GUID of our adapter.
    pub adapter: u128,
    /// The driver package that is ours, by its folder name. In an intent it is
    /// the one that was already installed.
    pub driver: Option<String>,
    /// Set in an intent, in seconds since 1970. A finished creation has none.
    pub creating_since: Option<u64>,
}

impl Record {
    /// `None` if MultiLink never created an adapter on this computer.
    pub fn load(folder: &PrivateFolder) -> io::Result<Option<Self>> {
        let path = folder.path().join(FILE);
        match fs::symlink_metadata(&path) {
            Ok(_) => read_checked(&path).map(Some).map_err(|_| {
                io::Error::new(
                    ErrorKind::InvalidData,
                    "the MultiLink record of its adapter is damaged",
                )
            }),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Replaces the earlier record at once. A crash leaves the old or the new
    /// one, never a part.
    pub fn save(&self, folder: &PrivateFolder) -> io::Result<()> {
        let path = folder.path().join(FILE);
        let staging = path.with_extension("pending");
        write_checked(&staging, self).map_err(|_| not_saved())?;
        fs::rename(&staging, &path)?;
        // Flush again, so that the new name is stored as well.
        OpenOptions::new().write(true).open(&path)?.sync_all()
    }

    pub fn restore(folder: &PrivateFolder, earlier: Option<&Self>) -> io::Result<()> {
        match earlier {
            Some(record) => record.save(folder),
            None => remove_if_present(&folder.path().join(FILE)).map_err(|_| not_saved()),
        }
    }
}

fn not_saved() -> io::Error {
    io::Error::other("cannot write the MultiLink record of its adapter")
}
