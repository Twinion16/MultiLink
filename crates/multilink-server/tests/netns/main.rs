//! The real server program in Linux network namespaces.
//!
//! Needs root, so it only runs when asked for:
//! `cargo test --release -p multilink-server --test netns -- --ignored`
//!
//! Three namespaces stand for the client, the server and "the internet".
//! Nothing outside them changes. All results are local: both links are
//! emulated on one machine and say nothing about real internet connections.
#![cfg(target_os = "linux")]

mod client;
#[path = "../../../multilink-engine/tests/common/device_rules.rs"]
mod device_rules;
mod lab;

use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{PoisonError, RwLock, RwLockReadGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use client::Client;
use multilink_engine::PacketDevice;
use multilink_server::config::Tunnel;
use multilink_server::linux::tun::Tun;

use lab::{INTERNET, Lab, LinkSpeed, SERVER_INNER, WAN_ADDRESS};

const MEGABYTE: usize = 1_000_000;

/// Tests may share the computer, except for the one that measures speed.
static COMPUTER: RwLock<()> = RwLock::new(());

fn shared() -> RwLockReadGuard<'static, ()> {
    COMPUTER.read().unwrap_or_else(PoisonError::into_inner)
}

fn fast() -> [LinkSpeed; 2] {
    [LinkSpeed::new(50, 10), LinkSpeed::new(50, 10)]
}

#[test]
#[ignore = "needs root"]
fn a_client_reaches_the_internet_through_nat() {
    let _turn = shared();
    let lab = Lab::new("nat", fast());
    let _server = lab.start_server();
    let receive_buffer = lab.server_receive_buffer();
    assert!(receive_buffer >= 4 << 20, "{receive_buffer} bytes");
    let client = Client::connect(&lab);
    let up = lab.transfer_up(3 * MEGABYTE, Duration::from_secs(20));
    let down = lab.transfer_down(3 * MEGABYTE, Duration::from_secs(20));
    println!("local: up {:.1} Mbps, down {:.1} Mbps", up.mbps, down.mbps);
    // The internet side never sees a tunnel address.
    assert_eq!(up.seen_from, WAN_ADDRESS);

    let status = lab.status();
    assert_eq!(status["sessions"][0]["client"], "test");
    assert_eq!(status["sessions"][0]["paths"].as_array().unwrap().len(), 2);
    let from_clients = status["traffic"]["from_clients_bytes"].as_u64().unwrap();
    assert!(from_clients > 3 * MEGABYTE as u64, "{from_clients}");
    let sent = client.view().sent;
    assert!(sent.iter().all(|&packets| packets > 100), "{sent:?}");
}

#[test]
#[ignore = "needs root"]
fn one_connection_is_faster_than_the_best_link() {
    let _alone = COMPUTER.write().unwrap_or_else(PoisonError::into_inner);
    let lab = Lab::new("bond", [LinkSpeed::new(50, 10), LinkSpeed::new(20, 20)]);
    let _server = lab.start_server();
    let _client = Client::connect(&lab);
    let limit = Duration::from_secs(40);
    // The server starts at 10 Mbps per link and learns the real speed.
    let first = lab.transfer_down(30 * MEGABYTE, limit);
    let down = lab.transfer_down(50 * MEGABYTE, limit);
    let up = lab.transfer_up(50 * MEGABYTE, limit);
    println!(
        "local, 50+20 Mbps links, one TCP connection: up {:.1} Mbps, down {:.1} Mbps, \
         first download {:.1} Mbps",
        up.mbps, down.mbps, first.mbps
    );
    // TCP payload in a full packet, of all bytes that the link carries for it.
    let best_link = 50.0 * 1_348.0 / 1_478.0;
    assert!(up.mbps > best_link && down.mbps > best_link);
}

#[test]
#[ignore = "needs root"]
fn a_dead_link_interrupts_a_transfer_only_briefly() {
    let _turn = shared();
    let lab = Lab::new("failover", fast());
    let _server = lab.start_server();
    let client = Client::connect(&lab);
    let session = client.session();
    let transfer = lab.start_transfer_down(40 * MEGABYTE, Duration::from_secs(40));
    std::thread::sleep(Duration::from_secs(2));
    lab.block_link(0, true);
    let result = transfer.join().unwrap();
    println!("local: longest pause {:?}", result.longest_pause);
    assert!(result.longest_pause < Duration::from_secs(4));
    assert_eq!(client.session(), session, "the session survives");

    lab.block_link(0, false);
    client.wait_for("both links to be usable", Duration::from_secs(10), |view| {
        view.usable_paths == 2
    });
    assert_eq!(client.session(), session);
}

#[test]
#[ignore = "needs root"]
fn the_client_returns_after_a_server_restart() {
    let _turn = shared();
    let lab = Lab::new("restart", fast());
    let mut server = lab.start_server();
    let client = Client::connect(&lab);
    for crash in [false, true] {
        let session = client.session();
        if crash {
            server.kill();
        } else {
            server.stop();
            assert!(!lab.server_has_interface(), "the tunnel device is gone");
            assert!(lab.status()["sessions"].as_array().unwrap().is_empty());
        }
        server = lab.start_server();
        let started = Instant::now();
        client.wait_for("a new session", Duration::from_secs(8), |view| {
            view.session.is_some_and(|new| Some(new) != session) && view.usable_paths == 2
        });
        let took = started.elapsed();
        println!("local: back {took:?} after a restart (crash: {crash})");
        assert!(took < Duration::from_secs(5));
        lab.transfer_down(MEGABYTE, Duration::from_secs(10));
    }
}

#[test]
#[ignore = "needs root"]
fn a_link_with_a_small_mtu_is_respected() {
    let _turn = shared();
    let lab = Lab::new("mtu", fast());
    lab.set_link_mtu(1, 1_280);
    let _server = lab.start_server();
    let client = Client::connect_with_mtu(&lab, [1_400, 1_202]);
    assert_eq!(client.view().mtu, Some(1_202));
    lab.transfer_down(2 * MEGABYTE, Duration::from_secs(20));
    lab.transfer_up(2 * MEGABYTE, Duration::from_secs(20));
    let status = lab.status();
    assert_eq!(status["sessions"][0]["mtu"], 1_202);
    let sent = client.view().sent;
    assert!(sent[1] > 100, "the small link is used: {sent:?}");
}

#[test]
#[ignore = "needs root"]
fn reordering_and_loss_do_not_damage_the_data() {
    let _turn = shared();
    let speeds = [
        LinkSpeed::new(30, 5).loss_percent(1),
        LinkSpeed::new(30, 40).loss_percent(1),
    ];
    let lab = Lab::new("loss", speeds);
    let _server = lab.start_server();
    let _client = Client::connect(&lab);
    let down = lab.transfer_down(5 * MEGABYTE, Duration::from_secs(40));
    let up = lab.transfer_up(5 * MEGABYTE, Duration::from_secs(40));
    println!(
        "local, 1% loss, 5 and 40 ms: up {:.1} Mbps, down {:.1} Mbps",
        up.mbps, down.mbps
    );
}

#[test]
#[ignore = "needs root"]
fn clients_reach_the_internet_but_not_the_server_itself() {
    let _turn = shared();
    let lab = Lab::new("firewall", fast());
    let _server = lab.start_server();
    let _client = Client::connect(&lab);
    assert!(lab.client_can_ping(SERVER_INNER));
    assert!(lab.client_can_ping(INTERNET));
    // A program on the server that listens on every address.
    assert!(!lab.client_can_open_server_port());
    // The internet side cannot open connections to a client.
    assert!(!lab.internet_can_reach_client());
}

#[test]
#[ignore = "needs root"]
fn the_tunnel_device_follows_the_shared_rules() {
    let _turn = shared();
    let lab = Lab::new("device", fast());
    lab.spawn_in("internet", || {
        let tunnel = Tunnel {
            interface: "tunnel0".to_owned(),
            address: SERVER_INNER,
            prefix_len: 24,
            mtu: 1_300,
        };
        let mut device = Tun::create(&tunnel).unwrap();
        assert!(Tun::create(&tunnel).is_err(), "the name is in use");
        assert_eq!(device.mtu(), 1_300);
        assert!(lab::run("ip link show tunnel0").contains("mtu 1300"));
        device_rules::check(&mut device);
        let after = device.wait_fd().unwrap_err();
        assert_eq!(after.kind(), ErrorKind::BrokenPipe);
        assert!(!lab::run("ip link").contains("tunnel0"));

        let mut device = Tun::create(&tunnel).unwrap();
        lab::run("ip link set tunnel0 down");
        let down = device.write_packet(&[0x45; 40]).unwrap_err();
        assert_ne!(down.kind(), ErrorKind::BrokenPipe, "it can come back");
        lab::run("ip link delete tunnel0");
        let gone = [
            device.read_packet().unwrap_err(),
            device.write_packet(&[0x45; 40]).unwrap_err(),
        ];
        assert!(gone.iter().all(|e| e.kind() == ErrorKind::BrokenPipe));
    })
    .join()
    .unwrap();
}

fn spawn_capture(lab: &Lab, interface: &str, filter: &str, path: &Path) -> Child {
    let output = File::create(path).unwrap();
    let child = Command::new("ip")
        .args([
            "netns",
            "exec",
            &lab.server_space(),
            "tcpdump",
            "-n",
            "-tt",
            "-S",
            "-l",
            "-q",
            "-i",
            interface,
            filter,
        ])
        .stdout(Stdio::from(output))
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    child
}

fn unix_ms() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis()
}

fn wait_for_session_opened(lab: &Lab) -> u128 {
    let limit = Instant::now() + Duration::from_secs(5);
    loop {
        for line in lab.server_log().lines() {
            let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            if value["event"] == "session_opened"
                && let Some(opened) = value["unix_ms"].as_u64()
            {
                return u128::from(opened);
            }
        }
        assert!(
            Instant::now() < limit,
            "no session_opened: {}",
            lab.server_log()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
#[ignore = "needs root"]
fn failover_offset_sweep() {
    let _turn = shared();
    let offset_ms: u128 = std::env::var("SWEEP_OFFSET_MS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let run = std::env::var("SWEEP_RUN").unwrap_or_else(|_| "1".to_owned());
    let capture_dir = std::env::var("SWEEP_CAPTURE_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    fs::create_dir_all(&capture_dir).unwrap();
    let lab = Lab::new(&format!("sweep-{offset_ms}-{run}"), fast());
    let _server = lab.start_server();
    let client = Client::connect(&lab);
    let opened_ms = wait_for_session_opened(&lab);
    let tag = format!("offset{offset_ms}-run{run}");
    let captures = [
        ("multilink0", "tcp and dst host 10.77.0.2", "tun"),
        ("link0", "udp and dst net 10.10.1.0/24", "link0"),
        ("link1", "udp and dst net 10.10.2.0/24", "link1"),
    ];
    let mut children: Vec<(String, Child)> = captures
        .iter()
        .map(|(interface, filter, name)| {
            let path = capture_dir.join(format!("{tag}-{name}.txt"));
            (
                format!("{name}:{}", path.display()),
                spawn_capture(&lab, interface, filter, &path),
            )
        })
        .collect();
    std::thread::sleep(Duration::from_millis(300));
    for (name, child) in &mut children {
        if let Some(status) = child.try_wait().unwrap() {
            panic!("capture {name} ended early: {status}");
        }
    }
    let transfer = lab.start_transfer_down(40 * MEGABYTE, Duration::from_secs(40));
    let target_ms = opened_ms + 2_000 + offset_ms;
    let now_ms = unix_ms();
    if target_ms > now_ms {
        std::thread::sleep(Duration::from_millis((target_ms - now_ms) as u64));
    }
    let cut_ms = unix_ms();
    lab.block_link(0, true);
    let cut_done_ms = unix_ms();
    let result = transfer.join().unwrap();
    let end_ms = unix_ms();
    std::thread::sleep(Duration::from_millis(100));
    for (name, child) in &mut children {
        let _ = child.kill();
        let _ = child.wait();
        println!("SWEEP_CAPTURE {name}");
    }
    println!(
        "SWEEP_RESULT offset_ms={offset_ms} run={run} opened_ms={opened_ms} cut_ms={cut_ms} cut_done_ms={cut_done_ms} end_ms={end_ms} longest_pause_us={} mbps={:.1}",
        result.longest_pause.as_micros(),
        result.mbps
    );
    for line in lab.server_log().lines() {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if matches!(
            value["event"].as_str(),
            Some(
                "session_opened"
                    | "session_closed"
                    | "session_expired"
                    | "session_replaced"
                    | "session_failed"
                    | "path_registered"
                    | "path_closed"
                    | "path_health"
            )
        ) {
            println!("SWEEP_SERVER {line}");
        }
    }
    assert!(client.session().is_some(), "the client still has a session");
}

#[test]
#[ignore = "needs root"]
fn the_network_script_undoes_its_changes() {
    let _turn = shared();
    let lab = Lab::new("script", fast());
    assert_eq!(lab.forwarding(), "1");
    lab.network_script(&["apply", "--wan", "wan0", "--yes"]);
    assert_eq!(lab.nft_tables(), "table inet multilink");
    lab.network_script(&["remove", "--yes"]);
    assert_eq!(lab.nft_tables(), "");
    assert_eq!(lab.forwarding(), "0", "the value from before");
}
