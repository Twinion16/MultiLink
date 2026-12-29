//! Checks around adapter creation that need no Windows call, so that tests
//! can cover them. Wintun itself removes, renames or replaces what it finds.
#[cfg(test)]
mod tests;

use std::io::{self, ErrorKind};

pub(super) const ADAPTER_NAME: &str = "MultiLink";

/// What already exists before Wintun is loaded.
#[derive(Debug, Default)]
pub(super) struct Surroundings {
    /// GUID of the interface that is named [`ADAPTER_NAME`].
    pub name_owner: Option<u128>,
    /// GUIDs of the interfaces that exist now.
    pub interfaces: Vec<u128>,
    /// Instance IDs of Wintun devices, including absent ones.
    pub wintun_devices: Vec<String>,
    /// Wintun packages in the driver store.
    pub driver_packages: Vec<String>,
}

impl Surroundings {
    /// Refuse if creating our adapter could change something that is not ours.
    /// Our own adapter may be left over from a crash; Wintun replaces it.
    pub fn check(&self, guid: u128, known_driver: Option<&str>) -> io::Result<()> {
        let refuse = |what: String| Err(io::Error::new(ErrorKind::AlreadyExists, what));
        if self.interfaces.contains(&guid) {
            return refuse("an interface with the MultiLink adapter GUID already exists".into());
        }
        if self.name_owner.is_some_and(|owner| owner != guid) {
            return refuse(format!(
                "another network interface is already named {ADAPTER_NAME}"
            ));
        }
        let ours = instance_id(guid);
        if let Some(id) = self
            .wintun_devices
            .iter()
            .find(|id| !id.eq_ignore_ascii_case(&ours))
        {
            return refuse(format!("another program uses Wintun: {id}"));
        }
        if let Some(name) = self
            .driver_packages
            .iter()
            .find(|name| Some(name.as_str()) != known_driver)
        {
            return refuse(format!("unknown Wintun driver installed: {name}"));
        }
        Ok(())
    }
}

fn instance_id(guid: u128) -> String {
    format!(
        r"SWD\WINTUN\{{{:08X}-{:04X}-{:04X}-{:04X}-{:012X}}}",
        guid >> 96,
        guid >> 80 & 0xFFFF,
        guid >> 64 & 0xFFFF,
        guid >> 48 & 0xFFFF,
        guid & 0xFFFF_FFFF_FFFF
    )
}

/// Wintun only logs a failed removal, so look whether the adapter is gone.
pub(super) fn confirm_removed(
    mut exists: impl FnMut() -> io::Result<bool>,
    mut pause: impl FnMut(),
) -> io::Result<()> {
    for _ in 0..20 {
        if !exists()? {
            return Ok(());
        }
        pause();
    }
    Err(io::Error::new(
        ErrorKind::TimedOut,
        "the MultiLink adapter still exists after closing it",
    ))
}
