//! Phones that come and go while MultiLink is connected.
use super::*;
use crate::plan::Path;

const SERVER: Ipv4Addr = Ipv4Addr::new(203, 0, 113, 1);

fn route(interface: Interface, gateway: Ipv4Addr) -> Key {
    Key::Route(interface, SERVER, 32, gateway)
}

fn connected(dir: &Temp) -> (Session<Network<Simulated>>, Snapshot) {
    let (initial, plan) = fixture();
    let mut s = open(Simulated::new(&initial), dir).unwrap();
    s.apply(&plan).unwrap();
    let values = os(&s).values();
    (s, values)
}

/// The number of routes that were added.
fn follow(s: &mut Session<Network<Simulated>>, paths: &[Path]) -> usize {
    let results = s.follow_paths(SERVER, paths);
    assert_eq!(results.len(), paths.len());
    results.into_iter().filter(|added| added.unwrap()).count()
}

fn replug(s: &mut Session<Network<Simulated>>, interface: Interface) {
    let system = os_mut(s);
    system.adapter_disappears(interface);
    system.gone.clear();
    system.uptime += 3600;
}

#[test]
fn a_phone_gets_its_route_back_after_a_failed_server_change() {
    let (initial, plan) = fixture();
    for remembers in [false, true] {
        for crash in [false, true] {
            let dir = Temp::new();
            let (mut s, before) = connected(&dir);
            let delta = other_server(&before, &plan);
            // Removing the old routes comes after adding both new ones.
            let system = os_mut(&mut s);
            system.uptime += 3600;
            system.remembers_gone = remembers;
            system.disappears_at = Some((20, system.actions + 3));
            s.apply(&delta).unwrap_err();
            assert!(!os(&s).values().contains_key(&plan.steps()[2].key));

            // Nothing can be added while the phone is away.
            let paths = config().paths;
            assert_eq!(follow(&mut s, &paths[1..]), 0);

            let system = os_mut(&mut s);
            system.gone.clear();
            system.uptime += 3600;
            assert_eq!(follow(&mut s, &paths), 1);
            assert_eq!(os(&s).values(), before);
            assert_eq!(s.pending(), plan.steps().len());
            assert_eq!(follow(&mut s, &paths), 0);

            os_mut(&mut s).uptime += 3600;
            let expected = if crash {
                let after = os(&s).clone().process_ends();
                drop(s);
                s = open(after, &dir).unwrap();
                without_adapter(initial.clone())
            } else {
                s.cleanup().unwrap();
                initial.clone()
            };
            assert_eq!(os(&s).values(), expected);
            assert_eq!(s.pending(), 0);
        }
    }
}

#[test]
fn a_phone_can_come_back_many_times() {
    let dir = Temp::new();
    let (mut s, before) = connected(&dir);
    let intents = s.pending();
    for _ in 0..5 {
        for interface in [20, 40] {
            replug(&mut s, interface);
            assert_eq!(follow(&mut s, &config().paths), 1);
            assert_eq!(os(&s).values(), before);
            assert_eq!(s.pending(), intents);
        }
    }
    let files = std::fs::read_dir(dir.path()).unwrap().count();
    assert_eq!(files, intents);
    s.cleanup().unwrap();
    assert_eq!(os(&s).values(), fixture().0);
}

#[test]
fn a_new_gateway_replaces_only_our_own_old_route() {
    let new = Ipv4Addr::new(192, 0, 2, 77);
    let mut paths = config().paths;
    let old = route(20, paths[0].gateway);
    paths[0].gateway = new;
    for user_made in [false, true] {
        let dir = Temp::new();
        let (mut s, mut expected) = connected(&dir);
        let system = os_mut(&mut s);
        system.uptime += 3600;
        if user_made {
            system.user_adds(old, Value::Metric(1));
        }
        assert_eq!(follow(&mut s, &paths), 1);
        if !user_made {
            expected.remove(&old);
        }
        expected.insert(route(20, new), Value::Metric(1));
        assert_eq!(os(&s).values(), expected);

        s.cleanup().unwrap();
        let mut left = fixture().0;
        if user_made {
            left.insert(old, Value::Metric(1));
        }
        assert_eq!(os(&s).values(), left);
    }
}

#[test]
fn a_route_of_the_user_is_left_alone() {
    let key = route(20, config().paths[0].gateway);
    for metric in [1, 7] {
        let dir = Temp::new();
        let (mut s, _) = connected(&dir);
        replug(&mut s, 20);
        os_mut(&mut s).user_adds(key, Value::Metric(metric));
        let expected = os(&s).values();
        assert_eq!(follow(&mut s, &config().paths), 0);
        assert_eq!(os(&s).values(), expected);
        s.cleanup().unwrap();
        assert_eq!(os(&s).values()[&key], Value::Metric(metric));
    }
}

#[test]
fn a_phone_that_was_missing_from_the_start_gets_a_route() {
    let (initial, _) = fixture();
    let dir = Temp::new();
    let mut cfg = config();
    let late = cfg.paths.pop().unwrap();
    let mut s = open(Simulated::new(&initial), &dir).unwrap();
    s.apply(&Plan::connect(&cfg, &initial).unwrap()).unwrap();
    assert_eq!(follow(&mut s, &config().paths), 1);
    let key = route(late.interface, late.gateway);
    assert_eq!(os(&s).values()[&key], Value::Metric(1));
    s.cleanup().unwrap();
    assert_eq!(os(&s).values(), initial);
}

#[test]
fn one_failure_does_not_keep_the_others_from_their_route() {
    for without_effect in [false, true] {
        let dir = Temp::new();
        let (mut s, before) = connected(&dir);
        replug(&mut s, 20);
        replug(&mut s, 40);
        let system = os_mut(&mut s);
        system.fails_at = Some(system.actions + 1);
        system.without_effect = without_effect;
        let results = s.follow_paths(SERVER, &config().paths);
        assert_eq!(results, [Err(Failure::Apply(0)), Ok(true)]);
        // The next check tries again.
        assert_eq!(follow(&mut s, &config().paths), 1);
        assert_eq!(os(&s).values(), before);
        s.cleanup().unwrap();
        assert_eq!(os(&s).values(), fixture().0);
    }
}

#[test]
fn a_phone_that_leaves_again_at_once_stops_nothing() {
    for remembers in [false, true] {
        let dir = Temp::new();
        let (mut s, before) = connected(&dir);
        replug(&mut s, 20);
        let system = os_mut(&mut s);
        system.remembers_gone = remembers;
        system.disappears_at = Some((20, system.actions + 1));
        let results = s.follow_paths(SERVER, &config().paths);
        assert_eq!(results, [Err(Failure::Apply(0)), Ok(false)]);
        os_mut(&mut s).gone.clear();
        assert_eq!(follow(&mut s, &config().paths), 1);
        assert_eq!(os(&s).values(), before);
        s.cleanup().unwrap();
        assert_eq!(os(&s).values(), fixture().0);
    }
}

#[test]
fn an_old_route_that_cannot_be_removed_stays_in_the_journal() {
    let dir = Temp::new();
    let (mut s, _) = connected(&dir);
    let mut paths = config().paths;
    paths[0].gateway = [192, 0, 2, 77].into();
    let system = os_mut(&mut s);
    system.fails_at = Some(system.actions + 1);
    system.without_effect = true;
    let intents = s.pending();
    let results = s.follow_paths(SERVER, &paths);
    assert_eq!(results, [Err(Failure::Rollback), Ok(false)]);
    assert_eq!(s.pending(), intents);
    assert_eq!(follow(&mut s, &paths), 1);
    s.cleanup().unwrap();
    assert_eq!(os(&s).values(), fixture().0);
}

#[test]
fn nothing_is_added_before_leftovers_are_gone() {
    let dir = Temp::new();
    let (mut s, _) = connected(&dir);
    let system = os_mut(&mut s);
    system.fails_at = Some(system.actions + 1);
    s.cleanup().unwrap_err();
    let results = s.follow_paths(SERVER, &config().paths);
    assert_eq!(results, [Err(Failure::RecoveryRequired); 2]);
}

/// Never a route to anything but the server, and never on our own adapter.
#[test]
fn a_path_through_the_tunnel_is_refused() {
    let dir = Temp::new();
    let (mut s, before) = connected(&dir);
    let own = Path {
        interface: 101,
        gateway: Ipv4Addr::UNSPECIFIED,
    };
    assert_eq!(s.follow_paths(SERVER, &[own]), [Err(Failure::Apply(0))]);
    assert_eq!(os(&s).values(), before);
    s.cleanup().unwrap();
}
