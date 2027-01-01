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

// Static labels keep private filenames and network values out of Debug output.
fn io_failure(operation: &'static str) -> impl Fn(io::Error) -> Failure {
    move |error| Failure::Journal {
        operation,
        os_code: error.raw_os_error(),
    }
}

fn invalid(operation: &'static str) -> Failure {
    Failure::Journal {
        operation,
        os_code: None,
    }
}

pub(crate) struct Journal(Arc<PrivateFolder>);

impl Journal {
    pub fn empty(dir: &Arc<PrivateFolder>) -> Result<Self, Failure> {
        let mut files = fs::read_dir(dir.path()).map_err(io_failure("list directory"))?;
        if files.next().is_some() {
            return Err(invalid("expected empty directory"));
        }
        Ok(Self(Arc::clone(dir)))
    }

    pub fn load(dir: &Arc<PrivateFolder>) -> Result<(Self, Vec<Entry>), Failure> {
        let journal = Self(Arc::clone(dir));
        let mut entries = Vec::new();
        for item in fs::read_dir(dir.path()).map_err(io_failure("list directory"))? {
            let item = item.map_err(io_failure("read directory entry"))?;
            let path = item.path();
            if path.extension().is_none_or(|ext| ext != "json") {
                continue;
            }
            if !item
                .file_type()
                .map_err(io_failure("read file type"))?
                .is_file()
            {
                return Err(invalid("expected regular file"));
            }
            let entry: Entry = read_checked(&path)?;
            if entry.owner == 0
                || path != journal.path(entry.owner)
                || entry.prior_owner.is_some_and(|id| id >= entry.owner)
            {
                return Err(invalid("validate intent"));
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
        publish_new(&staging, &path).map_err(io_failure("publish intent"))?;
        self.sync_directory_if_supported()
    }

    /// Atomically replace the intent with evidence of a definite refusal
    /// before rollback. Never leave a gap in capture protection.
    pub fn reject(&self, entry: &Entry) -> Result<(), Failure> {
        let path = self.path(entry.owner);
        let staging = path.with_extension("pending");
        write_checked(&staging, entry)?;
        fs::rename(staging, path).map_err(io_failure("publish refusal"))?;
        self.sync_directory_if_supported()
    }

    pub fn retire(&self, owner: u64) -> Result<(), Failure> {
        remove_if_present(&self.path(owner))?;
        self.sync_directory_if_supported()
    }

    fn sync_directory_if_supported(&self) -> Result<(), Failure> {
        #[cfg(unix)]
        File::open(self.0.path())
            .map_err(io_failure("open directory"))?
            .sync_all()
            .map_err(io_failure("sync directory"))?;
        Ok(())
    }
}

/// Publish atomically without overwriting an existing intent.
///
/// Not through a hard link: for about a second Windows sometimes refuses to
/// replace a file that had a second name, and `reject` must replace it.
#[cfg(windows)]
fn publish_new(staging: &Path, path: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;
    let wide = |path: &Path| -> Vec<u16> { path.as_os_str().encode_wide().chain([0]).collect() };
    let (from, to) = (wide(staging), wide(path));
    // Without flags an existing target is an error.
    // SAFETY: two terminated paths that live until the call returns.
    match unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

#[cfg(not(windows))]
fn publish_new(staging: &Path, path: &Path) -> io::Result<()> {
    fs::hard_link(staging, path)?;
    fs::remove_file(staging)
}

pub(crate) fn remove_if_present(path: &Path) -> Result<(), Failure> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other.map_err(io_failure("remove file")),
    }
}

pub(crate) fn checksum(value: &impl Serialize) -> Result<[u8; 32], Failure> {
    let bytes = serde_json::to_vec(value).map_err(|_| invalid("encode checksum"))?;
    Ok(Sha256::digest(bytes).into())
}

pub(crate) fn read_checked<T: Serialize + DeserializeOwned>(path: &Path) -> Result<T, Failure> {
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(io_failure("open file"))?
        .take(65537)
        .read_to_end(&mut bytes)
        .map_err(io_failure("read file"))?;
    if bytes.len() > 65536 {
        return Err(invalid("file too large"));
    }
    let (value, digest): (T, [u8; 32]) =
        serde_json::from_slice(&bytes).map_err(|_| invalid("decode"))?;
    if digest != checksum(&value)? {
        return Err(invalid("verify checksum"));
    }
    Ok(value)
}

/// Write a new file and flush its contents.
pub(crate) fn write_checked(path: &Path, value: &impl Serialize) -> Result<(), Failure> {
    let data =
        serde_json::to_vec(&(value, checksum(value)?)).map_err(|_| invalid("encode entry"))?;
    if data.len() > 65536 {
        return Err(invalid("entry too large"));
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
        .map_err(io_failure("create file"))?;
    f.write_all(&data).map_err(io_failure("write file"))?;
    f.sync_all().map_err(io_failure("sync file"))
}
