//! One intent per write, in a [`PrivateFolder`]. Contains
//! configuration data.
//! The checksum detects corruption, not a malicious privileged writer.
//! File contents are synced before publication. Unix also syncs the directory.
//! Windows has no directory sync here. Process restart is tested. Power loss
//! may lose a published filename or resurrect a retired one. Startup checks
//! independent ownership evidence before processing any entry.
use super::{Entry, Failure};
use crate::PrivateFolder;
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

pub(crate) struct Journal(Arc<PrivateFolder>);

impl Journal {
    pub fn empty(dir: &Arc<PrivateFolder>) -> Result<Self, Failure> {
        let mut files = fs::read_dir(dir.path()).map_err(|_| Failure::Journal)?;
        if files.next().is_some() {
            return Err(Failure::Journal);
        }
        Ok(Self(Arc::clone(dir)))
    }

    pub fn load(dir: &Arc<PrivateFolder>) -> Result<(Self, Vec<Entry>), Failure> {
        let journal = Self(Arc::clone(dir));
        let mut entries = Vec::new();
        for item in fs::read_dir(dir.path()).map_err(|_| Failure::Journal)? {
            let item = item.map_err(|_| Failure::Journal)?;
            let path = item.path();
            if path.extension().is_none_or(|ext| ext != "json") {
                continue;
            }
            if !item.file_type().map_err(|_| Failure::Journal)?.is_file() {
                return Err(Failure::Journal);
            }
            let entry: Entry = read_checked(&path)?;
            if entry.owner == 0
                || path != journal.path(entry.owner)
                || entry.prior_owner.is_some_and(|id| id >= entry.owner)
            {
                return Err(Failure::Journal);
            }
            entries.push(entry);
        }
        entries.sort_by_key(|e| e.owner);
        Ok((journal, entries))
    }

    fn path(&self, owner: u64) -> PathBuf {
        self.0.path().join(format!("{owner:020}.json"))
    }

    pub fn save(&self, entry: &Entry) -> Result<(), Failure> {
        let path = self.path(entry.owner);
        let staging = path.with_extension("pending");
        write_checked(&staging, entry)?;
        // Publish atomically without overwriting an existing intent.
        fs::hard_link(&staging, &path).map_err(|_| Failure::Journal)?;
        remove_if_present(&staging)?;
        self.sync_directory_if_supported()
    }

    /// Atomically replace the intent with evidence of a definite refusal
    /// before rollback. Never leave a gap in capture protection.
    pub fn reject(&self, entry: &Entry) -> Result<(), Failure> {
        let path = self.path(entry.owner);
        let staging = path.with_extension("pending");
        write_checked(&staging, entry)?;
        fs::rename(staging, path).map_err(|_| Failure::Journal)?;
        self.sync_directory_if_supported()
    }

    pub fn retire(&self, owner: u64) -> Result<(), Failure> {
        remove_if_present(&self.path(owner))?;
        self.sync_directory_if_supported()
    }

    fn sync_directory_if_supported(&self) -> Result<(), Failure> {
        #[cfg(unix)]
        File::open(self.0.path())
            .and_then(|dir| dir.sync_all())
            .map_err(|_| Failure::Journal)?;
        Ok(())
    }
}

pub(crate) fn remove_if_present(path: &Path) -> Result<(), Failure> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other.map_err(|_| Failure::Journal),
    }
}

pub(crate) fn checksum(value: &impl Serialize) -> Result<[u8; 32], Failure> {
    let bytes = serde_json::to_vec(value).map_err(|_| Failure::Journal)?;
    Ok(Sha256::digest(bytes).into())
}

pub(crate) fn read_checked<T: Serialize + DeserializeOwned>(path: &Path) -> Result<T, Failure> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|f| f.take(65537).read_to_end(&mut bytes))
        .map_err(|_| Failure::Journal)?;
    if bytes.len() > 65536 {
        return Err(Failure::Journal);
    }
    let (value, digest): (T, [u8; 32]) =
        serde_json::from_slice(&bytes).map_err(|_| Failure::Journal)?;
    if digest != checksum(&value)? {
        return Err(Failure::Journal);
    }
    Ok(value)
}

/// Write a new file and flush its contents.
pub(crate) fn write_checked(path: &Path, value: &impl Serialize) -> Result<(), Failure> {
    let data = serde_json::to_vec(&(value, checksum(value)?)).map_err(|_| Failure::Journal)?;
    if data.len() > 65536 {
        return Err(Failure::Journal);
    }
    // A leftover staging file cannot represent an applied step. Create a
    // fresh inode instead of writing through a stale link.
    remove_if_present(path)?;
    let mut opts = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|_| Failure::Journal)?;
    f.write_all(&data)
        .and_then(|_| f.sync_all())
        .map_err(|_| Failure::Journal)
}
