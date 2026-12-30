//! Checks around adapter creation that need no Windows call, so that tests
//! can cover them. Wintun itself removes, renames or replaces what it finds.
mod record;
#[cfg(test)]
mod tests;

use crate::PrivateFolder;
use record::Record;
use std::io::{self, ErrorKind};

pub(super) const ADAPTER_NAME: &str = "MultiLink";

/// Wintun installs its driver within this time after our intent. A package
/// that appears later belongs to another program.
const CREATION_SECONDS: u64 = 120;

/// What already exists before Wintun is loaded.
#[derive(Clone, Debug, Default)]
pub(super) struct Surroundings {
    /// GUID of the interface that is named [`ADAPTER_NAME`].
    pub name_owner: Option<u128>,
    /// GUIDs of the interfaces that exist now.
    pub interfaces: Vec<u128>,
    /// Instance IDs of Wintun devices, including absent ones.
    pub wintun_devices: Vec<String>,
    /// Wintun packages in the driver store.
    pub driver_packages: Vec<DriverPackage>,
}

#[derive(Clone, Debug)]
pub(super) struct DriverPackage {
    /// The folder name. It contains a hash of the package.
    pub name: String,
    /// Seconds since 1970.
    pub created: u64,
}

impl Surroundings {
    /// Refuse if creating our adapter could change something that is not
    /// ours. A crash can leave our adapter and driver behind, but a name or a
    /// GUID proves nothing. Only our record of the creation does.
    ///
    /// Returns the installed driver package if it is ours.
    fn check(&self, guid: u128, record: Option<&Record>) -> io::Result<Option<String>> {
        let refuse = |what: String| Err(io::Error::new(ErrorKind::AlreadyExists, what));
        if record.is_some_and(|record| record.adapter != guid) {
            return refuse("the MultiLink journal belongs to another adapter".into());
        }
        if self.interfaces.contains(&guid) {
            return refuse(
                "an interface with the MultiLink adapter GUID already exists. \
                 Is MultiLink running already?"
                    .into(),
            );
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
            return refuse(format!(
                "another program uses Wintun: {id}. MultiLink does not touch it and cannot \
                 start next to it. Remove that program, for example another VPN, and try again"
            ));
        }
        if record.is_none() && (self.name_owner.is_some() || !self.wintun_devices.is_empty()) {
            return refuse(
                "an adapter with the MultiLink GUID was found, but there is no record that \
                 MultiLink created it"
                    .into(),
            );
        }
        let ours = |package: &DriverPackage| {
            record.is_some_and(|record| match (&record.driver, record.creating_since) {
                (Some(driver), _) => *driver == package.name,
                (None, Some(since)) => package
                    .created
                    .checked_sub(since)
                    .is_some_and(|after| after <= CREATION_SECONDS),
                (None, None) => false,
            })
        };
        if let Some(package) = self.driver_packages.iter().find(|package| !ours(package)) {
            return refuse(format!(
                "the Wintun driver of another program is installed: {}. MultiLink has no record \
                 of installing it and does not touch it. Remove that program, for example \
                 another VPN, and its driver, and try again",
                package.name
            ));
        }
        match &self.driver_packages[..] {
            [] => Ok(None),
            [package] => Ok(Some(package.name.clone())),
            _ => refuse("more than one Wintun driver is installed".into()),
        }
    }
}

/// The steps that need Windows. Tests simulate them.
pub(super) trait Creation {
    type Image;
    type Library;
    type Adapter;

    /// Seconds since 1970.
    fn now(&self) -> io::Result<u64>;
    fn look(&mut self) -> io::Result<Surroundings>;
    /// Returns the locked image and an optional warning for the log.
    fn verify(&mut self) -> io::Result<(Self::Image, Option<&'static str>)>;
    fn warn(&mut self, message: &str);
    fn load(&mut self, image: Self::Image) -> io::Result<Self::Library>;
    fn create(&mut self, library: Self::Library) -> io::Result<Self::Adapter>;
}

/// Create an adapter in the only allowed order. The first check avoids
/// needless work. Verifying and logging take time, so it is repeated right
/// before loading, because the DLL then already removes old-style adapters,
/// and right before creating.
///
/// Loading can clean up old devices but cannot install a driver. Save the
/// creation intent only after loading. If the program stops at any later
/// point, the next start recognises what this one left behind. All checks use
/// the earlier record: the new one would also excuse a driver that another
/// program installs in this moment.
///
/// Another program can still add an adapter or a driver in the moment after
/// a check. Windows offers no way to rule that out.
pub(super) fn create_adapter<C: Creation>(
    steps: &mut C,
    guid: u128,
    folder: &PrivateFolder,
) -> io::Result<C::Adapter> {
    if guid == 0 {
        return Err(ErrorKind::InvalidInput.into());
    }
    let earlier = Record::load(folder)?;
    steps.look()?.check(guid, earlier.as_ref())?;
    let (image, warning) = steps.verify()?;
    if let Some(warning) = warning {
        steps.warn(warning);
    }
    steps.look()?.check(guid, earlier.as_ref())?;
    let library = steps.load(image)?;
    let driver = steps.look()?.check(guid, earlier.as_ref())?;
    let intent = Record {
        adapter: guid,
        driver,
        creating_since: Some(steps.now()?),
    };
    intent.save(folder)?;
    // The durable write can take time. Never use the new intent as proof here.
    if let Err(error) = steps
        .look()
        .and_then(|seen| seen.check(guid, earlier.as_ref()))
    {
        Record::restore(folder, earlier.as_ref())?;
        return Err(error);
    }
    let adapter = steps.create(library)?;
    match &steps.look()?.driver_packages[..] {
        [package] => Record {
            adapter: guid,
            driver: Some(package.name.clone()),
            creating_since: None,
        }
        .save(folder)?,
        _ => return Err(io::Error::other("expected exactly one Wintun driver")),
    }
    Ok(adapter)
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
