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

/// Create an adapter in the only allowed order. `check` compares the
/// [`Surroundings`]. The first check avoids needless work. Verifying and
/// logging take time, so it is repeated right before loading, because the DLL
/// then already removes old-style adapters, and right before creating.
///
/// Another program can still add an adapter or a driver in the moment after
/// a check. Windows offers no way to rule that out.
///
/// `verify` returns the locked image and an optional warning for the log.
pub(super) fn create_in_order<Image, Library, Adapter>(
    mut check: impl FnMut() -> io::Result<()>,
    verify: impl FnOnce() -> io::Result<(Image, Option<&'static str>)>,
    warn: &mut dyn FnMut(&str),
    load: impl FnOnce(Image) -> io::Result<Library>,
    create: impl FnOnce(Library) -> io::Result<Adapter>,
) -> io::Result<Adapter> {
    check()?;
    let (image, warning) = verify()?;
    if let Some(warning) = warning {
        warn(warning);
    }
    check()?;
    let library = load(image)?;
    check()?;
    create(library)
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
