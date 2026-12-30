//! Path registration behaviour over simulated links.

mod common;

use common::{Link, Net, SECOND, configs, path};
use multilink_engine::{ClientEvent, ConnectionState};
use multilink_proto::HealthState;

fn sessions_established(net: &Net) -> usize {
    net.client_events
        .iter()
        .filter(|event| matches!(event, ClientEvent::Established { .. }))
        .count()
}

fn assert_no_loss(net: &mut Net) {
    let up = net.client.metrics(net.now).paths[0].loss_ppm;
    let down = net.server.metrics(net.now).sessions[0].paths[0].loss_ppm;
    assert_eq!((up, down), (0, 0));
}

#[test]
fn path_setup_is_outside_measurement_but_lost_data_is_counted_both_ways() {
    let (client, server) = configs(vec![path(0, 10, 20)]);
    let mut net = Net::new(client, server, vec![Link::new(10, 10)]);
    net.connect();
    net.upload(3 * SECOND, 1000, 1000);
    net.download(3 * SECOND, 1000, 1000);
    assert_no_loss(&mut net);
    let now = net.now;
    net.client.move_path(0, 1, [0; 16], 1400, now).unwrap();
    net.links[0].port = 50000;
    net.run(4 * SECOND);
    assert_no_loss(&mut net);
    net.links[0].loss_ppm = 50_000;
    net.upload(4 * SECOND, 1000, 1000);
    assert!(net.client.metrics(net.now).paths[0].loss_ppm > 0);
    net.download(4 * SECOND, 1000, 1000);
    assert!(net.server.metrics(net.now).sessions[0].paths[0].loss_ppm > 0);
}

#[test]
fn a_fifth_of_packets_lost_still_allows_validation() {
    let (client, server) = configs(vec![path(0, 10, 20)]);
    let mut net = Net::new(client, server, vec![Link::new(0, 10).loss_ppm(200_000)]);
    net.connect();
    net.run(6 * SECOND);
    assert_eq!(net.client.metrics(net.now).paths.len(), 1);
    assert_eq!(net.server.metrics(net.now).sessions[0].paths.len(), 1);
}

#[test]
fn refused_path_carries_no_data() {
    let (client, mut server) = configs(vec![path(0, 10, 20), path(1, 10, 20)]);
    server.max_paths = 1;
    let mut net = Net::new(client, server, vec![Link::new(0, 10), Link::new(0, 10)]);
    net.connect();
    let delivered = net.upload(5 * SECOND, 2_000, 1_300);
    assert!(delivered >= 1.95, "delivered {delivered:.2} of 2 Mbps");
    assert_eq!(net.client.metrics(net.now).path_hellos_sent[&1], 1);
}

#[test]
fn session_without_an_accepted_path_is_retried() {
    let (client, server) = configs(vec![path(0, 10, 20)]);
    let mut net = Net::new(client, server, vec![Link::new(0, 10)]);
    let output = net.client.start(net.now).unwrap();
    net.client_output(output);
    while net.client.connection_state() != ConnectionState::Connected {
        net.run(1_000);
    }
    // The answer to PATH_HELLO goes to an address that no longer exists.
    net.links[0].port = 50_000;
    net.links[0].up = false;
    net.run(4 * SECOND);
    net.links[0].up = true;
    net.run(5 * SECOND);
    assert_eq!(sessions_established(&net), 2);
    assert_eq!(net.client.connection_state(), ConnectionState::Connected);
}

#[test]
fn lost_hello_is_retried_and_no_data_is_lost_meanwhile() {
    let (client, server) = configs(vec![path(0, 10, 20), path(1, 10, 20)]);
    let mut net = Net::new(client, server, vec![Link::new(0, 10), Link::new(0, 10)]);
    net.links[1].up = false;
    net.connect();
    let delivered = net.upload(SECOND, 2_000, 1_300);
    assert!(delivered >= 1.9, "delivered {delivered:.2} of 2 Mbps");
    net.links[1].up = true;
    net.run(4 * SECOND);
    let delivered = net.upload(3 * SECOND, 16_000, 1_400);
    assert!(delivered >= 15.0, "delivered {delivered:.1} of 16 Mbps");
}

#[test]
fn path_recovers_after_its_address_changes() {
    let (client, server) = configs(vec![path(0, 10, 20)]);
    let mut net = Net::new(client, server, vec![Link::new(0, 10)]);
    net.connect();
    net.upload(2 * SECOND, 1_000, 1_000);
    net.links[0].port = 50_000;
    net.run(5 * SECOND);
    assert_eq!(net.client.connection_state(), ConnectionState::Connected);
    assert_eq!(sessions_established(&net), 1);
    assert_eq!(
        net.client.metrics(net.now).paths[0].health,
        HealthState::Ready
    );
    let up = net.upload(2 * SECOND, 1_000, 1_000);
    let down = net.download(2 * SECOND, 1_000, 1_000);
    assert!(up >= 0.95 && down >= 0.95, "up {up:.2}, down {down:.2}");
}

#[test]
fn download_grows_to_the_link_speed() {
    let (client, server) = configs(vec![path(0, 50, 20)]);
    let mut net = Net::new(client, server, vec![Link::new(50, 10)]);
    net.connect();
    net.download(5 * SECOND, 40_000, 1_400);
    let delivered = net.download(3 * SECOND, 40_000, 1_400);
    assert!(delivered >= 38.0, "delivered {delivered:.1} of 40 Mbps");
}
