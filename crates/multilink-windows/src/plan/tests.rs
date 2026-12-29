use super::*;
use std::net::Ipv4Addr as Ip;

pub(super) fn config() -> Config {
    Config {
        adapter: 101,
        client: Ip::new(192, 0, 2, 13),
        prefix: 24,
        mtu: 1400,
        server: Ip::new(203, 0, 113, 1),
        paths: vec![
            Path {
                interface: 20,
                gateway: Ip::new(198, 51, 100, 1),
            },
            Path {
                interface: 40,
                gateway: Ip::new(198, 51, 100, 1),
            },
        ],
        dns: DnsPolicy::Tunnel(Ip::new(192, 0, 2, 1)),
        ipv6_consent: true,
    }
}

#[test]
fn bypass_before_capture_with_exact_reverse_changes() {
    let cfg = config();
    let mut initial = Snapshot::new();
    initial.insert(Key::Dns(cfg.adapter), Value::Automatic);
    initial.insert(Key::Mtu(cfg.adapter), Value::Mtu(1500));
    let plan = Plan::connect(&cfg, &initial).unwrap();
    let steps = plan.steps();
    assert_eq!(steps.len(), 8);
    assert_eq!(steps[0].key, Key::Address(cfg.adapter, cfg.client));
    assert_eq!(steps[1].before, Some(Value::Mtu(1500)));
    for (step, path) in steps[2..4].iter().zip(&cfg.paths) {
        assert_eq!(
            step.key,
            Key::Route(path.interface, cfg.server, 32, path.gateway)
        );
    }
    assert_eq!(steps[4].key, Key::BlockIpv6(cfg.adapter));
    assert_eq!(steps[5].before, Some(Value::Automatic));
    for (step, first) in steps[6..].iter().zip([0, 128]) {
        assert_eq!(
            step.key,
            Key::Route(cfg.adapter, Ip::new(first, 0, 0, 0), 1, Ip::UNSPECIFIED)
        );
    }
    for step in steps {
        assert_eq!(step.undo().undo(), *step);
        assert_eq!(step.undo().after, initial.get(&step.key).cloned());
    }
}

#[test]
fn preserve_matching_routes_and_refuse_conflicts() {
    let cfg = config();
    let mut snapshot = Snapshot::new();
    let key = Key::Route(20, cfg.server, 32, cfg.paths[0].gateway);
    snapshot.insert(key, Value::Metric(1));
    assert!(
        Plan::connect(&cfg, &snapshot)
            .unwrap()
            .steps()
            .iter()
            .all(|s| s.key != key)
    );
    snapshot.insert(key, Value::Metric(7));
    assert!(Plan::connect(&cfg, &snapshot).is_err());
}

#[test]
fn consent_paths_address_and_mtu_are_required() {
    let mut cfg = config();
    cfg.ipv6_consent = false;
    assert!(Plan::connect(&cfg, &Snapshot::new()).is_err());
    cfg = config();
    cfg.mtu = 575;
    assert!(Plan::connect(&cfg, &Snapshot::new()).is_err());
    cfg = config();
    cfg.paths[0].interface = cfg.adapter;
    assert!(Plan::connect(&cfg, &Snapshot::new()).is_err());
    cfg = config();
    cfg.client = Ip::UNSPECIFIED;
    assert!(Plan::connect(&cfg, &Snapshot::new()).is_err());
    cfg = config();
    cfg.paths.clear();
    assert!(Plan::connect(&cfg, &Snapshot::new()).is_err());
}

#[test]
fn new_server_gets_bypasses_before_old_routes_retire() {
    let mut cfg = config();
    cfg.dns = DnsPolicy::System;
    let old = Plan::connect(&cfg, &Snapshot::new()).unwrap();
    assert!(old.steps().iter().all(|s| !matches!(s.key, Key::Dns(_))));
    let snapshot = old
        .steps()
        .iter()
        .map(|s| (s.key, s.after.clone().unwrap()))
        .collect();
    cfg.server = Ip::new(203, 0, 113, 2);
    let update = Plan::replace_server(&cfg, &snapshot, &old).unwrap();
    assert_eq!(update.steps().len(), 4);
    assert!(update.steps()[..2].iter().all(|s| s.before.is_none()));
    assert!(update.steps()[2..].iter().all(|s| s.after.is_none()));
}
