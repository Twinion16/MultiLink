use multilink_core::{
    AdapterClass, AdapterInfo, AddressFamily, ProbeTarget, discover, probe_target,
};
use std::net::{Ipv4Addr, Ipv6Addr, TcpListener};

fn loopback_adapter() -> AdapterInfo {
    discover()
        .expect("native discovery should succeed")
        .adapters
        .into_iter()
        .find(|adapter| adapter.classification.class == AdapterClass::Loopback)
        .expect("loopback adapter should be present")
}

#[test]
fn loopback_ipv4_probe_succeeds_through_ip_unicast_if() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind IPv4 loopback");
    let port = listener.local_addr().unwrap().port();
    let adapter = loopback_adapter();
    let target = ProbeTarget {
        family: AddressFamily::Ipv4,
        address: "127.0.0.1".into(),
        port,
    };

    let result = probe_target(&adapter, &target, 2000);
    assert!(
        result.success,
        "interface-bound IPv4 loopback probe failed: {:?}",
        result.error
    );
    assert_eq!(result.interface_index, adapter.if_index);
    assert_eq!(result.interface_alias, adapter.name);
    assert_eq!(result.interface_class, AdapterClass::Loopback);
    assert_eq!(result.family, AddressFamily::Ipv4);
    assert_eq!(result.target, format!("127.0.0.1:{port}"));
    assert_eq!(
        result.socket_option,
        format!("IP_UNICAST_IF={}", adapter.if_index)
    );
    assert!(result.latency_us.is_some());
    assert_eq!(result.error, None);
    drop(listener);
}

#[test]
fn loopback_ipv6_probe_succeeds_through_ipv6_unicast_if() {
    let listener = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).expect("bind IPv6 loopback");
    let port = listener.local_addr().unwrap().port();
    let adapter = loopback_adapter();
    let target = ProbeTarget {
        family: AddressFamily::Ipv6,
        address: "::1".into(),
        port,
    };

    let result = probe_target(&adapter, &target, 2000);
    assert!(
        result.success,
        "interface-bound IPv6 loopback probe failed: {:?}",
        result.error
    );
    assert_eq!(result.interface_index, adapter.if_index);
    assert_eq!(result.family, AddressFamily::Ipv6);
    assert_eq!(result.target, format!("[::1]:{port}"));
    assert_eq!(
        result.socket_option,
        format!("IPV6_UNICAST_IF={}", adapter.if_index)
    );
    assert!(result.latency_us.is_some());
    assert_eq!(result.error, None);
    drop(listener);
}

#[test]
fn unreachable_loopback_port_reports_failure() {
    let adapter = loopback_adapter();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind IPv4 loopback");
    let port = listener.local_addr().unwrap().port();
    drop(listener);

    let target = ProbeTarget {
        family: AddressFamily::Ipv4,
        address: "127.0.0.1".into(),
        port,
    };
    let result = probe_target(&adapter, &target, 250);
    assert!(!result.success);
    assert_eq!(result.latency_us, None);
    let error = result.error.expect("failure should include an error");
    assert!(
        error.starts_with("connect:") || error.starts_with("timeout after"),
        "expected connect failure or timeout, got: {error}"
    );
}
