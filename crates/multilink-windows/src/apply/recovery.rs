use super::*;
use crate::{apply::tests::fixture, folder::tests::Temp, plan::Snapshot};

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
                os.write(&intent.change, Some(intent.owner)).unwrap();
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
    let entry = dir.path().join("00000000000000000001.json");
    std::fs::write(&entry, b"invalid").unwrap();
    let failure = s.apply(&plan).unwrap_err();
    assert!(matches!(
        failure,
        Failure::Journal {
            operation: "publish intent",
            os_code: Some(_)
        }
    ));
    assert!(!format!("{failure:?}").contains(&dir.path().display().to_string()));
    assert_eq!(s.system.snapshot(), &initial);
    assert!(s.system.writes.is_empty());
    assert!(matches!(
        Session::open(s.system, &dir.0),
        Err(Failure::Journal {
            operation: "decode",
            os_code: None
        })
    ));
    assert_eq!(std::fs::read(&entry).unwrap(), b"invalid");
}

#[test]
fn a_refusal_can_always_replace_its_intent() {
    // Windows refused about 1 in 100 when intents were published through a
    // hard link. One attempt proves nothing.
    let (_, plan) = fixture();
    let dir = Temp::new();
    let (journal, _) = Journal::load(&dir.0).unwrap();
    let refused: Vec<_> = (1..=600)
        .filter_map(|owner| {
            let mut entry = Entry {
                foreign: false,
                change: plan.steps()[0].clone(),
                prior_owner: None,
                owner,
                origin: Origin::default(),
            };
            journal.save(&entry).unwrap();
            entry.foreign = true;
            journal.reject(&entry).err()
        })
        .collect();
    assert_eq!(refused, []);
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
fn recovery_cannot_promote_a_value_only_snapshot_to_owned_state() {
    let (initial, plan) = fixture();
    let backup = Temp::new();
    let target = Temp::new();
    let mut s = Session::open(FakeSystem::new(initial), &backup.0).unwrap();
    s.apply(&plan).unwrap();
    let values_only = FakeSystem::new(s.system.snapshot().clone());
    assert!(matches!(
        Session::repair_from_backup(values_only, &backup.0, &target.0),
        Err(Failure::MissingIntent)
    ));
    assert_eq!(std::fs::read_dir(target.path()).unwrap().count(), 0);
}

#[test]
fn operator_recovery_uses_checked_backup_and_preserves_original_evidence() {
    let (initial, plan) = fixture();
    let dir = Temp::new();
    let copy = Temp::new();
    let target = Temp::new();
    let mut s = Session::open(FakeSystem::new(initial.clone()), &dir.0).unwrap();
    s.apply(&plan).unwrap();
    for item in std::fs::read_dir(dir.path()).unwrap() {
        let file = item.unwrap();
        std::fs::copy(file.path(), copy.path().join(file.file_name())).unwrap();
    }
    let corrupt = dir.path().join("00000000000000000007.json");
    std::fs::write(&corrupt, b"torn record").unwrap();
    let dns = Key::Dns(101);
    s.system
        .user_set(dns, Some(Value::Servers(vec![[192, 0, 2, 96].into()])));
    assert!(Session::open(s.system.clone(), &dir.0).is_err());
    assert!(Session::repair_from_backup(s.system.clone(), &dir.0, &target.0).is_err());
    assert_eq!(std::fs::read_dir(target.path()).unwrap().count(), 0);
    let mut expected = initial;
    expected.insert(dns, s.system.state[&dns].clone());
    let recovered = Session::repair_from_backup(s.system, &copy.0, &target.0).unwrap();
    assert_eq!(recovered.system.snapshot(), &expected);
    assert_eq!(std::fs::read(&corrupt).unwrap(), b"torn record");
    assert_eq!(
        std::fs::read_dir(copy.path()).unwrap().count(),
        plan.steps().len()
    );
    assert_eq!(std::fs::read_dir(target.path()).unwrap().count(), 0);
}

#[test]
fn unrelated_backup_or_nonempty_destination_is_rejected() {
    let (initial, plan) = fixture();
    let dir = Temp::new();
    let backup = Temp::new();
    let target = Temp::new();
    let mut live = Session::open(FakeSystem::new(initial.clone()), &dir.0).unwrap();
    live.apply(&plan).unwrap();
    let mut other = initial;
    other.insert(Key::Mtu(101), Value::Mtu(1600));
    let mut wrong = Session::open(FakeSystem::new(other.clone()), &backup.0).unwrap();
    wrong
        .apply(&Plan::connect(&crate::plan::tests::config(), &other).unwrap())
        .unwrap();
    assert!(Session::repair_from_backup(live.system.clone(), &backup.0, &target.0).is_err());
    assert_eq!(std::fs::read_dir(target.path()).unwrap().count(), 0);
    std::fs::write(target.path().join("unrelated"), b"keep").unwrap();
    assert!(Session::repair_from_backup(live.system, &dir.0, &target.0).is_err());
    assert_eq!(
        std::fs::read(target.path().join("unrelated")).unwrap(),
        b"keep"
    );
}

#[test]
fn absent_predecessor_of_owned_mtu_blocks_startup() {
    let (initial, plan) = fixture();
    let dir = Temp::new();
    let mut s = Session::open(FakeSystem::new(initial), &dir.0).unwrap();
    s.apply(&plan).unwrap();
    let delta = Plan::change_mtu(101, s.system.snapshot(), 1190).unwrap();
    s.apply(&delta).unwrap();
    std::fs::remove_file(dir.path().join("00000000000000000002.json")).unwrap();
    assert!(matches!(
        Session::open(s.system, &dir.0),
        Err(Failure::MissingIntent)
    ));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 8);
}

#[test]
fn missing_user_replaced_intent_does_not_establish_ownership() {
    let (initial, plan) = fixture();
    let dir = Temp::new();
    let mut s = Session::open(FakeSystem::new(initial), &dir.0).unwrap();
    s.apply(&plan).unwrap();
    let user = &plan.steps()[2];
    s.system.user_set(user.key, user.after.clone());
    std::fs::remove_file(dir.path().join("00000000000000000003.json")).unwrap();
    let recovered = Session::open(s.system, &dir.0).unwrap();
    assert_eq!(recovered.system.state.get(&user.key), user.after.as_ref());
}

#[test]
fn missing_intents_prevent_any_replay_even_for_an_empty_directory() {
    let (initial, plan) = fixture();
    let dir = Temp::new();
    let mut s = Session::open(FakeSystem::new(initial), &dir.0).unwrap();
    s.apply(&plan).unwrap();
    let os = s.system;
    for id in [7, 3, 6, 8, 2, 1, 4, 5] {
        std::fs::remove_file(dir.path().join(format!("{id:020}.json"))).unwrap();
        let before = std::fs::read_dir(dir.path()).unwrap().count();
        assert!(Session::open(os.clone(), &dir.0).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), before);
    }
}

#[test]
fn capture_failure_keeps_durable_dependencies_for_retry() {
    let (initial, plan) = fixture();
    let dir = Temp::new();
    let mut s = Session::open(FakeSystem::new(initial.clone()), &dir.0).unwrap();
    s.apply(&plan).unwrap();
    s.system.failures.push(Fault::Undo(7));
    assert_eq!(s.cleanup(), Err(Failure::Rollback));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 7);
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

#[test]
fn no_other_process_can_use_the_journal_of_a_running_one() {
    let dir = Temp::new();
    let _running = Session::open(FakeSystem::default(), &dir.0).unwrap();
    assert!(crate::PrivateFolder::open(dir.path()).is_err());
}

#[test]
fn an_intent_says_where_and_when_it_was_written() {
    let (initial, plan) = fixture();
    let dir = Temp::new();
    let mut system = FakeSystem::new(initial);
    system.origin = Origin {
        interface: u128::MAX,
        boot: Some(7),
        uptime: 99,
    };
    let mut s = Session::open(system, &dir.0).unwrap();
    s.apply(&plan).unwrap();
    let (_, entries) = Journal::load(&dir.0).unwrap();
    assert_eq!(entries.len(), plan.steps().len());
    assert!(entries.iter().all(|e| e.origin == s.system.origin));
}
