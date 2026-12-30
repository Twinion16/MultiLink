use super::*;
use crate::{
    apply::{Entry, Failure, Session, System, journal::Journal, network::Network},
    folder::tests::Temp,
    plan::Change,
};

const ADAPTER: u128 = 0x4d4c_0000_0000_0000_0000_0000_0000_0001;

fn with(adapter: u128, boot: Option<u32>) -> Network<Windows> {
    Network::new(Windows { boot }, adapter)
}

fn system() -> Network<Windows> {
    with(ADAPTER, Some(1))
}

/// Every Windows has this route on its software loopback interface.
fn loopback() -> (Key, Found) {
    routes()
        .unwrap()
        .into_iter()
        .find(|(key, _)| matches!(key, Key::Route(_, ip, 8, _) if ip.is_loopback()))
        .unwrap()
}

/// An intent that claims to have made this route.
fn claim(key: Key, value: Value, made: u64) -> Entry {
    Entry {
        foreign: false,
        change: Change {
            key,
            before: None,
            after: Some(value),
        },
        prior_owner: None,
        owner: 1,
        origin: Origin {
            uptime: made,
            ..system().origin(key).unwrap()
        },
    }
}

#[test]
fn the_snapshot_describes_this_computer() {
    let all = Windows::new().snapshot().unwrap();
    let count = |kind: fn(&Key) -> bool| all.keys().filter(|key| kind(key)).count();
    println!(
        "{} addresses, {} routes, {} packet sizes, {} DNS settings",
        count(|k| matches!(k, Key::Address(..))),
        count(|k| matches!(k, Key::Route(..))),
        count(|k| matches!(k, Key::Mtu(_))),
        count(|k| matches!(k, Key::Dns(_))),
    );
    let loopback = all
        .iter()
        .find(|(key, _)| matches!(key, Key::Address(_, Ipv4Addr::LOCALHOST)));
    assert_eq!(loopback.unwrap().1, &Value::Prefix(8));
    // The interface that leads to the internet, without sending anything.
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    if socket.connect("192.0.2.1:9").is_ok() {
        let own = socket.local_addr().unwrap().ip();
        let interface = all
            .keys()
            .find_map(|key| match key {
                Key::Address(interface, ip) if *ip == own => Some(*interface),
                _ => None,
            })
            .unwrap();
        assert!(matches!(all[&Key::Mtu(interface)], Value::Mtu(576..)));
        assert!(all.contains_key(&Key::Dns(interface)));
        assert!(
            all.keys()
                .any(|key| matches!(key, Key::Route(i, ..) if *i == interface))
        );
    }
}

#[test]
fn single_values_match_the_snapshot() {
    let system = system();
    let all = system.os().snapshot().unwrap();
    for (key, value) in &all {
        // Routes and addresses can come and go while this runs.
        if let Some(now) = system.read(*key).unwrap() {
            assert_eq!(std::mem::discriminant(&now), std::mem::discriminant(value));
        }
    }
    let (key, found) = loopback();
    assert_eq!(system.read(key).unwrap(), Some(found.value));
    let Key::Route(interface, ..) = key else {
        unreachable!()
    };
    for absent in [
        Key::Route(
            interface,
            [203, 0, 113, 77].into(),
            32,
            [192, 0, 2, 1].into(),
        ),
        Key::Address(interface, [203, 0, 113, 77].into()),
        Key::Mtu(u64::MAX),
        Key::Dns(u64::MAX),
        Key::Dns(53 << 48 | 0xFFFFF0 << 24),
        Key::BlockIpv6(interface),
    ] {
        assert_eq!(system.read(absent).unwrap(), None);
    }
}

#[test]
fn only_an_unknown_or_unplugged_adapter_is_missing() {
    let windows = Windows::new();
    for (interface, _) in packet_sizes().unwrap() {
        assert!(windows.present(interface).unwrap());
    }
    // An Ethernet adapter with a number that nobody uses.
    assert!(!windows.present(6 << 48 | 0xFFFFF0 << 24).unwrap());
    // This names no adapter at all, so Windows cannot answer.
    windows.present(0).unwrap_err();

    // Windows lists adapters that were unplugged. Disconnected ones are there.
    let mut table = null_mut();
    // SAFETY: Windows allocates the table; its rows are copied before it is
    // freed once.
    let rows: Vec<MIB_IF_ROW2> = unsafe {
        status(GetIfTable2(&mut table)).unwrap();
        let first = (&raw const (*table).Table).cast();
        let rows = std::slice::from_raw_parts(first, (*table).NumEntries as usize).to_vec();
        FreeMibTable(table.cast());
        rows
    };
    let mut unplugged = 0;
    for row in rows {
        let there = row.OperStatus != IfOperStatusNotPresent;
        unplugged += usize::from(!there);
        assert_eq!(windows.present(luid(row.InterfaceLuid)).unwrap(), there);
    }
    println!("{unplugged} unplugged adapters");
}

#[test]
fn a_missing_adapter_that_is_in_use_is_unclear() {
    assert!(presence(true, true).unwrap());
    // Without IPv4, but plugged in.
    assert!(presence(true, false).unwrap());
    assert!(!presence(false, false).unwrap());
    presence(false, true).unwrap_err();
}

#[test]
fn writing_is_not_possible() {
    let (key, found) = loopback();
    let change = Change {
        key,
        before: Some(found.value.clone()),
        after: None,
    };
    // Refused twice: this is no change of ours, and tests cannot write at all.
    let error = system().write(&change, Some(1)).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    let error = Windows::new().act(&Action::Unblock).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    assert_eq!(system().read(key).unwrap(), Some(found.value));
}

#[test]
fn only_a_route_made_right_after_the_intent_is_ours() {
    let (key, found) = loopback();
    let system = system();
    let made = system.origin(key).unwrap().uptime - found.age.unwrap();
    let owner = |entry: Entry| system.owner(key, &[entry]);
    assert_eq!(
        owner(claim(key, found.value.clone(), made)),
        Ok(Some(1)),
        "{made}"
    );
    // The same route, but made long after such an intent.
    let later = made.saturating_sub(3600);
    if later + 60 < made {
        assert_eq!(owner(claim(key, found.value.clone(), later)), Ok(None));
    }
    // An intent that is newer than the route.
    assert_eq!(
        owner(claim(key, found.value.clone(), made + 60)),
        Ok(None),
        "{made}"
    );
    assert_eq!(system.owner(key, &[]), Ok(None));
}

#[test]
fn settings_without_an_age_are_ours_only_on_our_adapter() {
    let own = addresses()
        .unwrap()
        .into_iter()
        .find(|(key, _)| matches!(key, Key::Address(_, Ipv4Addr::LOCALHOST)))
        .unwrap();
    let now = system().origin(own.0).unwrap();
    let entry = claim(own.0, own.1, now.uptime);
    let entries = [entry];
    assert_eq!(system().owner(own.0, &entries), Ok(None));
    let ours = with(now.interface, Some(1));
    assert_eq!(ours.owner(own.0, &entries), Ok(Some(1)));
}

#[test]
fn a_restart_leaves_the_routes_of_others_alone() {
    let (key, found) = loopback();
    let made = system().origin(key).unwrap().uptime - found.age.unwrap();
    let dir = Temp::new();
    let journal = Journal::empty(&dir.0).unwrap();
    journal
        .save(&claim(key, found.value.clone(), made + 60))
        .unwrap();
    let session = Session::open(system(), &dir.0).unwrap();
    assert_eq!(session.pending(), 0);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    assert_eq!(system().read(key).unwrap(), Some(found.value));
}

#[test]
fn a_restart_keeps_what_it_cannot_undo_or_decide() {
    let (key, found) = loopback();
    let made = system().origin(key).unwrap().uptime - found.age.unwrap();
    let dir = Temp::new();
    let journal = Journal::empty(&dir.0).unwrap();
    journal.save(&claim(key, found.value, made)).unwrap();
    // Ours, but this version cannot remove it.
    assert_eq!(
        Session::open(system(), &dir.0).err(),
        Some(Failure::Rollback)
    );
    let unsure = with(ADAPTER, None);
    assert_eq!(
        Session::open(unsure, &dir.0).err(),
        Some(Failure::RecoveryRequired)
    );
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

/// Windows removes our adapter when our process dies, and its settings go too.
#[test]
fn a_restart_forgets_the_settings_of_an_adapter_that_is_gone() {
    let gone = 53 << 48 | 0xFFFFF0 << 24;
    let dir = Temp::new();
    let journal = Journal::empty(&dir.0).unwrap();
    for (owner, key, value) in [
        (
            1,
            Key::Address(gone, [192, 0, 2, 13].into()),
            Value::Prefix(24),
        ),
        (2, Key::Mtu(gone), Value::Mtu(1400)),
        (3, Key::BlockIpv6(gone), Value::BlockOutboundIpv6),
        (
            4,
            Key::Dns(gone),
            Value::Servers(vec![[192, 0, 2, 1].into()]),
        ),
        (
            5,
            Key::Route(gone, [0, 0, 0, 0].into(), 1, [0, 0, 0, 0].into()),
            Value::Metric(1),
        ),
    ] {
        let entry = Entry {
            foreign: false,
            change: Change {
                key,
                before: None,
                after: Some(value),
            },
            prior_owner: None,
            owner,
            origin: Origin {
                interface: ADAPTER,
                boot: Some(1),
                uptime: 1,
            },
        };
        journal.save(&entry).unwrap();
    }
    let session = Session::open(system(), &dir.0).unwrap();
    assert_eq!(session.pending(), 0);
}

#[test]
fn dns_server_lists_are_understood() {
    let two = Value::Servers(vec![[192, 0, 2, 1].into(), [192, 0, 2, 2].into()]);
    assert_eq!(servers("").unwrap(), Value::Automatic);
    assert_eq!(servers("192.0.2.1,192.0.2.2").unwrap(), two);
    assert_eq!(servers("192.0.2.1 192.0.2.2").unwrap(), two);
    servers("192.0.2.1,nonsense").unwrap_err();
}
