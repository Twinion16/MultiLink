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
