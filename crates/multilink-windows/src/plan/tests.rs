use super::*;
use std::net::Ipv4Addr as Ip;

pub(crate) fn config() -> Config {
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

#[test]
fn preview_prints_forward_and_inverse_in_execution_order() {
    let cfg = config();
    let mut initial = Snapshot::new();
    initial.insert(
        Key::Dns(cfg.adapter),
        Value::Servers(vec![Ip::new(198, 51, 100, 53)]),
    );
    let before = initial.clone();
    let plan = Plan::connect(&cfg, &initial).unwrap();
    let mut out = Vec::new();
    plan.dry_run(&mut out).unwrap();
    let rendered = String::from_utf8(out).unwrap();
    let lines = rendered.lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), 2 + plan.steps().len() * 2);
    assert!(lines[0].contains("DRY RUN"));
    assert!(lines[1].contains("192.0.2.13/24"));
    assert!(lines[2].contains("1400"));
    assert!(lines[3].contains("203.0.113.1/32"));
    assert!(lines[4].contains("interface 40"));
    assert!(lines[5].contains("IPv6"));
    assert!(lines[6].contains("192.0.2.1"));
    assert!(lines[7].contains("0.0.0.0/1"));
    assert!(lines[8].contains("128.0.0.0/1"));
    assert!(lines[9].contains("UNDO"));
    assert!(lines[10].contains("128.0.0.0/1"));
    assert!(lines[12].contains("198.51.100.53"));
    assert!(lines.last().unwrap().contains("remove"));
    assert_eq!(before, initial);
    assert!(
        plan.dry_run(std::io::Cursor::new(&mut [0u8; 1][..]))
            .is_err()
    );
}

#[test]
fn competing_half_defaults_conflict_regardless_of_interface_or_metric() {
    let cfg = config();
    for first in [0, 128] {
        for (id, gw) in [
            (999, Ip::UNSPECIFIED),
            (cfg.adapter, Ip::new(192, 0, 2, 77)),
        ] {
            let mut snapshot = Snapshot::new();
            let foreign = Key::Route(id, Ip::new(first, 0, 0, 0), 1, gw);
            snapshot.insert(foreign, Value::Metric(9999));
            assert_eq!(
                Plan::connect(&cfg, &snapshot).unwrap_err(),
                PlanError::CompetingCapture(foreign)
            );
        }
    }
    let mut snapshot = Snapshot::new();
    snapshot.insert(
        Key::Route(999, Ip::UNSPECIFIED, 0, Ip::UNSPECIFIED),
        Value::Metric(1),
    );
    snapshot.insert(
        Key::Route(999, cfg.server, 32, Ip::UNSPECIFIED),
        Value::Metric(1),
    );
    assert!(Plan::connect(&cfg, &snapshot).is_ok());
}
