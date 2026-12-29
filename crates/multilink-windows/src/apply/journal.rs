//! One immutable intent per simulated write. The directory must be private,
//! local, and exclusively held by the caller. Contains configuration data.
//! The checksum detects corruption, not a malicious privileged writer.
//! File contents are synced before publication. Unix also syncs the directory.
//! Windows has no directory sync here. Process restart is tested. Power loss
//! may lose a published filename or resurrect a retired one. Startup checks
//! independent simulated ownership evidence before processing any entry.
use super::{Entry, Failure};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

pub(super) struct Journal(PathBuf);

impl Journal {
    pub fn empty(dir: &Path) -> Result<Self, Failure> {
        if !fs::symlink_metadata(dir)
            .map_err(|_| Failure::Journal)?
            .is_dir()
            || fs::read_dir(dir)
                .map_err(|_| Failure::Journal)?
                .next()
                .is_some()
        {
            return Err(Failure::Journal);
        }
        Ok(Self(dir.to_owned()))
    }

    pub fn load(dir: &Path) -> Result<(Self, Vec<Entry>), Failure> {
        let journal = Self(dir.to_owned());
        let mut entries = Vec::new();
        for item in fs::read_dir(dir).map_err(|_| Failure::Journal)? {
            let item = item.map_err(|_| Failure::Journal)?;
            let path = item.path();
            if path.extension().is_none_or(|ext| ext != "json") {
                continue;
            }
            if !item.file_type().map_err(|_| Failure::Journal)?.is_file() {
                return Err(Failure::Journal);
            }
            let mut bytes = Vec::new();
            File::open(&path)
                .and_then(|f| f.take(65537).read_to_end(&mut bytes))
                .map_err(|_| Failure::Journal)?;
            if bytes.len() > 65536 {
                return Err(Failure::Journal);
            }
            let (entry, digest): (Entry, [u8; 32]) =
                serde_json::from_slice(&bytes).map_err(|_| Failure::Journal)?;
            if entry.owner == 0
                || path != journal.path(entry.owner)
                || digest != checksum(&entry)?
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
        self.0.join(format!("{owner:020}.json"))
    }

    pub fn save(&self, entry: &Entry) -> Result<(), Failure> {
        let path = self.path(entry.owner);
        let staging = path.with_extension("pending");
        let data = serde_json::to_vec(&(entry, checksum(entry)?)).map_err(|_| Failure::Journal)?;
        if data.len() > 65536 {
            return Err(Failure::Journal);
        }
        // A leftover staging file cannot represent an applied step. Create a
        // fresh inode instead of writing through a stale link.
        remove_if_present(&staging)?;
        let mut opts = OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts
            .write(true)
            .create_new(true)
            .open(&staging)
            .map_err(|_| Failure::Journal)?;
        f.write_all(&data)
            .and_then(|_| f.sync_all())
            .map_err(|_| Failure::Journal)?;
        drop(f);
        // Publish atomically without overwriting an existing intent.
        fs::hard_link(&staging, &path).map_err(|_| Failure::Journal)?;
        remove_if_present(&staging)?;
        self.sync_directory_if_supported()
    }

    pub fn retire(&self, owner: u64) -> Result<(), Failure> {
        remove_if_present(&self.path(owner))?;
        self.sync_directory_if_supported()
    }

    fn sync_directory_if_supported(&self) -> Result<(), Failure> {
        #[cfg(unix)]
        File::open(&self.0)
            .and_then(|dir| dir.sync_all())
            .map_err(|_| Failure::Journal)?;
        Ok(())
    }
}

fn remove_if_present(path: &Path) -> Result<(), Failure> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other.map_err(|_| Failure::Journal),
    }
}

pub(super) fn checksum(entry: &Entry) -> Result<[u8; 32], Failure> {
    let bytes = serde_json::to_vec(entry).map_err(|_| Failure::Journal)?;
    Ok(Sha256::digest(bytes).into())
}
