use super::*;
use crate::apply::tests::fixture;

struct Temp(std::path::PathBuf);
impl Temp {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "multilink-journal-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        for file in std::fs::read_dir(&self.0).unwrap() {
            std::fs::remove_file(file.unwrap().path()).unwrap();
        }
        std::fs::remove_dir(&self.0).unwrap();
    }
}

#[test]
fn crash_before_and_after_each_step_then_recover_twice() {
    let (initial, plan) = fixture();
    let dir = Temp::new();
    for index in 0..plan.steps().len() {
        for after in [false, true] {
            let mut s = Session::open(FakeSystem::new(initial.clone()), &dir.0).unwrap();
            for (i, step) in plan.steps()[..index].iter().enumerate() {
                s.apply_step(i, step).unwrap();
            }
            let intent = s.prepare(index, &plan.steps()[index]).unwrap();
            let mut os = s.system;
            if after {
                os.write(intent.change, Some(intent.owner));
            }
            let recovered = Session::open(os, &dir.0).unwrap();
            assert_eq!(recovered.system().snapshot(), &initial);
            assert_eq!(recovered.pending(), 0);
            let again = Session::open(recovered.system, &dir.0).unwrap();
            assert_eq!(again.system().snapshot(), &initial);
            assert_eq!(
                again.system().writes.len(),
                (index + usize::from(after)) * 2
            );
        }
    }
}

#[test]
fn replay_preserves_user_dns_and_identical_replacements() {
    let (initial, plan) = fixture();
    let dir = Temp::new();
    let mut s = Session::open(FakeSystem::new(initial), &dir.0).unwrap();
    s.apply(&plan).unwrap();
    let route = &plan.steps()[2];
    s.system.user_set(route.key, route.after.clone());
    let dns = Key::Dns(101);
    s.system
        .user_set(dns, Some(Value::Servers(vec![[192, 0, 2, 88].into()])));
    let mut expected = Snapshot::new();
    expected.insert(Key::Mtu(101), Value::Mtu(1500));
    expected.insert(route.key, route.after.clone().unwrap());
    expected.insert(dns, s.system.state[&dns].clone());
    let s = Session::open(s.system, &dir.0).unwrap();
    assert_eq!(s.system.snapshot(), &expected);
}

#[test]
fn failed_save_prevents_write_and_corrupt_input_prevents_replay() {
    let (initial, plan) = fixture();
    let dir = Temp::new();
    let mut s = Session::open(FakeSystem::new(initial.clone()), &dir.0).unwrap();
    let entry = dir.0.join("00000000000000000001.json");
    std::fs::write(&entry, b"invalid").unwrap();
    assert_eq!(s.apply(&plan), Err(Failure::Journal));
    assert_eq!(s.system.snapshot(), &initial);
    assert!(s.system.writes.is_empty());
    assert!(matches!(
        Session::open(s.system, &dir.0),
        Err(Failure::Journal)
    ));
    assert_eq!(std::fs::read(&entry).unwrap(), b"invalid");
}

#[test]
fn failed_recovery_is_retryable_across_restarts() {
    let (initial, plan) = fixture();
    let dir = Temp::new();
    let mut s = Session::open(FakeSystem::new(initial.clone()), &dir.0).unwrap();
    s.apply(&plan).unwrap();
    s.system.failures.push(Fault::Undo(3));
    assert_eq!(s.cleanup(), Err(Failure::Rollback));
    assert_eq!(s.apply(&plan), Err(Failure::RecoveryRequired));
    let recovered = Session::open(s.system, &dir.0).unwrap();
    assert_eq!(recovered.system.snapshot(), &initial);
}

#[test]
fn mtu_is_published_only_after_readback() {
    use crate::{FakeDevice, PacketDevice};
    let (initial, plan) = fixture();
    let dir = Temp::new();
    let mut s = Session::open(FakeSystem::new(initial.clone()), &dir.0).unwrap();
    s.apply(&plan).unwrap();
    let (mut device, _) = FakeDevice::new(1400).unwrap();
    s.change_mtu(&mut device, 101, 1200).unwrap();
    assert_eq!(device.mtu(), 1200);
    s.system.failures.push(Fault::After(0));
    assert!(s.change_mtu(&mut device, 101, 1100).is_err());
    assert_eq!(device.mtu(), 1200);
    assert_eq!(s.system.state[&Key::Mtu(101)], Value::Mtu(1200));
    s.system.failures = vec![Fault::After(0), Fault::Undo(s.pending())];
    assert_eq!(s.change_mtu(&mut device, 101, 1100), Err(Failure::Rollback));
    assert_eq!(
        device.read_packet().unwrap_err().kind(),
        std::io::ErrorKind::BrokenPipe
    );
    let recovered = Session::open(s.system, &dir.0).unwrap();
    assert_eq!(recovered.system.snapshot(), &initial);
}
