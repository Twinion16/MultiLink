//! M5 Part A experiment: two quick probes after the first unanswered
//! heartbeat on a usable path, so a dead link is suspected in ~300 ms
//! instead of waiting for the next 1 s heartbeat.
//!
//! Every result here is produced by the virtual-clock `common::Net` and is
//! therefore simulated, not measured on a real network.

mod common;

use common::{Link, Net, SECOND, configs, path};
use multilink_engine::{ClientEvent, CoreEvent, ServerEvent};
use multilink_proto::HealthState;

/// Let the handshake settle and the 1 s heartbeat grid become the only
/// control traffic, then cut link 0 immediately after one of its heartbeat
/// pings has been transmitted. The ping itself is already queued, but its
/// PONG is dropped because the link goes down before the server replies.
fn cut_right_after_heartbeat(net: &mut Net) -> u64 {
    net.run(1_200_000);
    let offered = net.links[0].offered[0];
    wait_for_send(net, offered, 2_000_000);
    let cut_at = net.now;
    net.links[0].up = false;
    cut_at
}

/// Poll in 1 ms slices until the client has offered more datagrams on link 0.
/// Returns the simulated time at which the new send was observed.
fn wait_for_send(net: &mut Net, already: u64, timeout_us: u64) -> u64 {
    let start = net.now;
    while net.links[0].offered[0] == already {
        assert!(
            net.now - start < timeout_us,
            "timed out after {}us waiting for a client send",
            net.now - start
        );
        net.run(1_000);
    }
    net.now
}

fn wait_for_health(net: &mut Net, target: HealthState, timeout_us: u64) -> u64 {
    let start = net.now;
    loop {
        let health = net.client.metrics(net.now).paths[0].health;
        if health == target {
            return net.now;
        }
        assert!(
            net.now - start < timeout_us,
            "timed out waiting for {target:?}; last health {health:?}",
        );
        net.run(1_000);
    }
}

#[test]
fn first_unanswered_heartbeat_is_followed_by_two_quick_probes() {
    let (client, server) = configs(vec![path(0, 100, 20), path(1, 100, 20)]);
    let mut net = Net::new(client, server, vec![Link::new(0, 10), Link::new(0, 10)]);
    net.connect();
    let _cut = cut_right_after_heartbeat(&mut net);

    // The next heartbeat discovers the unanswered ping and sends its own.
    let offered = net.links[0].offered[0];
    let t0 = wait_for_send(&mut net, offered, 2_000_000);

    let mut sends = vec![t0];
    let mut last = net.links[0].offered[0];
    let window_end = t0 + 400_000;
    while net.now < window_end {
        net.run(1_000);
        if net.links[0].offered[0] > last {
            sends.push(net.now);
            last = net.links[0].offered[0];
        }
    }

    assert!(
        sends.len() >= 3,
        "expected heartbeat ping plus two quick probes, got {sends:?}"
    );
    for pair in sends.windows(2).take(2) {
        let gap = pair[1] - pair[0];
        assert!(
            (90_000..=112_000).contains(&gap),
            "quick probe gap {gap}us outside ~100ms in {sends:?}"
        );
    }
}

#[test]
fn quick_failure_suspects_early_but_dead_stays_on_third_heartbeat() {
    let (client, server) = configs(vec![path(0, 100, 20), path(1, 100, 20)]);
    let mut net = Net::new(client, server, vec![Link::new(0, 10), Link::new(0, 10)]);
    net.connect();
    let cut_at = cut_right_after_heartbeat(&mut net);

    let offered = net.links[0].offered[0];
    let miss_heartbeat = wait_for_send(&mut net, offered, 2_000_000);

    let mut suspect_at = None;
    let mut dead_at = None;
    let deadline = net.now + 5_000_000;
    while net.now < deadline && dead_at.is_none() {
        net.run(1_000);
        let health = net.client.metrics(net.now).paths[0].health;
        if suspect_at.is_none() && health == HealthState::Suspect {
            suspect_at = Some(net.now);
        }
        if health == HealthState::Dead {
            dead_at = Some(net.now);
        }
    }
    let suspect_at = suspect_at.expect("path should become Suspect");
    let dead_at = dead_at.expect("path should become Dead");

    // Quick decision lands ~300ms after the first unanswered heartbeat;
    // the old code waits a full second for the next heartbeat miss.
    let suspect_after_miss = suspect_at - miss_heartbeat;
    assert!(
        suspect_after_miss < 800_000,
        "Suspect only {suspect_after_miss}us after the missed heartbeat"
    );

    // Dead timing must not move earlier: with the cut aligned just after a
    // heartbeat, the third post-cut heartbeat is ~3s after the cut.
    let dead_after_cut = dead_at - cut_at;
    assert!(
        (2_600_000..=3_500_000).contains(&dead_after_cut),
        "Dead {dead_after_cut}us after cut, expected ~3s"
    );
    assert!(
        dead_at > suspect_at + 1_400_000,
        "Dead {dead_at} too close to early Suspect {suspect_at}"
    );
}

#[test]
fn pong_before_the_decision_cancels_the_quick_suspect() {
    let (client, server) = configs(vec![path(0, 100, 20), path(1, 100, 20)]);
    let mut net = Net::new(client, server, vec![Link::new(0, 10), Link::new(0, 10)]);
    net.connect();
    let _cut = cut_right_after_heartbeat(&mut net);
    net.client_events.clear();

    let offered = net.links[0].offered[0];
    let miss_heartbeat = wait_for_send(&mut net, offered, 2_000_000);

    // Q1 goes out at +100ms while still down; restore before Q2 at +200ms.
    while net.now < miss_heartbeat + 150_000 {
        net.run(1_000);
    }
    net.links[0].up = true;

    net.run(2 * SECOND);
    let suspect_events = net
        .client_events
        .iter()
        .filter(|event| {
            matches!(
                event,
                ClientEvent::Core(CoreEvent::HealthChanged {
                    to: HealthState::Suspect,
                    ..
                })
            )
        })
        .count();
    assert_eq!(suspect_events, 0, "a late Q2 PONG must cancel Suspect");
    let path = &net.client.metrics(net.now).paths[0];
    assert_eq!(path.health, HealthState::Ready);
    assert_eq!(path.heartbeat_misses, 0);
}

#[test]
fn quick_probe_event_is_registered_with_the_timer() {
    let (client, server) = configs(vec![path(0, 100, 20), path(1, 100, 20)]);
    let mut net = Net::new(client, server, vec![Link::new(0, 10), Link::new(0, 10)]);
    net.connect();
    let _cut = cut_right_after_heartbeat(&mut net);

    let offered = net.links[0].offered[0];
    let _miss_heartbeat = wait_for_send(&mut net, offered, 2_000_000);

    let timer = net
        .client
        .next_timer_us()
        .expect("timer while session is alive");
    assert!(
        timer <= net.now + 110_000,
        "next timer {timer} too far from now {} (quick probe due ~100ms)",
        net.now
    );
}

#[test]
fn adaptive_decision_wait_grows_with_path_rtt() {
    // Long settle so the scheduler's slow EWMA and the jitter estimate have
    // real samples; a long-lived transfer path has exactly this history.
    let cluster = |delay_ms: u64, jitter_us: u64| -> u64 {
        // A second path: the only usable one is never judged early.
        let (client, server) = configs(vec![path(0, 100, delay_ms * 2), path(1, 100, 20)]);
        let mut net = Net::new(
            client,
            server,
            vec![
                Link::new(0, delay_ms).jitter_us(jitter_us),
                Link::new(0, 10),
            ],
        );
        net.connect();
        net.run(12 * SECOND);
        let _cut = cut_right_after_heartbeat(&mut net);
        let offered = net.links[0].offered[0];
        let miss_heartbeat = wait_for_send(&mut net, offered, 2_000_000);
        let suspect_at = wait_for_health(&mut net, HealthState::Suspect, 6 * SECOND);
        suspect_at - miss_heartbeat
    };

    let lan = cluster(10, 0);
    let fat = cluster(150, 50_000); // ~300ms base RTT plus 0..100ms RTT jitter

    assert!(lan < 500_000, "LAN decision cluster {lan}us too slow");
    assert!(fat >= 450_000, "fat-link decision cluster {fat}us too fast");
    assert!(
        fat > lan + 150_000,
        "fat {fat}us should wait longer than LAN {lan}us"
    );
}

/// False-alarm study: no link is ever cut, and path 1 is always clean. Counts Suspect transitions over
/// 60 simulated seconds of constant traffic at each loss/jitter setting.
/// Run explicitly:
/// `cargo test -p multilink-engine --test fast_probes false_alarm_study -- --ignored --nocapture`
#[test]
#[ignore = "manual false-alarm study; run with --ignored --nocapture"]
fn false_alarm_study() {
    struct Scenario {
        name: &'static str,
        loss_ppm: u32,
        delay_ms: u64,
        jitter_us: u64,
    }
    let scenarios = [
        Scenario {
            name: "clean-lan",
            loss_ppm: 0,
            delay_ms: 10,
            jitter_us: 0,
        },
        Scenario {
            name: "loss-1pct",
            loss_ppm: 10_000,
            delay_ms: 10,
            jitter_us: 0,
        },
        Scenario {
            name: "loss-5pct",
            loss_ppm: 50_000,
            delay_ms: 10,
            jitter_us: 0,
        },
        Scenario {
            name: "loss-20pct",
            loss_ppm: 200_000,
            delay_ms: 10,
            jitter_us: 0,
        },
        Scenario {
            name: "rtt300-jitter",
            loss_ppm: 0,
            delay_ms: 150,
            jitter_us: 50_000,
        },
    ];

    const WINDOWS: u32 = 10;
    println!("\nM5 false-alarm study ({WINDOWS} x 60 simulated s windows per scenario, no cut)");
    println!(
        "{:<14} {:>8} {:>9} {:>8} {:>9} {:>8} {:>8} {:>6} {:>8} {:>7}",
        "scenario",
        "c_susp",
        "s_susp",
        "c_dead",
        "s_dead",
        "c/min",
        "s/min",
        "miss",
        "srtt",
        "qdel"
    );

    for scenario in scenarios {
        let (client, server) = configs(vec![path(0, 100, scenario.delay_ms * 2), path(1, 100, 20)]);
        let link = Link::new(0, scenario.delay_ms)
            .loss_ppm(scenario.loss_ppm)
            .jitter_us(scenario.jitter_us);
        let mut net = Net::new(client, server, vec![link, Link::new(0, 10)]);
        net.connect();
        net.run(3 * SECOND);

        let mut tot_c_susp = 0usize;
        let mut tot_s_susp = 0usize;
        let mut tot_c_dead = 0usize;
        let mut tot_s_dead = 0usize;

        for _window in 0..WINDOWS {
            net.client_events.clear();
            net.server_events.clear();

            let _mbps = net.upload(60 * SECOND, 1_000, 1_000);

            let client_suspect = net
                .client_events
                .iter()
                .filter(|event| {
                    matches!(
                        event,
                        ClientEvent::Core(CoreEvent::HealthChanged {
                            to: HealthState::Suspect,
                            ..
                        })
                    )
                })
                .count();
            let client_dead = net
                .client_events
                .iter()
                .filter(|event| {
                    matches!(
                        event,
                        ClientEvent::Core(CoreEvent::HealthChanged {
                            to: HealthState::Dead,
                            ..
                        })
                    )
                })
                .count();
            let server_suspect = net
                .server_events
                .iter()
                .filter(|event| {
                    matches!(
                        event,
                        ServerEvent::Core {
                            event: CoreEvent::HealthChanged {
                                to: HealthState::Suspect,
                                ..
                            },
                            ..
                        }
                    )
                })
                .count();
            let server_dead = net
                .server_events
                .iter()
                .filter(|event| {
                    matches!(
                        event,
                        ServerEvent::Core {
                            event: CoreEvent::HealthChanged {
                                to: HealthState::Dead,
                                ..
                            },
                            ..
                        }
                    )
                })
                .count();

            tot_c_susp += client_suspect;
            tot_s_susp += server_suspect;
            tot_c_dead += client_dead;
            tot_s_dead += server_dead;
        }

        let path = &net.client.metrics(net.now).paths[0];
        let per_min = |total: usize| total as f64 / f64::from(WINDOWS);
        println!(
            "{:<14} {:>8} {:>9} {:>8} {:>9} {:>8.2} {:>8.2} {:>6} {:>8} {:>7}",
            scenario.name,
            tot_c_susp,
            tot_s_susp,
            tot_c_dead,
            tot_s_dead,
            per_min(tot_c_susp),
            per_min(tot_s_susp),
            path.heartbeat_misses,
            path.srtt_us,
            path.queue_delay_us
        );
    }
    println!(
        "(totals over {WINDOWS} consecutive 60s windows = {WINDOWS} simulated minutes; c/min,s/min are Suspect rates; qdel=queue_delay_us)"
    );
}
