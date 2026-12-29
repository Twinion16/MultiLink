//! The largest inner packet follows the paths in use.

mod common;

use common::{Link, Net, SECOND, configs, path};
use multilink_engine::{ClientEvent, ClientPathConfig, CoreEvent, EngineError, ServerEvent};
use multilink_proto::SchedulingPolicy;

/// Bytes that MultiLink adds to an inner packet.
const OVERHEAD: usize = 50;
const SMALL: u16 = 600;

fn with_mtu(path: ClientPathConfig, mtu: u16) -> ClientPathConfig {
    path.with_link(1, [0; 16], mtu, "path")
}

fn mixed_paths(policy: SchedulingPolicy) -> Net {
    let (mut client, mut server) = configs(vec![path(0, 20, 20), with_mtu(path(1, 20, 20), SMALL)]);
    client.scheduler.policy = policy;
    server.scheduler.policy = policy;
    let mut net = Net::new(client, server, vec![Link::new(20, 10), Link::new(20, 10)]);
    net.connect();
    net
}

fn offer(net: &mut Net, len: usize) -> [Result<(), EngineError>; 2] {
    let up = net
        .client
        .send_data(vec![0; len], net.now)
        .map(|output| net.client_output(output));
    let session = net.server.session_ids()[0];
    let down = net
        .server
        .send_data(session, vec![0; len], net.now)
        .map(|output| net.server_output(output));
    [up, down]
}

#[test]
fn no_packet_is_larger_than_the_smallest_path_allows() {
    for policy in [SchedulingPolicy::Balanced, SchedulingPolicy::Redundant] {
        let mut net = mixed_paths(policy);
        for _ in 0..200 {
            for len in [1_400, 601] {
                for result in offer(&mut net, len) {
                    assert!(matches!(
                        result,
                        Err(EngineError::PayloadTooLarge { max: 600, .. })
                    ));
                }
            }
            for result in offer(&mut net, 600) {
                result.unwrap();
            }
            net.run(2_000);
        }
        net.run(SECOND);
        let limit = usize::from(SMALL) + OVERHEAD;
        assert!(net.links[1].largest.iter().all(|len| *len <= limit));
        assert_eq!(net.server_rx.len(), 200, "{policy:?}");
        assert_eq!(net.client_rx.len(), 200, "{policy:?}");
    }
}

#[test]
fn closing_the_small_path_restores_the_larger_mtu() {
    let mut net = mixed_paths(SchedulingPolicy::Balanced);
    assert_eq!(net.client.mtu(), Some(SMALL));
    let now = net.now;
    assert_eq!(net.server.metrics(now).sessions[0].mtu, SMALL);

    let output = net.client.close_path(1, now).unwrap();
    net.client_output(output);
    net.run(100_000);
    assert_eq!(net.client.mtu(), Some(1_400));
    let now = net.now;
    assert_eq!(net.server.metrics(now).sessions[0].mtu, 1_400);
    for result in offer(&mut net, 1_400) {
        result.unwrap();
    }

    let client: Vec<u16> = net
        .client_events
        .iter()
        .filter_map(|event| match event {
            ClientEvent::Core(CoreEvent::MtuChanged { mtu }) => Some(*mtu),
            _ => None,
        })
        .collect();
    let server: Vec<u16> = net
        .server_events
        .iter()
        .filter_map(|event| match event {
            ServerEvent::Core {
                event: CoreEvent::MtuChanged { mtu },
                ..
            } => Some(*mtu),
            _ => None,
        })
        .collect();
    assert_eq!(client, [SMALL, 1_400]);
    assert_eq!(server, [SMALL, 1_400]);
}

/// Large packets may still wait in the queue when a small path joins.
#[test]
fn queued_large_packets_never_use_a_small_path_that_joins() {
    let (client, server) = configs(vec![path(0, 2, 20), with_mtu(path(1, 20, 20), SMALL)]);
    let mut net = Net::new(client, server, vec![Link::new(2, 10), Link::new(20, 10)]);
    net.links[1].up = false;
    net.connect();
    for _ in 0..100 {
        let output = net.client.send_data(vec![0; 1_400], net.now).unwrap();
        net.client_output(output);
    }
    net.links[1].up = true;
    net.run(2 * SECOND);
    assert_eq!(net.client.mtu(), Some(SMALL), "small path joined");
    assert!(net.links[1].largest[0] <= usize::from(SMALL) + OVERHEAD);
    assert!(!net.server_rx.is_empty());
}

#[test]
fn a_server_with_a_smaller_mtu_still_accepts_the_paths() {
    let (client, mut server) = configs(vec![path(0, 20, 20)]);
    server.accepted_mtu = 1_200;
    let mut net = Net::new(client, server, vec![Link::new(20, 10)]);
    net.connect();
    assert_eq!(net.client.mtu(), Some(1_200));
    for result in offer(&mut net, 1_200) {
        result.unwrap();
    }
    net.run(SECOND);
    assert_eq!((net.server_rx.len(), net.client_rx.len()), (1, 1));
}
