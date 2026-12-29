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
