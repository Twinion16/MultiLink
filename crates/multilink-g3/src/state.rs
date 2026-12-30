//! What the harness remembers between its runs, also after a crash.

use std::fs;
use std::io;
use std::path::Path;

use multilink_windows::plan::{Key, Snapshot, Value};
use serde::{Deserialize, Serialize};

use crate::lab::{Event, Point};

const VERSION: u32 = 1;
const FILE: &str = "state.json";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    version: u32,
    /// The clean network settings. A list, because JSON has no such keys.
    baseline: Option<Vec<(Key, Value)>>,
    pub running: Option<Running>,
    /// Something was not as expected. Only a new checkpoint helps.
    pub stopped: bool,
    pub next_end: Point,
    pub results: Vec<Outcome>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Running {
    pub harness: String,
    pub step: String,
    pub since_unix: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    pub step: String,
    pub passed: bool,
    pub notes: Vec<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            version: VERSION,
            baseline: None,
            running: None,
            stopped: false,
            next_end: Point {
                number: 1,
                event: Event::EndBefore,
            },
            results: Vec::new(),
        }
    }
}

impl State {
    /// A damaged file is an error, because a step could have been running.
    pub fn load(folder: &Path) -> io::Result<Self> {
        let text = match fs::read(folder.join(FILE)) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        let state: Self = serde_json::from_slice(&text)?;
        match state.version {
            VERSION => Ok(state),
            _ => Err(io::Error::other("the state is from another version")),
        }
    }

    pub fn save(&self, folder: &Path) -> io::Result<()> {
        let new = folder.join("state.new");
        let mut file = fs::File::create(&new)?;
        serde_json::to_writer_pretty(&mut file, self)?;
        // It must survive a loss of power.
        file.sync_all()?;
        drop(file);
        fs::rename(new, folder.join(FILE))
    }

    pub fn baseline(&self) -> Option<Snapshot> {
        Some(self.baseline.as_ref()?.iter().cloned().collect())
    }

    pub fn set_baseline(&mut self, snapshot: Snapshot) {
        self.baseline = Some(snapshot.into_iter().collect());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_survives_and_damage_is_noticed() {
        let folder =
            std::env::temp_dir().join(format!("multilink-g3-state-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let mut state = State::load(&folder).unwrap();
        assert_eq!(state, State::default());
        let baseline = Snapshot::from([(Key::Mtu(1), Value::Mtu(1_500))]);
        state.set_baseline(baseline.clone());
        state.stopped = true;
        state.save(&folder).unwrap();
        state.save(&folder).unwrap();
        let loaded = State::load(&folder);
        fs::write(folder.join(FILE), "{}").unwrap();
        let damaged = State::load(&folder);
        fs::remove_dir_all(&folder).unwrap();

        assert_eq!(loaded.as_ref().unwrap(), &state);
        assert_eq!(loaded.unwrap().baseline(), Some(baseline));
        damaged.unwrap_err();
    }
}
