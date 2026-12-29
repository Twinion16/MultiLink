//! Ordered delivery over paths with different delays and with loss.

mod common;

use common::{Link, Net, SECOND, configs, path};

/// Delivered Mbps and the 95th percentile delay in milliseconds.
fn upload(links: [Link; 2], rtts_ms: [u64; 2], kbps: u64) -> (f64, u64) {
    let (client, server) = configs(vec![path(0, 50, rtts_ms[0]), path(1, 50, rtts_ms[1])]);
    let mut net = Net::new(client, server, links.to_vec());
    net.connect();
    net.upload(2 * SECOND, kbps, 1_400);
    net.upload_delay.clear();
    let delivered = net.upload(2 * SECOND, kbps, 1_400);
    net.upload_delay.sort_unstable();
    let p95 = net.upload_delay[net.upload_delay.len() * 95 / 100] / 1_000;
    (delivered, p95)
}

#[test]
fn paths_with_very_different_delays_add_up() {
    let (delivered, p95) = upload([Link::new(50, 10), Link::new(50, 160)], [20, 320], 80_000);
    assert!(delivered >= 78.0, "delivered {delivered:.1} of 80 Mbps");
    assert!(p95 <= 170, "delay {p95} ms, the slow path needs 160 ms");
}

#[test]
fn many_gaps_do_not_add_up_to_a_long_delay() {
    let links = [
        Link::new(50, 10).loss_ppm(50_000),
        Link::new(50, 40).loss_ppm(50_000),
    ];
    let (delivered, p95) = upload(links, [20, 80], 80_000);
    assert!(delivered >= 74.0, "delivered {delivered:.1} of 76 Mbps");
    assert!(p95 <= 215, "delay {p95} ms");
}

/// The first loss sets the speed of a new TCP connection for a long time, so
/// even the first packets must not be given up before the lag is known.
#[test]
fn not_even_the_first_packets_are_lost() {
    for slow_ms in [20, 60] {
        let (client, server) = configs(vec![path(0, 50, 20), path(1, 20, 2 * slow_ms)]);
        let links = vec![Link::new(50, 10), Link::new(20, slow_ms)];
        let mut net = Net::new(client, server, links);
        net.connect();
        for burst in [10, 20, 40] {
            for _ in 0..burst {
                let output = net.client.send_data(vec![1; 1_400], net.now).unwrap();
                net.client_output(output);
            }
            net.run(2 * slow_ms * 1_000);
        }
        net.run(SECOND);
        assert_eq!(net.server_rx.len(), 70, "with a {slow_ms} ms path");
    }
}

/// TCP starts with a few packets per round trip. If the receiver gives up on
/// the slower path too early, TCP sees loss and never becomes faster.
#[test]
fn small_bursts_survive_paths_with_different_delays() {
    for slow_ms in [20, 60, 150] {
        let (client, server) = configs(vec![path(0, 50, 20), path(1, 20, 2 * slow_ms)]);
        let links = vec![Link::new(50, 10), Link::new(20, slow_ms)];
        let mut net = Net::new(client, server, links);
        net.connect();
        for _ in 0..100 {
            for _ in 0..10 {
                let output = net.client.send_data(vec![1; 1_400], net.now).unwrap();
                net.client_output(output);
            }
            net.run(2 * slow_ms * 1_000);
        }
        net.run(SECOND);
        let lost = 1_000 - net.server_rx.len();
        assert!(lost <= 10, "{lost} of 1000 lost with a {slow_ms} ms path");
    }
}

/// Without real reordering a lost packet must not hold up the others.
#[test]
fn loss_on_equal_paths_costs_little_delay() {
    let link = || Link::new(50, 10).loss_ppm(50_000);
    let (delivered, p95) = upload([link(), link()], [20, 20], 40_000);
    assert!(delivered >= 37.0, "delivered {delivered:.1} of 38 Mbps");
    assert!(p95 <= 30, "delay {p95} ms, the paths need 10 ms");
}
