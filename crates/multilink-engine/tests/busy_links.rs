//! Early Suspect decisions on links that are busy or slow, not cut.
//! Every result here comes from the virtual-clock `common::Net`: simulated.

mod common;

use common::{Link, Net, SECOND, configs, path};
use multilink_engine::{ClientEvent, CoreEvent, ServerEvent};
use multilink_proto::HealthState;

#[derive(Default, Clone, Copy)]
struct Alarms {
    suspect: [usize; 2],
    dead: [usize; 2],
}

fn alarms(net: &Net) -> Alarms {
    let mut found = Alarms::default();
    let mut count = |side: usize, event: &CoreEvent| {
        if let CoreEvent::HealthChanged { to, .. } = event {
            match to {
                HealthState::Suspect => found.suspect[side] += 1,
                HealthState::Dead => found.dead[side] += 1,
                _ => {}
            }
        }
    };
    for event in &net.client_events {
        if let ClientEvent::Core(event) = event {
            count(0, event);
        }
    }
    for event in &net.server_events {
        if let ServerEvent::Core { event, .. } = event {
            count(1, event);
        }
    }
    found
}

#[derive(Clone, Copy)]
enum Trouble {
    None,
    /// One-way delay rises by this much for 4 s.
    Slower(u64),
    /// Nothing arrives for this long, then everything at once.
    Stall(u64),
}

struct Case {
    name: String,
    links: Vec<Link>,
    kbps: u64,
    upload: bool,
    trouble: Trouble,
}

/// Runs `rounds` of 10 s. Trouble hits link 0 at a different heartbeat phase
/// in every round.
fn study(case: &Case, rounds: u64) -> (Alarms, f64, u64) {
    let paths = (0..case.links.len())
        .map(|id| path(id as u8, 100, 50))
        .collect();
    let (client, server) = configs(paths);
    let mut net = Net::new(client, server, case.links.clone());
    net.connect();
    net.run(3 * SECOND);
    net.client_events.clear();
    net.server_events.clear();
    let send = |net: &mut Net, us: u64| {
        if case.upload {
            net.upload(us, case.kbps, 1_200);
        } else {
            net.download(us, case.kbps, 1_200);
        }
    };
    let started = net.now;
    net.server_rx.clear();
    net.client_rx.clear();
    for round in 0..rounds {
        let phase = SECOND + (round * 370_000) % SECOND;
        send(&mut net, phase);
        let normal = net.links[0].delay_us;
        let mut used = phase;
        match case.trouble {
            Trouble::None => {}
            Trouble::Slower(ms) => {
                net.links[0].delay_us += ms * 1_000;
                send(&mut net, 4 * SECOND);
                net.links[0].delay_us = normal;
                used += 4 * SECOND;
            }
            Trouble::Stall(ms) => net.links[0].hold_until = net.now + ms * 1_000,
        }
        send(&mut net, 10 * SECOND - used);
    }
    let received = if case.upload {
        &net.server_rx
    } else {
        &net.client_rx
    };
    let bytes: usize = received.iter().map(|(_, len)| len).sum();
    let gap = received
        .windows(2)
        .map(|pair| pair[1].0 - pair[0].0)
        .max()
        .unwrap_or(0);
    let mbps = bytes as f64 * 8.0 / (net.now - started) as f64;
    (alarms(&net), mbps, gap)
}

/// `cargo test -p multilink-engine --test busy_links busy_study -- --ignored --nocapture`
#[test]
#[ignore = "manual study; run with --ignored --nocapture"]
fn busy_study_upload() {
    busy_study(true);
}

#[test]
#[ignore = "manual study; run with --ignored --nocapture"]
fn busy_study_download() {
    busy_study(false);
}

fn busy_study(upload: bool) {
    let mut cases = Vec::new();
    let way = if upload { "up" } else { "down" };
    for queue in [100, 500, 1_000, 2_000] {
        cases.push(Case {
            name: format!("full {way} 1 link, queue {queue} ms"),
            links: vec![Link::new(4, 25).queue_ms(queue)],
            kbps: 8_000,
            upload,
            trouble: Trouble::None,
        });
        cases.push(Case {
            name: format!("full {way} 2 links, queue {queue} ms"),
            links: vec![
                Link::new(4, 25).queue_ms(queue),
                Link::new(2, 40).queue_ms(queue),
            ],
            kbps: 10_000,
            upload,
            trouble: Trouble::None,
        });
    }
    for (what, troubles) in [
        ("slower", [200, 400, 1_000, 1_500].map(Trouble::Slower)),
        ("stall", [1_000, 1_300, 1_600, 2_000].map(Trouble::Stall)),
    ] {
        for trouble in troubles {
            let (Trouble::Slower(ms) | Trouble::Stall(ms)) = trouble else {
                continue;
            };
            for links in [1, 2] {
                cases.push(Case {
                    name: format!("{what} {way} {links} link, {ms} ms"),
                    links: vec![Link::new(0, 25); links],
                    kbps: 1_000,
                    upload,
                    trouble,
                });
            }
        }
    }
    println!(
        "20 x 10 s, simulated: Suspect client/server, Dead client/server, Mbps, longest gap ms"
    );
    for case in &cases {
        let (found, mbps, gap) = study(case, 20);
        println!(
            "{:<34} {:>7}/{:<3} {:>7}/{:<3} {:>7.2} {:>7}",
            case.name,
            found.suspect[0],
            found.suspect[1],
            found.dead[0],
            found.dead[1],
            mbps,
            gap / 1_000
        );
    }
}

fn two_links(delay_ms: u64) -> Net {
    let paths = vec![path(0, 100, 2 * delay_ms), path(1, 100, 2 * delay_ms)];
    let (client, server) = configs(paths);
    let links = vec![Link::new(0, delay_ms), Link::new(0, delay_ms)];
    let mut net = Net::new(client, server, links);
    net.connect();
    net.run(3 * SECOND);
    net
}

/// Runs until the client has sent something on link 0.
fn next_ping(net: &mut Net) -> u64 {
    let sent = net.links[0].offered[0];
    while net.links[0].offered[0] == sent {
        net.run(500);
    }
    net.now
}

fn client_health(net: &mut Net, path_id: u8) -> HealthState {
    let paths = net.client.metrics(net.now).paths;
    paths.iter().find(|p| p.path_id == path_id).unwrap().health
}

#[test]
fn a_late_pong_to_the_first_ping_cancels_the_early_suspect() {
    let mut net = two_links(20);
    net.client_events.clear();
    // Answers now take 1.24 s. Only the first one is back before the decision.
    next_ping(&mut net);
    net.run(100_000);
    net.links[0].delay_us = 620_000;
    net.run(5 * SECOND);
    assert_eq!(alarms(&net).suspect[0], 0);
    assert!(client_health(&mut net, 0).is_schedulable());
}

#[test]
fn a_slow_path_that_still_answers_is_not_dead() {
    for extra_ms in [500, 750, 1_000] {
        let mut net = two_links(20);
        net.client_events.clear();
        net.server_events.clear();
        net.links[0].delay_us += extra_ms * 1_000;
        net.run(20 * SECOND);
        let found = alarms(&net);
        assert_eq!(found.dead, [0, 0], "{extra_ms} ms more each way");
        assert!(found.suspect.iter().all(|&count| count <= 1));
        assert!(client_health(&mut net, 0).is_schedulable());
    }
}

#[test]
fn a_link_that_often_stalls_gets_more_time() {
    let mut net = two_links(20);
    net.client_events.clear();
    net.server_events.clear();
    for round in 0..10 {
        net.run(SECOND + round * 370_000 % SECOND);
        net.links[0].hold_until = net.now + 1_700_000;
        net.run(8 * SECOND);
    }
    let found = alarms(&net);
    assert!(
        found.suspect.iter().all(|&count| count <= 1),
        "Suspect {:?} times in 10 stalls",
        found.suspect
    );
}

#[test]
fn a_path_that_still_receives_is_not_judged_early() {
    let mut net = two_links(20);
    next_ping(&mut net);
    net.run(100_000);
    // Only the way to the server is lost; the server still sends its pings.
    net.links[0].blocked[0] = true;
    let first = next_ping(&mut net);
    while client_health(&mut net, 0) != HealthState::Suspect {
        net.run(1_000);
        assert!(net.now - first < 5 * SECOND);
    }
    let waited = net.now - first;
    assert!(waited > 1_900_000, "Suspect after only {waited} us");
}

#[test]
fn the_only_usable_path_is_not_judged_early() {
    let mut net = two_links(20);
    net.links[1].up = false;
    net.run(5 * SECOND);
    assert_eq!(client_health(&mut net, 1), HealthState::Dead);
    next_ping(&mut net);
    net.run(100_000);
    net.links[0].up = false;
    let first = next_ping(&mut net);
    while client_health(&mut net, 0) != HealthState::Suspect {
        net.run(1_000);
        assert!(net.now - first < 5 * SECOND);
    }
    let waited = net.now - first;
    assert!(waited > 1_900_000, "Suspect after only {waited} us");
}

#[test]
fn closing_moving_or_failing_a_path_ends_its_quick_probes() {
    for action in ["close", "move", "fail"] {
        // At each moment: before a probe, between them and after Suspect.
        for wait_us in [50_000, 150_000, 250_000, 600_000] {
            let mut net = two_links(20);
            next_ping(&mut net);
            net.run(100_000);
            net.links[0].up = false;
            next_ping(&mut net);
            next_ping(&mut net);
            net.run(wait_us);
            net.links[0].up = true;
            let now = net.now;
            match action {
                "close" => {
                    let output = net.client.close_path(0, now).unwrap();
                    net.client_output(output);
                    net.run(200_000);
                    net.client.open_path(0, net.now).unwrap();
                }
                "move" => {
                    net.links[0].port += 100;
                    net.client.move_path(0, 1, [0; 16], 1_400, now).unwrap();
                }
                _ => net.client.path_failed(0, now).unwrap(),
            }
            net.run(3 * SECOND);
            net.client_events.clear();
            net.server_events.clear();
            net.run(5 * SECOND);
            let found = alarms(&net);
            assert_eq!(found.suspect, [0, 0], "{action} after {wait_us} us");
            assert!(client_health(&mut net, 0).is_schedulable());
            // A real cut is found with the normal timing again.
            next_ping(&mut net);
            net.run(100_000);
            net.links[0].up = false;
            let first = next_ping(&mut net);
            while client_health(&mut net, 0) != HealthState::Dead {
                net.run(1_000);
            }
            let dead_after = net.now - first;
            assert!(
                (2_900_000..=3_100_000).contains(&dead_after),
                "{action}: Dead after {dead_after} us"
            );
        }
    }
}

#[test]
fn a_flooded_link_recovers_its_speed_after_an_early_suspect() {
    // Both paths are rated far too fast, so the links are flooded at first.
    let (client, server) = configs(vec![path(0, 100, 50), path(1, 100, 80)]);
    let links = vec![
        Link::new(4, 25).queue_ms(1_000),
        Link::new(2, 40).queue_ms(1_000),
    ];
    let mut net = Net::new(client, server, links);
    net.connect();
    net.upload(15 * SECOND, 5_000, 1_200);
    let before = net.upload(5 * SECOND, 5_000, 1_200);
    net.client_events.clear();
    net.links[0].up = false;
    net.upload(2_500_000, 5_000, 1_200);
    net.links[0].up = true;
    assert_eq!(alarms(&net).suspect[0], 1);
    net.upload(10 * SECOND, 5_000, 1_200);
    let after = net.upload(5 * SECOND, 5_000, 1_200);
    println!("simulated: {before:.2} Mbps before, {after:.2} Mbps after");
    assert!(after > before * 0.9, "{before:.2} Mbps, then {after:.2}");
}
