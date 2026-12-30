use super::*;
use crate::folder::tests::Temp;
use std::{
    cell::Cell,
    panic::{AssertUnwindSafe, catch_unwind},
};

const OURS: u128 = 0x0123_4567_89AB_CDEF_0123_4567_89AB_CDEF;
const OUR_DEVICE: &str = r"SWD\Wintun\{01234567-89ab-cdef-0123-456789abcdef}";
const OTHER: u128 = 7;
const PACKAGE: &str = "wintun.inf_amd64_0123456789abcdef";
const FOREIGN: &str = "wintun.inf_amd64_other";
const NOW: u64 = 1_000_000;

fn package(name: &str, created: u64) -> DriverPackage {
    DriverPackage {
        name: name.into(),
        created,
    }
}

fn packages(names: &[&str]) -> Surroundings {
    Surroundings {
        driver_packages: names.iter().map(|name| package(name, NOW)).collect(),
        ..Default::default()
    }
}

fn devices(ids: &[&str]) -> Surroundings {
    Surroundings {
        wintun_devices: ids.iter().map(|id| id.to_string()).collect(),
        ..Default::default()
    }
}

/// The record of a finished creation.
fn finished(driver: &str) -> Record {
    Record {
        adapter: OURS,
        driver: Some(driver.into()),
        creating_since: None,
    }
}

/// The record of a creation that started on a computer without Wintun.
fn started(since: u64) -> Record {
    Record {
        adapter: OURS,
        driver: None,
        creating_since: Some(since),
    }
}

fn refused(found: Surroundings, record: Option<&Record>) -> String {
    let error = found.check(OURS, record).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    error.to_string()
}

#[test]
fn a_clean_computer_is_accepted() {
    let clean = Surroundings::default();
    assert_eq!(clean.check(OURS, None).unwrap(), None);
    assert_eq!(clean.check(OURS, Some(&finished(PACKAGE))).unwrap(), None);
    assert_eq!(clean.check(OURS, Some(&started(NOW))).unwrap(), None);
}

#[test]
fn a_foreign_interface_with_our_name_is_never_renamed() {
    for record in [None, Some(&finished(PACKAGE))] {
        let found = Surroundings {
            name_owner: Some(OTHER),
            ..Default::default()
        };
        assert!(refused(found, record).contains("named MultiLink"));
    }
}

#[test]
fn an_interface_with_our_guid_is_refused() {
    for record in [None, Some(&finished(PACKAGE))] {
        let found = Surroundings {
            interfaces: vec![OTHER, OURS],
            ..Default::default()
        };
        assert!(refused(found, record).contains("GUID"));
    }
}

#[test]
fn wintun_devices_of_other_programs_are_refused() {
    for id in [
        r"SWD\WINTUN\{00000000-0000-0000-0000-000000000007}",
        r"ROOT\NET\0000",
        r"SWD\WINTUN\{01234567-89AB-CDEF-0123-456789ABCDEF}X",
    ] {
        for record in [None, Some(&finished(PACKAGE)), Some(&started(NOW))] {
            let message = refused(devices(&[id]), record);
            assert!(message.contains(id));
            assert!(message.contains("another program uses Wintun"));
        }
    }
}

#[test]
fn an_adapter_with_our_guid_needs_our_record() {
    let left_over = || {
        let mut found = devices(&[OUR_DEVICE]);
        found.name_owner = Some(OURS);
        found
    };
    assert!(refused(left_over(), None).contains("no record"));
    let mut named = left_over();
    named.wintun_devices.clear();
    assert!(refused(named, None).contains("no record"));

    left_over().check(OURS, Some(&finished(PACKAGE))).unwrap();
    left_over().check(OURS, Some(&started(NOW))).unwrap();
    let mut found = left_over();
    found.wintun_devices.push(r"ROOT\NET\0001".into());
    refused(found, Some(&finished(PACKAGE)));
}

#[test]
fn a_record_for_another_adapter_proves_nothing() {
    let record = Record {
        adapter: OTHER,
        ..finished(PACKAGE)
    };
    for found in [
        Surroundings::default(),
        devices(&[OUR_DEVICE]),
        packages(&[PACKAGE]),
    ] {
        assert!(refused(found, Some(&record)).contains("another adapter"));
    }
}

#[test]
fn a_driver_needs_our_record_of_the_same_package() {
    assert!(refused(packages(&[PACKAGE]), None).contains(PACKAGE));
    let ours = finished(PACKAGE);
    let kept = packages(&[PACKAGE]).check(OURS, Some(&ours)).unwrap();
    assert_eq!(kept.as_deref(), Some(PACKAGE));
    let message = refused(packages(&[PACKAGE]), Some(&finished(FOREIGN)));
    assert!(message.contains(PACKAGE));
    assert!(message.contains("another program"));
    for both in [[PACKAGE, FOREIGN], [FOREIGN, PACKAGE]] {
        assert!(refused(packages(&both), Some(&ours)).contains(FOREIGN));
    }
}

#[test]
fn a_driver_from_an_interrupted_creation_is_recognised_by_its_time() {
    let check = |created, record: &Record| {
        let found = Surroundings {
            driver_packages: vec![package(PACKAGE, created)],
            ..Default::default()
        };
        found.check(OURS, Some(record))
    };
    for seconds in [0, 5, CREATION_SECONDS] {
        let kept = check(NOW + seconds, &started(NOW)).unwrap();
        assert_eq!(kept.as_deref(), Some(PACKAGE));
    }
    for created in [0, NOW - 1, NOW + CREATION_SECONDS + 1, u64::MAX] {
        let message = check(created, &started(NOW)).unwrap_err().to_string();
        assert!(message.contains("another program"), "{message}");
    }
    // The driver was there before, so the time says nothing about this one.
    let update = Record {
        driver: Some(FOREIGN.into()),
        ..started(NOW)
    };
    check(NOW, &update).unwrap_err();
    // A finished creation without a driver explains no driver at all.
    let finished = Record {
        creating_since: None,
        ..started(NOW)
    };
    check(NOW, &finished).unwrap_err();
    // Two new packages: at least one is not ours.
    refused(packages(&[PACKAGE, FOREIGN]), Some(&started(NOW)));
}

#[test]
fn removal_is_confirmed_or_reported() {
    let looks = Cell::new(0);
    let after = |n| {
        looks.set(0);
        move |looks: &Cell<u32>| {
            looks.set(looks.get() + 1);
            Ok(looks.get() <= n)
        }
    };
    let slow = after(3);
    confirm_removed(|| slow(&looks), || {}).unwrap();
    assert_eq!(looks.get(), 4);

    let pauses = Cell::new(0);
    let error = confirm_removed(|| Ok(true), || pauses.set(pauses.get() + 1)).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::TimedOut);
    assert!(pauses.get() > 0);

    let error = confirm_removed(|| Err(ErrorKind::PermissionDenied.into()), || {}).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::PermissionDenied);
}

/// A simulated computer. It survives a crash of the program that uses it.
struct Computer {
    folder: Temp,
    found: Surroundings,
    clock: u64,
    warning: Option<&'static str>,
    log: Vec<&'static str>,
    /// What happens when the step with this number starts.
    event: Option<(usize, Event)>,
}

#[derive(Clone, Copy)]
enum Event {
    Crash,
    Fail,
    ForeignDriver,
}

impl Computer {
    fn new() -> Self {
        Self {
            folder: Temp::new(),
            found: Surroundings::default(),
            clock: NOW,
            warning: Some("warning"),
            log: Vec::new(),
            event: None,
        }
    }

    fn step(&mut self, name: &'static str) -> io::Result<()> {
        self.log.push(name);
        match self.event {
            Some((step, event)) if step == self.log.len() => match event {
                Event::Crash => std::panic::resume_unwind(Box::new("crash")),
                Event::Fail => return Err(ErrorKind::Other.into()),
                Event::ForeignDriver => {
                    let foreign = package(FOREIGN, self.clock);
                    self.found.driver_packages.push(foreign);
                }
            },
            _ => {}
        }
        Ok(())
    }

    fn create(&mut self) -> io::Result<()> {
        self.log.clear();
        let folder = self.folder.0.clone();
        create_adapter(self, OURS, &folder)
    }

    fn crash_at(&mut self, step: usize) -> bool {
        self.event = Some((step, Event::Crash));
        let crashed = catch_unwind(AssertUnwindSafe(|| self.create())).is_err();
        self.event = None;
        // Windows removes the adapter of a program that is gone, but keeps
        // the absent device and the driver.
        self.found.interfaces.clear();
        crashed
    }

    fn record(&self) -> Option<Record> {
        Record::load(&self.folder.0).unwrap()
    }
}

impl Creation for Computer {
    type Image = ();
    type Library = ();
    type Adapter = ();

    fn now(&self) -> io::Result<u64> {
        Ok(self.clock)
    }

    fn look(&mut self) -> io::Result<Surroundings> {
        self.step("look")?;
        Ok(self.found.clone())
    }

    fn verify(&mut self) -> io::Result<((), Option<&'static str>)> {
        self.step("verify")?;
        Ok(((), self.warning))
    }

    fn warn(&mut self, _: &str) {
        self.step("warn").unwrap();
    }

    fn load(&mut self, (): ()) -> io::Result<()> {
        // Loading does not install the driver. No fresh ownership window yet.
        assert_ne!(
            self.record().and_then(|r| r.creating_since),
            Some(self.clock)
        );
        self.step("load")
    }

    fn create(&mut self, (): ()) -> io::Result<()> {
        assert_eq!(self.record().unwrap().creating_since, Some(self.clock));
        self.step("before the driver")?;
        if self.found.driver_packages.is_empty() {
            self.found.driver_packages = vec![package(PACKAGE, self.clock + 2)];
        }
        self.step("before the adapter")?;
        self.found.wintun_devices = vec![OUR_DEVICE.into()];
        self.found.interfaces = vec![OURS];
        self.step("created")
    }
}

const ALL: [&str; 10] = [
    "look",
    "verify",
    "warn",
    "look",
    "load",
    "look",
    "look",
    "before the driver",
    "before the adapter",
    "created",
];

#[test]
fn the_check_is_repeated_right_before_loading_and_creating() {
    let mut computer = Computer::new();
    computer.create().unwrap();
    assert_eq!(computer.log[..10], ALL);
    assert_eq!(computer.record(), Some(finished(PACKAGE)));

    let mut computer = Computer::new();
    computer.warning = None;
    computer.create().unwrap();
    assert_eq!(
        computer.log[..5],
        ["look", "verify", "look", "load", "look"]
    );
}

#[test]
fn a_crash_while_loading_cannot_excuse_a_foreign_package() {
    let mut computer = Computer::new();
    assert!(computer.crash_at(5));
    assert_eq!(computer.record(), None);
    computer.found.driver_packages.push(package(FOREIGN, NOW));
    assert_eq!(
        computer.create().unwrap_err().kind(),
        ErrorKind::AlreadyExists
    );
}

#[test]
fn nothing_runs_after_a_refused_check() {
    // A foreign driver appears right before each check, including after the flush.
    for step in [1, 4, 6, 7] {
        let mut computer = Computer::new();
        computer.event = Some((step, Event::ForeignDriver));
        let error = computer.create().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        assert_eq!(computer.log, ALL[..step], "check at step {step} refuses");
        // It was not there because of us, whatever its time says.
        assert_eq!(computer.record(), None);
        computer.event = None;
        computer.create().unwrap_err();
    }
}

#[test]
fn a_failure_before_creation_restores_the_earlier_record() {
    for step in [5, 6, 7] {
        let mut computer = Computer::new();
        computer.create().unwrap();
        computer.found.interfaces.clear();
        computer.clock += 1000;
        computer.event = Some((step, Event::Fail));
        computer.create().unwrap_err();
        assert_eq!(computer.record(), Some(finished(PACKAGE)));
    }
}

#[test]
fn after_a_crash_at_any_step_the_next_start_works() {
    for again in [false, true] {
        for step in 1..=11 {
            let mut computer = Computer::new();
            if again {
                computer.create().unwrap();
                computer.found.interfaces.clear();
                computer.clock += 1000;
            }
            assert!(computer.crash_at(step), "step {step}");
            computer.clock += 1000;
            computer.create().unwrap();
            assert_eq!(computer.record(), Some(finished(PACKAGE)));
        }
    }
}

#[test]
fn crashes_in_a_row_do_not_lose_the_driver() {
    let mut computer = Computer::new();
    for step in [8, 7, 4, 5, 9, 10] {
        assert!(computer.crash_at(step));
        computer.clock += 1000;
    }
    computer.create().unwrap();
    assert_eq!(computer.record(), Some(finished(PACKAGE)));
}

#[test]
fn a_foreign_driver_installed_after_our_crash_is_not_taken_over() {
    // The crash came before Wintun installed anything.
    let mut computer = Computer::new();
    assert!(computer.crash_at(8));
    computer.clock += 1000;
    computer.found.driver_packages = vec![package(PACKAGE, computer.clock)];
    let error = computer.create().unwrap_err();
    assert!(error.to_string().contains("another program"));
    assert_eq!(computer.log, ["look"]);
}

#[test]
fn a_failed_creation_keeps_its_intent() {
    let mut computer = Computer::new();
    computer.event = Some((9, Event::Fail));
    computer.create().unwrap_err();
    assert_eq!(computer.record(), Some(started(NOW)));
    computer.event = None;
    computer.clock += 1000;
    computer.create().unwrap();
}

#[test]
fn a_damaged_record_stops_everything() {
    let mut computer = Computer::new();
    computer.create().unwrap();
    computer.found = Surroundings::default();
    let file = computer.folder.path().join("adapter.record");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace(PACKAGE, FOREIGN)).unwrap();
    let error = computer.create().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    assert!(computer.log.is_empty());
}

#[test]
fn the_record_does_not_disturb_the_network_journal() {
    use crate::apply::{FakeSystem, Session};
    let mut computer = Computer::new();
    computer.create().unwrap();
    Session::open(FakeSystem::default(), &computer.folder.0).unwrap();
    assert!(computer.record().is_some());
}

#[test]
fn an_adapter_guid_is_required() {
    let mut computer = Computer::new();
    let folder = computer.folder.0.clone();
    let error = create_adapter(&mut computer, 0, &folder).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    assert!(computer.log.is_empty());
}
