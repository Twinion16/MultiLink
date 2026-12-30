//! The log: one JSON object per line. Keys and packets never get here.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};

/// Shared by the service and its connection, which writes its own lines.
#[derive(Clone)]
pub struct Log(Arc<Mutex<dyn Write + Send>>);

impl Log {
    pub fn new(output: impl Write + Send + 'static) -> Self {
        Self(Arc::new(Mutex::new(output)))
    }

    pub fn event(&self, level: &str, event: &str, details: Value) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let mut line = Map::new();
        let unix_ms = now.map_or(0, |now| now.as_millis() as u64);
        line.insert("unix_ms".to_owned(), json!(unix_ms));
        line.insert("level".to_owned(), json!(level));
        line.insert("event".to_owned(), json!(event));
        if let Value::Object(details) = details {
            line.extend(details);
        }
        // One call for the whole line, so that lines do not mix. A log that
        // cannot be written must not stop anything.
        let _ = self
            .clone()
            .write_all(format!("{}\n", Value::Object(line)).as_bytes());
    }
}

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut output = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        output.write_all(bytes)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .flush()
    }
}

/// A log file with a limit. The full one is kept once, under another name.
pub struct LimitedFile {
    path: PathBuf,
    file: File,
    size: u64,
    max: u64,
}

impl LimitedFile {
    pub fn open(path: &Path, max: u64) -> io::Result<Self> {
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        Ok(Self {
            path: path.to_owned(),
            size: file.metadata()?.len(),
            file,
            max,
        })
    }
}

impl Write for LimitedFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.size >= self.max {
            fs::copy(&self.path, self.path.with_extension("old.log"))?;
            self.file = File::create(&self.path)?;
            self.size = 0;
        }
        self.file.write_all(bytes)?;
        self.size += bytes.len() as u64;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_log_file_starts_again_and_keeps_the_last_one() {
        let folder = std::env::temp_dir().join(format!("multilinkd-log-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("service.log");
        let log = Log::new(LimitedFile::open(&path, 200).unwrap());
        for number in 0..100 {
            log.event("info", "test", json!({ "number": number }));
        }
        drop(log);
        let read = |name: &str| fs::read_to_string(folder.join(name)).unwrap();
        let (now, before) = (read("service.log"), read("service.old.log"));
        let files = fs::read_dir(&folder).unwrap().count();
        fs::remove_dir_all(&folder).unwrap();

        assert_eq!(files, 2);
        assert!(now.len() < 400 && before.len() < 400);
        let last: Value = serde_json::from_str(now.lines().last().unwrap()).unwrap();
        assert_eq!(last["number"], 99);
        assert_eq!(last["event"], "test");
        for line in before.lines().chain(now.lines()) {
            serde_json::from_str::<Value>(line).unwrap();
        }
    }
}
