use super::*;
use crate::plan::{tests::config, *};

pub(crate) fn fixture() -> (Snapshot, Plan) {
    let c = config();
    let mut snapshot = Snapshot::new();
    snapshot.insert(Key::Dns(c.adapter), Value::Automatic);
    snapshot.insert(Key::Mtu(c.adapter), Value::Mtu(1500));
    let plan = Plan::connect(&c, &snapshot).unwrap();
    (snapshot, plan)
}

#[test]
fn fail_each_change_before_and_after_write() {
    let (initial, plan) = fixture();
    for i in 0..plan.steps().len() {
        for fault in [Fault::Before(i), Fault::After(i)] {
            let mut system = FakeSystem::new(initial.clone());
            system.failures.push(fault);
            let mut session = Session::new(system);
            assert_eq!(session.apply(&plan), Err(Failure::Apply(i)));
            assert_eq!(session.system().snapshot(), &initial);
            assert_eq!(session.pending(), 0);
            let reversed: Vec<_> = session
                .system()
                .writes
                .iter()
                .rev()
                .take(session.system().writes.len() / 2)
                .map(|step| step.undo())
                .collect();
            assert_eq!(reversed, plan.steps()[..reversed.len()]);
        }
    }
}

#[test]
fn rollback_failure_keeps_pending_change_and_continues() {
    let (initial, plan) = fixture();
    let mut system = FakeSystem::new(initial.clone());
    system.failures = vec![Fault::Before(7), Fault::Undo(2)];
    let mut session = Session::new(system);
    assert_eq!(session.apply(&plan), Err(Failure::Rollback));
    assert_eq!(session.pending(), 1);
    assert_eq!(session.system().snapshot().len(), initial.len() + 1);
    session.cleanup().unwrap();
    session.cleanup().unwrap();
    assert_eq!(session.system().snapshot(), &initial);
}

#[test]
fn server_change_then_failed_update_retains_active_session() {
    let (initial, plan) = fixture();
    let mut session = Session::new(FakeSystem::new(initial.clone()));
    session.apply(&plan).unwrap();
    let connected = session.system().snapshot().clone();
    let mut cfg = config();
    cfg.server = [203, 0, 113, 9].into();
    let delta = Plan::replace_server(&cfg, &connected, &plan).unwrap();
    session.system.failures.push(Fault::After(2));
    assert!(session.apply(&delta).is_err());
    assert_eq!(session.system().snapshot(), &connected);
    session.apply(&delta).unwrap();
    session.cleanup().unwrap();
    assert_eq!(session.system().snapshot(), &initial);
}

#[test]
fn user_changes_and_recreated_routes_survive_cleanup() {
    let (initial, plan) = fixture();
    let mut session = Session::new(FakeSystem::new(initial));
    session.apply(&plan).unwrap();
    let route = &plan.steps()[2];
    let dns = Key::Dns(config().adapter);
    session.system.user_set(route.key, route.after.clone());
    session
        .system
        .user_set(dns, Some(Value::Servers(vec![[192, 0, 2, 99].into()])));
    session.cleanup().unwrap();
    session.cleanup().unwrap();
    assert_eq!(
        session.system().snapshot().get(&route.key),
        route.after.as_ref()
    );
    assert!(matches!(
        session.system().snapshot().get(&dns),
        Some(Value::Servers(_))
    ));
}

#[test]
fn stale_plans_do_not_overwrite_new_dns() {
    let (initial, plan) = fixture();
    let mut system = FakeSystem::new(initial);
    system.user_set(
        Key::Dns(config().adapter),
        Some(Value::Servers(vec![[192, 0, 2, 98].into()])),
    );
    let expected = system.snapshot().clone();
    let mut session = Session::new(system);
    assert!(session.apply(&plan).is_err());
    assert_eq!(session.system().snapshot(), &expected);
}

#[test]
fn failed_capture_undo_holds_dependencies_until_ordered_retry() {
    for failed in [6, 7] {
        let (initial, plan) = fixture();
        let mut s = Session::new(FakeSystem::new(initial.clone()));
        s.apply(&plan).unwrap();
        s.system.failures.push(Fault::Undo(failed));
        assert_eq!(s.cleanup(), Err(Failure::Rollback));
        let mut protected = s.system.snapshot().clone();
        for step in &plan.steps()[..6] {
            assert_eq!(
                protected.get(&step.key),
                step.after.as_ref(),
                "{:?}",
                step.key
            );
        }
        assert_eq!(s.pending(), 7);
        assert_eq!(
            protected.remove(&plan.steps()[failed].key),
            Some(Value::Metric(1))
        );
        assert!(!protected.contains_key(&plan.steps()[13 - failed].key));
        let start = s.system.writes.len();
        s.cleanup().unwrap();
        let mut expected = vec![plan.steps()[failed].undo()];
        expected.extend(plan.steps()[..6].iter().rev().map(Change::undo));
        assert_eq!(s.system.writes[start..], expected);
        assert_eq!(s.system.snapshot(), &initial);
    }
}

#[test]
fn endpoint_updates_stay_bypassed_during_capture_failure() {
    let (initial, plan) = fixture();
    let mut s = Session::new(FakeSystem::new(initial.clone()));
    s.apply(&plan).unwrap();
    let mut cfg = config();
    cfg.server = [203, 0, 113, 77].into();
    let delta = Plan::replace_server(&cfg, s.system.snapshot(), &plan).unwrap();
    s.apply(&delta).unwrap();
    s.system.failures.push(Fault::Undo(6));
    assert_eq!(s.cleanup(), Err(Failure::Rollback));
    for change in delta.steps() {
        assert_eq!(s.system.state.get(&change.key), change.after.as_ref());
    }
    s.cleanup().unwrap();
    assert_eq!(s.system.snapshot(), &initial);
}

#[test]
fn identical_user_capture_is_never_removed_or_left_without_dependencies() {
    let (initial, plan) = fixture();
    let mut s = Session::new(FakeSystem::new(initial.clone()));
    s.apply(&plan).unwrap();
    let route = &plan.steps()[7];
    s.system.user_set(route.key, route.after.clone());
    assert_eq!(s.cleanup(), Err(Failure::Rollback));
    assert_eq!(s.system.state.get(&route.key), route.after.as_ref());
    assert_eq!(s.pending(), 7);
    assert_eq!(s.cleanup(), Err(Failure::Rollback));
    s.system.user_set(route.key, None);
    s.cleanup().unwrap();
    assert_eq!(s.system.snapshot(), &initial);
}

/// A system that reports success or failure without changing anything.
struct Stubborn(FakeSystem, std::io::Result<()>);

impl System for Stubborn {
    fn read(&self, key: Key) -> std::io::Result<Option<Value>> {
        self.0.read(key)
    }
    fn write(&mut self, _: &Change, _: Option<u64>) -> std::io::Result<()> {
        match &self.1 {
            Ok(()) => Ok(()),
            Err(e) => Err(e.kind().into()),
        }
    }
    fn origin(&self, key: Key) -> std::io::Result<Origin> {
        self.0.origin(key)
    }
    fn check(&self, entries: &[Entry]) -> Result<(), Failure> {
        self.0.check(entries)
    }
    fn owner(&self, key: Key, entries: &[Entry]) -> Result<Option<u64>, Failure> {
        self.0.owner(key, entries)
    }
    fn next_owner(&mut self, entries: &[Entry]) -> Option<u64> {
        self.0.next_owner(entries)
    }
}

#[test]
fn a_write_that_fails_or_changes_nothing_is_rolled_back() {
    let (initial, plan) = fixture();
    for result in [Ok(()), Err(std::io::ErrorKind::PermissionDenied.into())] {
        let mut s = Session::new(Stubborn(FakeSystem::new(initial.clone()), result));
        assert_eq!(s.apply(&plan), Err(Failure::Apply(0)));
        assert_eq!(s.pending(), 0);
    }
}

#[test]
fn an_undo_that_fails_or_changes_nothing_keeps_its_intent() {
    let (initial, connect) = fixture();
    let mtu = Plan::change_mtu(config().adapter, &initial, 1300).unwrap();
    let denied = || Err(std::io::ErrorKind::PermissionDenied.into());
    for (plan, result) in [
        (&connect, Ok(())),
        (&connect, denied()),
        (&mtu, Ok(())),
        (&mtu, denied()),
    ] {
        let mut s = Session::new(FakeSystem::new(initial.clone()));
        s.apply(plan).unwrap();
        let mut s = Session {
            system: Stubborn(s.system, result),
            entries: s.entries,
            needs_recovery: false,
            journal: None,
        };
        assert_eq!(s.cleanup(), Err(Failure::Rollback));
        assert_eq!(s.pending(), plan.steps().len());
        assert_eq!(s.apply(plan), Err(Failure::RecoveryRequired));
    }
}
