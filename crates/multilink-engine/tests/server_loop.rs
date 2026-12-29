//! What a program running the server engine in a loop relies on.

mod common;

use common::{Link, Net, SECOND, configs, path};
use multilink_engine::{ClientEvent, ConnectionState, CoreEvent, ServerEngine};
use multilink_proto::SessionCloseReason;

fn connected() -> Net {
    let paths = vec![path(0, 20, 20), path(1, 20, 20)];
    let (client, server) = configs(paths);
    let mut net = Net::new(client, server, vec![Link::new(20, 10), Link::new(20, 10)]);
    net.connect();
    net
}

#[test]
fn idle_server_has_no_timer() {
    let (_, server) = configs(vec![path(0, 20, 20)]);
    assert_eq!(ServerEngine::new(server).unwrap().next_timer_us(), None);
}

#[test]
fn server_timer_is_never_later_than_the_next_heartbeat() {
    let net = connected();
    let next = net.server.next_timer_us().expect("a session has timers");
    assert!(next <= net.now + SECOND, "{next} is too late");
}

#[test]
fn queued_data_wakes_the_server_soon() {
    let mut net = connected();
    let session = net.server.session_ids()[0];
    for _ in 0..200 {
        net.server
            .send_data(session, vec![1; 1_200], net.now)
            .unwrap();
    }
    let next = net.server.next_timer_us().unwrap();
    assert!(next <= net.now + 5_000, "queued data waits until {next}");
}

#[test]
fn shutdown_tells_every_client_on_every_path() {
    let mut net = connected();
    let output = net.server.shutdown(net.now);
    assert_eq!(output.outbound.len(), 2);
    assert_eq!(net.server.session_count(), 0);
    // One link loses its copy.
    net.links[0].up = false;
    net.server_output(output);
    net.run(100_000);
    assert!(net.client_events.iter().any(|event| matches!(
        event,
        ClientEvent::Core(CoreEvent::SessionClose {
            reason: SessionCloseReason::ServerShutdown,
            ..
        })
    )));
    assert_ne!(net.client.connection_state(), ConnectionState::Connected);
}
