use super::*;
use std::cell::Cell;

const OURS: u128 = 0x0123_4567_89AB_CDEF_0123_4567_89AB_CDEF;
const OTHER: u128 = 7;
const PACKAGE: &str = "wintun.inf_amd64_0123456789abcdef";

fn refused(found: Surroundings, known_driver: Option<&str>) -> String {
    let error = found.check(OURS, known_driver).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    error.to_string()
}

fn devices(ids: &[&str]) -> Surroundings {
    Surroundings {
        wintun_devices: ids.iter().map(|id| id.to_string()).collect(),
        ..Default::default()
    }
}

#[test]
fn a_clean_computer_is_accepted() {
    Surroundings::default().check(OURS, None).unwrap();
}

#[test]
fn a_foreign_interface_with_our_name_is_never_renamed() {
    let found = Surroundings {
        name_owner: Some(OTHER),
        ..Default::default()
    };
    assert!(refused(found, None).contains("named MultiLink"));
}

#[test]
fn an_interface_with_our_guid_is_refused() {
    let found = Surroundings {
        interfaces: vec![OTHER, OURS],
        ..Default::default()
    };
    assert!(refused(found, None).contains("GUID"));
}

#[test]
fn wintun_devices_of_other_programs_are_refused() {
    for id in [
        r"SWD\WINTUN\{00000000-0000-0000-0000-000000000007}",
        r"ROOT\NET\0000",
        r"SWD\WINTUN\{01234567-89AB-CDEF-0123-456789ABCDEF}X",
    ] {
        assert!(refused(devices(&[id]), None).contains(id));
    }
}

#[test]
fn our_own_adapter_left_by_a_crash_is_accepted() {
    let id = r"SWD\Wintun\{01234567-89ab-cdef-0123-456789abcdef}";
    let mut found = devices(&[id]);
    found.name_owner = Some(OURS);
    found.check(OURS, None).unwrap();
    found.wintun_devices.push(r"ROOT\NET\0001".into());
    refused(found, None);
}

#[test]
fn only_the_driver_package_we_installed_is_accepted() {
    let found = |names: &[&str]| Surroundings {
        driver_packages: names.iter().map(|name| name.to_string()).collect(),
        ..Default::default()
    };
    found(&[PACKAGE]).check(OURS, Some(PACKAGE)).unwrap();
    found(&[]).check(OURS, Some(PACKAGE)).unwrap();
    assert!(refused(found(&[PACKAGE]), None).contains(PACKAGE));
    refused(found(&[PACKAGE]), Some("wintun.inf_amd64_other"));
    refused(found(&[PACKAGE, "wintun.inf_amd64_other"]), Some(PACKAGE));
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
