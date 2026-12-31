//! The delay of a link jumps, as on a mobile network after a handover.
//! Every result here comes from the virtual-clock `common::Net`: simulated.

mod common;

use common::{Link, Net, SECOND, configs, path};
use multilink_engine::ClientEvent;

#[derive(Clone, Copy)]
struct Case {
    links: usize,
    /// The delay of every link jumps, not only of the first.
    all_jump: bool,
    /// What the client believes at first about the speed of each link.
    rated_mbps: u64,
    /// Real speed. 0 is unlimited.
    link_mbps: u64,
    queue_ms: u64,
    kbps: u64,
    jump_ms: u64,
    /// Real speed after the jump.
    slower_mbps: Option<u64>,
    loss_ppm: u32,
}

const QUIET: Case = Case {
    links: 1,
    all_jump: false,
    rated_mbps: 100,
    link_mbps: 0,
    queue_ms: 100,
    kbps: 1_000,
    jump_ms: 0,
    slower_mbps: None,
    loss_ppm: 0,
};

/// 3 Mbps on a 4 Mbps link that becomes a 1 Mbps link.
const SLOWER: Case = Case {
    rated_mbps: 4,
    link_mbps: 4,
    queue_ms: 300,
    kbps: 3_000,
    slower_mbps: Some(1),
    ..QUIET
};

#[derive(Debug, Clone, Copy)]
struct Outcome {
    /// Delivered in the 20 s after the jump, and after it went back.
    jumped: f64,
    back: f64,
    worst_second: f64,
    /// 95th percentile of the delay in the last 10 s of the jump.
    delay_ms: u64,
    lost_sessions: usize,
    /// Last 10 s of the jump: mean queue in the network, and what was sent into the link.
    link_queue_ms: f64,
    offered: f64,
}

fn run(case: Case, seed: u64) -> Outcome {
    let paths = (0..case.links)
        .map(|id| path(id as u8, case.rated_mbps, 50))
        .collect();
    let (client, server) = configs(paths);
    let link = Link::new(case.link_mbps, 25)
        .queue_ms(case.queue_ms)
        .loss_ppm(case.loss_ppm)
        .jitter_us(3_000);
    let mut net = Net::new(client, server, vec![link; case.links]);
    net.random ^= seed.wrapping_mul(0x2545_F491_4F6C_DD1D);
    net.connect();
    // Odd seeds send from the server to the client.
    let upload = seed.is_multiple_of(2);
    let send = |net: &mut Net| {
        if upload {
            net.upload(SECOND, case.kbps, 1_200)
        } else if net.server.session_ids().is_empty() {
            net.run(SECOND);
            0.0
        } else {
            net.download(SECOND, case.kbps, 1_200)
        }
    };
    for _ in 0..8 {
        send(&mut net);
    }
    // The jump hits a different moment between two heartbeats every time.
    net.run(seed * 137_000 % SECOND);
    net.client_events.clear();
    let normal = net.links[0].clone();
    let jumping = if case.all_jump { case.links } else { 1 };
    for link in &mut net.links[..jumping] {
        link.delay_us += case.jump_ms * 500;
    }
    if let Some(mbps) = case.slower_mbps {
        net.links[0].bps = mbps * 1_000_000;
    }
    let mut seconds = Vec::new();
    let direction = usize::from(!upload);
    let mut link_queue_us = 0;
    let mut offered = 0;
    for second in 0..20 {
        if second == 10 {
            net.upload_delay.clear();
            offered = net.links[0].offered[direction];
        }
        seconds.push(send(&mut net));
        if second >= 10 {
            link_queue_us += net.links[0].busy_until[direction].saturating_sub(net.now);
        }
    }
    let offered = net.links[0].offered[direction] - offered;
    net.upload_delay.sort_unstable();
    let delay_us = net.upload_delay.get(net.upload_delay.len() * 95 / 100);
    let delay_ms = delay_us.map_or(0, |us| us / 1_000);
    for link in &mut net.links[..jumping] {
        link.delay_us = normal.delay_us;
    }
    net.links[0].bps = normal.bps;
    let back: f64 = (0..20).map(|_| send(&mut net)).sum();
    Outcome {
        link_queue_ms: link_queue_us as f64 / 10_000.0,
        offered: offered as f64 * 1_200.0 * 8.0 / 10e6,
        jumped: seconds.iter().sum::<f64>() / 20.0,
        back: back / 20.0,
        // The first seconds are missing while the delay grows.
        worst_second: seconds[4..].iter().copied().fold(f64::MAX, f64::min),
        delay_ms,
        lost_sessions: net
            .client_events
            .iter()
            .filter(|event| matches!(event, ClientEvent::SessionLost))
            .count(),
    }
}

#[test]
fn the_only_link_keeps_its_speed_when_its_delay_jumps() {
    for jump_ms in [100, 200, 400, 600, 800] {
        for (rated_mbps, seed) in [(100, 0), (100, 1), (2, 0), (2, 1)] {
            let case = Case {
                rated_mbps,
                jump_ms,
                ..QUIET
            };
            let result = run(case, seed);
            let name = format!("{jump_ms} ms, rated {rated_mbps}, seed {seed}: {result:?}");
            assert!(result.jumped > 0.8, "{name}");
            assert_eq!(result.lost_sessions, 0, "{name}");
        }
    }
}

#[test]
fn the_speed_stays_when_the_delay_goes_back() {
    for jump_ms in [200, 600] {
        for seed in 0..2 {
            let result = run(Case { jump_ms, ..QUIET }, seed);
            assert!(result.back > 0.95, "{jump_ms} ms, seed {seed}: {result:?}");
        }
    }
}

/// Medians of several seeds: with or without the jump, a single run can lose
/// its session to the full queue and start again at 4 Mbps.
#[test]
fn a_link_that_became_slow_as_well_is_not_flooded() {
    for jump_ms in [0, 200, 600] {
        let case = Case { jump_ms, ..SLOWER };
        let all: Vec<Outcome> = (0..7).map(|seed| run(case, seed)).collect();
        let median = |value: fn(&Outcome) -> f64| {
            let mut values: Vec<f64> = all.iter().map(value).collect();
            values.sort_by(f64::total_cmp);
            values[3]
        };
        assert!(median(|o| o.jumped) > 0.5, "{jump_ms} ms: {all:?}");
        assert!(median(|o| o.offered) < 1.1, "{jump_ms} ms: {all:?}");
        assert!(median(|o| o.link_queue_ms) < 200.0, "{jump_ms} ms: {all:?}");
    }
}

#[test]
fn a_little_loss_does_not_bring_the_collapse_back() {
    for seed in 0..2 {
        let case = Case {
            jump_ms: 600,
            loss_ppm: 20_000,
            ..QUIET
        };
        let result = run(case, seed);
        assert!(result.jumped > 0.85, "seed {seed}: {result:?}");
    }
}

#[test]
fn two_links_keep_their_speed_when_both_delays_jump() {
    for jump_ms in [200, 600] {
        for seed in 0..2 {
            let case = Case {
                links: 2,
                all_jump: true,
                jump_ms,
                ..QUIET
            };
            let result = run(case, seed);
            assert!(result.jumped > 0.8, "{jump_ms} ms, seed {seed}: {result:?}");
        }
    }
}

#[test]
fn the_other_link_still_takes_over_when_one_delay_jumps() {
    for jump_ms in [400, 600, 800] {
        for seed in 0..2 {
            let case = Case {
                links: 2,
                jump_ms,
                ..QUIET
            };
            let result = run(case, seed);
            assert!(
                result.jumped > 0.9 && result.worst_second > 0.8,
                "{jump_ms} ms, seed {seed}: {result:?}"
            );
        }
    }
}

/// `cargo test -p multilink-engine --test rtt_jumps jump_study -- --ignored --nocapture`
#[test]
#[ignore = "manual study; run with --ignored --nocapture"]
fn jump_study_quiet() {
    let mut cases = Vec::new();
    for (name, rated_mbps) in [("rated far too fast", 100), ("rated 2 Mbps", 2)] {
        for links in [1, 2] {
            for jump_ms in [50, 100, 200, 400, 600, 800, 1_000, 2_000] {
                let kbps = 1_000;
                let case = Case {
                    links,
                    rated_mbps,
                    kbps,
                    jump_ms,
                    ..QUIET
                };
                cases.push((format!("{name}, {links} link, {jump_ms} ms"), case));
            }
        }
    }
    study(&cases);
}

#[test]
#[ignore = "manual study; run with --ignored --nocapture"]
fn jump_study_trouble() {
    let mut cases = Vec::new();
    for links in [1, 2] {
        for loss_ppm in [20_000, 100_000, 200_000] {
            for jump_ms in [0, 600] {
                let case = Case {
                    links,
                    loss_ppm,
                    jump_ms,
                    ..QUIET
                };
                let percent = loss_ppm / 10_000;
                cases.push((format!("{percent}% loss, {links} link, {jump_ms} ms"), case));
            }
        }
        for queue_ms in [100, 300, 1_000] {
            for jump_ms in [0, 200, 600] {
                let case = Case {
                    links,
                    queue_ms,
                    jump_ms,
                    ..SLOWER
                };
                let name = format!("4 to 1 Mbps, queue {queue_ms}, {links} link, {jump_ms} ms");
                cases.push((name, case));
            }
        }
    }
    study(&cases);
}

fn study(cases: &[(String, Case)]) {
    println!(
        "8 seeds, simulated. Mbps: jump median/min, worst second, back median/min; upload p95 ms; sessions lost; link queue ms median/max; Mbps sent into the link median/max"
    );
    for (name, case) in cases {
        let all: Vec<Outcome> = (0..8).map(|seed| run(*case, seed)).collect();
        let sorted = |value: fn(&Outcome) -> f64| {
            let mut values: Vec<f64> = all.iter().map(value).collect();
            values.sort_by(f64::total_cmp);
            (values[4], values[0])
        };
        let (jumped, back) = (sorted(|o| o.jumped), sorted(|o| o.back));
        println!(
            "{name:<42} {:.2}/{:.2} {:.2}  {:.2}/{:.2}  {:>5} {:>2} {:>4.0}/{:<4.0} {:.2}/{:.2}",
            jumped.0,
            jumped.1,
            sorted(|o| o.worst_second).1,
            back.0,
            back.1,
            all.iter().map(|o| o.delay_ms).max().unwrap(),
            all.iter().map(|o| o.lost_sessions).sum::<usize>(),
            sorted(|o| o.link_queue_ms).0,
            sorted(|o| -o.link_queue_ms).1.abs(),
            sorted(|o| o.offered).0,
            sorted(|o| -o.offered).1.abs(),
        );
    }
}
