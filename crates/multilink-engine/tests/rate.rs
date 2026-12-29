//! Speed-estimate behaviour over simulated links.

mod common;

use common::{Link, Net, SECOND, configs, path};
use multilink_proto::HealthState;

#[test]
fn surviving_path_takes_over_the_full_load() {
    let (client, server) = configs(vec![path(0, 100, 20), path(1, 100, 20)]);
    let mut net = Net::new(client, server, vec![Link::new(0, 10), Link::new(0, 10)]);
    net.connect();
    net.upload(5 * SECOND, 2_000, 1_300);
    net.links[1].up = false;
    while net.client.metrics(net.now).paths[1].health.is_schedulable() {
        net.upload(SECOND / 10, 2_000, 1_300);
    }
    net.upload(3 * SECOND, 2_000, 1_300);
    let delivered = net.upload(5 * SECOND, 2_000, 1_300);
    assert!(delivered >= 1.9, "delivered {delivered:.2} of 2 Mbps");
}

#[test]
fn light_traffic_does_not_reduce_later_speed() {
    let (client, server) = configs(vec![path(0, 20, 20)]);
    let mut net = Net::new(client, server, vec![Link::new(0, 10)]);
    net.connect();
    net.upload(5 * SECOND, 8, 100);
    net.upload(2 * SECOND, 16_000, 1_400);
    let delivered = net.upload(3 * SECOND, 16_000, 1_400);
    assert!(delivered >= 15.0, "delivered {delivered:.2} of 16 Mbps");
}

#[test]
fn light_traffic_with_random_loss_does_not_reduce_later_speed() {
    let (client, server) = configs(vec![path(0, 20, 20)]);
    let mut net = Net::new(client, server, vec![Link::new(0, 10).loss_ppm(30_000)]);
    net.connect();
    net.upload(5 * SECOND, 200, 100);
    net.upload(2 * SECOND, 16_000, 1_400);
    let delivered = net.upload(3 * SECOND, 16_000, 1_400);
    assert!(delivered >= 14.0, "delivered {delivered:.2} of 16 Mbps");
}

#[test]
fn unequal_links_deliver_more_than_the_faster_link_alone() {
    let (client, server) = configs(vec![path(0, 48, 20), path(1, 19, 20)]);
    let mut net = Net::new(client, server, vec![Link::new(50, 10), Link::new(20, 10)]);
    net.connect();
    net.upload(4 * SECOND, 60_000, 1_400);
    let delivered = net.upload(6 * SECOND, 60_000, 1_400);
    assert!(delivered >= 57.0, "delivered {delivered:.1} of 60 Mbps");
}

#[test]
fn estimate_falls_to_the_real_speed_of_an_overrated_link() {
    let (client, server) = configs(vec![path(0, 100, 20)]);
    let mut net = Net::new(client, server, vec![Link::new(20, 10)]);
    net.connect();
    net.upload(8 * SECOND, 60_000, 1_400);
    let delivered = net.upload(5 * SECOND, 60_000, 1_400);
    let rate = net.client.metrics(net.now).paths[0].effective_rate_bps;
    assert!(rate <= 30_000_000, "estimate {rate} bps on a 20 Mbps link");
    assert!(delivered >= 16.0, "delivered {delivered:.1} of 20 Mbps");
}

#[test]
fn standing_queue_is_measured_and_long_base_rtt_is_not_queueing() {
    let (client, server) = configs(vec![path(0, 100, 20)]);
    let mut net = Net::new(client, server, vec![Link::new(0, 100)]);
    net.connect();
    net.upload(5 * SECOND, 1_000, 1_000);
    let metrics = &net.client.metrics(net.now).paths[0];
    assert!(metrics.queue_delay_us < 5_000, "{}", metrics.queue_delay_us);
    assert_eq!(metrics.health, HealthState::Ready);

    let (client, server) = configs(vec![path(0, 100, 20)]);
    let mut net = Net::new(client, server, vec![Link::new(20, 10)]);
    net.connect();
    net.run(2 * SECOND);
    net.upload(1_200_000, 20_400, 1_400);
    let queue = net.client.metrics(net.now).paths[0].queue_delay_us;
    assert!(queue > 20_000, "queue delay {queue} us on a full link");
}

#[test]
fn suspect_path_is_probed_again_before_the_next_heartbeat() {
    let (client, server) = configs(vec![path(0, 100, 20), path(1, 100, 20)]);
    let mut net = Net::new(client, server, vec![Link::new(0, 10), Link::new(0, 10)]);
    net.connect();
    net.links[1].up = false;
    while net.client.metrics(net.now).paths[1].health != HealthState::Suspect {
        net.run(SECOND / 1_000);
    }
    let timer = net.client.next_timer_us().unwrap();
    assert!(timer <= net.now + SECOND / 4, "next timer {timer}");
    net.links[1].up = true;
    net.run(SECOND / 2);
    assert_eq!(net.client.metrics(net.now).paths[1].heartbeat_misses, 0);
}

#[test]
fn path_returns_at_full_speed_after_an_outage() {
    let (client, server) = configs(vec![path(0, 10, 20), path(1, 10, 20)]);
    let mut net = Net::new(client, server, vec![Link::new(0, 10), Link::new(0, 10)]);
    net.connect();
    net.upload(3 * SECOND, 16_000, 1_400);
    net.links[1].up = false;
    net.upload(6 * SECOND, 16_000, 1_400);
    assert_eq!(
        net.client.metrics(net.now).paths[1].health,
        HealthState::Dead
    );
    net.links[1].up = true;
    while net.client.metrics(net.now).paths[1].health != HealthState::Ready {
        net.upload(SECOND / 10, 16_000, 1_400);
    }
    net.upload(SECOND, 16_000, 1_400);
    let delivered = net.upload(2 * SECOND, 16_000, 1_400);
    assert!(delivered >= 15.0, "delivered {delivered:.1} of 16 Mbps");
}

#[test]
fn next_timer_covers_packets_waiting_for_the_link() {
    let (client, server) = configs(vec![path(0, 1, 20)]);
    let mut net = Net::new(client, server, vec![Link::new(0, 10)]);
    net.connect();
    net.run(SECOND / 10);
    let mut sent = 0;
    for _ in 0..100 {
        sent += net
            .client
            .send_data(vec![0; 1_400], net.now)
            .unwrap()
            .outbound
            .len();
    }
    assert!(sent < 100, "some packets must wait");
    let timer = net.client.next_timer_us().unwrap();
    assert!(
        timer > net.now && timer <= net.now + 20_000,
        "waits {timer}"
    );
}

/// TCP adjusts to a full link, so the link delivers all it is given and only
/// the standing queue shows that its estimate is too high.
#[test]
fn an_overrated_link_does_not_slow_down_a_connection_with_a_window() {
    let (client, server) = configs(vec![path(0, 50, 20), path(1, 40, 40)]);
    let mut net = Net::new(client, server, vec![Link::new(50, 10), Link::new(20, 20)]);
    net.connect();
    let (mut sent, mut window) = (0, 10.0_f64);
    let mut transfer = |net: &mut Net, duration_us: u64| {
        let (end, before) = (net.now + duration_us, net.server_rx.len());
        while net.now < end {
            while sent < net.server_rx.len() + window as usize {
                let output = net.client.send_data(vec![1; 1_400], net.now).unwrap();
                net.client_output(output);
                sent += 1;
            }
            window = (window + 0.04).min(180.0);
            net.run(1_000);
        }
        (net.server_rx.len() - before) as f64 * 1_400.0 * 8.0 / duration_us as f64
    };
    transfer(&mut net, 5 * SECOND);
    let delivered = transfer(&mut net, 5 * SECOND);
    assert!(delivered >= 58.0, "delivered {delivered:.1} of 66 Mbps");
}

/// The delay of a mobile link often rises without a queue of ours.
#[test]
fn delay_changes_during_light_traffic_do_not_reduce_later_speed() {
    let (client, server) = configs(vec![path(0, 20, 20)]);
    let mut net = Net::new(client, server, vec![Link::new(0, 10)]);
    net.connect();
    net.upload(3 * SECOND, 2_000, 1_000);
    net.links[0].delay_us += 30_000;
    net.upload(5 * SECOND, 2_000, 1_000);
    net.links[0].delay_us -= 30_000;
    net.upload(2 * SECOND, 16_000, 1_400);
    let delivered = net.upload(3 * SECOND, 16_000, 1_400);
    assert!(delivered >= 15.0, "delivered {delivered:.2} of 16 Mbps");
}
